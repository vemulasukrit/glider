//! The two tools a model gets. Their descriptions are sent with every request, so they
//! are short. What a program needs is told only when the model asks for that program.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use glider_core::{Approval, CallResult, Deck, Picture, Stop, Tool};
use serde_json::{Value, json};

use crate::judge::{self, Want};
use crate::kicad;
use crate::programs::{Found, PROGRAMS, Program, find, named};
use crate::run::{Asked, Done, Job, Order};

/// Hears every line that a running program prints.
pub type News = Arc<dyn Fn(&str) + Send + Sync>;

/// How many scripts may wait for a yes. The files of the oldest one go when there are more.
const MOST_QUESTIONS: usize = 8;
/// The answer to a script that came without its question. Asking is the only way to the user's
/// yes, so a caller that forgets to ask gets nowhere.
const NOT_ASKED: &str = "Nothing ran. A script needs the user's yes, and the user was not asked yet. Try again.";

/// A script that lies ready, for exactly this input.
struct Question {
    input: Value,
    /// Or why it could not be made ready.
    asked: Result<Asked, String>,
}

pub struct ExpertDeck {
    /// Names of the programs on this PC. Looked up once: the tools must not change during
    /// a conversation, or the model provider cannot keep them in its cache.
    here: Vec<&'static str>,
    /// The ones on this PC that take no scripts.
    silent: Vec<&'static str>,
    news: Option<News>,
    questions: Mutex<Vec<Question>>,
}

impl ExpertDeck {
    pub fn new(news: Option<News>) -> ExpertDeck {
        ExpertDeck::with(find().iter().map(|f| f.program).collect(), news)
    }

    fn with(here: Vec<&'static Program>, news: Option<News>) -> ExpertDeck {
        // The tool says that it runs scripts in them, and Fusion takes none.
        let (here, silent): (Vec<_>, Vec<_>) = here.into_iter().partition(|p| p.takes_scripts());
        let names = |list: Vec<&'static Program>| list.iter().map(|p| p.name).collect();
        ExpertDeck { here: names(here), silent: names(silent), news, questions: Mutex::default() }
    }

    fn questions(&self) -> MutexGuard<'_, Vec<Question>> {
        self.questions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One question is good for one run.
    fn take_question(&self, input: &Value) -> Option<Result<Asked, String>> {
        let mut questions = self.questions();
        let at = questions.iter().position(|q| q.input == *input)?;
        Some(questions.remove(at).asked)
    }
}

#[async_trait]
impl Deck for ExpertDeck {
    fn tools(&self) -> Vec<Tool> {
        let here = if self.here.is_empty() { "none".into() } else { self.here.join(", ") };
        let silent: String = self.silent.iter().map(|name| format!(" {name} takes no scripts: ask here what it needs.")).collect();
        vec![
            Tool {
                name: "expert".into(),
                about: format!("Runs a script in a CAD, electronics, 3D, media or office program, exactly and without a window. Call with only `program` first: it answers how. On this PC: {here}.{silent}"),
                schema: json!({
                    "type": "object",
                    "properties": {
                        "program": {"type": "string"},
                        "script": {"type": "string"},
                        "file": {"type": "string", "description": "document to work on"},
                        "out": {"type": "array", "items": {"type": "string"}, "description": "files to make, if it asks"},
                        "folder": {"type": "string", "description": "where to work, usually a new one"},
                        "open": {"type": "boolean", "description": "use the open window"}
                    },
                    "required": ["program"]
                }),
            },
            Tool {
                name: "measure".into(),
                about: "Measures a finished STL, DXF, SVG, .kicad_pcb or .kicad_sch with separate code. Always do this before you say a part is right, with every number that was asked for: \
                        want=[{\"size\":[60,60,6],\"bodies\":1,\"through_holes\":5},{\"hole\":3.4,\"at\":[[15.5,15.5]],\"through\":true,\"tol\":0.05},{\"radius\":5,\"count\":4}]. Also pin, wall, gap, min_wall, volume, area, length, depth, round, from:\"corner\"."
                    .into(),
                schema: json!({
                    "type": "object",
                    "properties": {
                        "file": {"type": "string"},
                        "want": {"type": "array", "items": {"type": "object"}},
                        "unit": {"type": "string", "enum": ["mm", "cm", "m", "in"], "description": "of an STL, usually mm"}
                    },
                    "required": ["file"]
                }),
            },
        ]
    }

    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult {
        // If nobody waits for the answer any more, the program has to end too.
        let stop = stop.child_token();
        let _end = stop.clone().drop_guard();
        let news = self.news.clone();
        let name = name.to_string();
        // A program has to be ended properly, which takes a moment. Measuring changes nothing,
        // so nobody has to wait until a huge file is done.
        let quit = stop.clone();
        let is_harmless = name == "measure";
        let question = if has_script(&name, &input) { self.take_question(&input) } else { None };
        let work = tokio::task::spawn_blocking(move || match name.as_str() {
            "expert" => expert(&input, question, news.as_deref(), &stop),
            "measure" => measure(&input, &stop).map(|text| (text, None)),
            other => Err(format!("There is no tool called {other}.")),
        });
        let done = tokio::select! {
            done = work => done,
            () = quit.cancelled(), if is_harmless => Ok(Err("Stopped.".into())),
        };
        let answer = done.unwrap_or_else(|_| Err("Something went wrong inside Glider. Try it in another way.".into()));
        let failed = answer.is_err();
        let (text, picture) = answer.unwrap_or_else(|e| (e, None));
        CallResult { text, picture, failed, ..CallResult::default() }
    }

    /// Scripts are asked about, unless they can only make something new in a folder of their own. Reading about a program and measuring change nothing.
    ///
    /// The same input gets the same question until it has run: the yes is about one file.
    fn risk(&self, name: &str, input: &Value) -> Option<Approval> {
        if !has_script(name, input) {
            return None;
        }
        let mut questions = self.questions();
        if let Some(Question { asked: Ok(asked), .. }) = questions.iter().find(|q| q.input == *input) {
            return if asked.is_harmless() { None } else { Some(asked.approval()) };
        }
        // An order that is wrong in itself never runs, so there is nothing to agree to. The same
        // is true for one that could not be saved: `call` only runs what has a question.
        let asked = job(input).ok()?.ask();
        let approval = asked.as_ref().ok().filter(|a| !a.is_harmless()).map(Asked::approval);
        questions.retain(|q| q.input != *input);
        if questions.len() >= MOST_QUESTIONS {
            questions.remove(0);
        }
        questions.push(Question { input: input.clone(), asked });
        approval
    }
}

fn has_script(tool: &str, input: &Value) -> bool {
    tool == "expert" && input["script"].as_str().is_some_and(|s| !s.trim().is_empty())
}

fn job(input: &Value) -> Result<Job, String> {
    let text = |name: &str| input[name].as_str().map(str::trim).filter(|t| !t.is_empty());
    let out = match &input["out"] {
        Value::String(one) => vec![one.clone()],
        Value::Array(list) => list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    };
    let order = Order {
        script: input["script"].as_str().unwrap_or_default().into(),
        file: text("file").map(PathBuf::from),
        out,
        folder: text("folder").map(PathBuf::from),
        open: input["open"] == true || input["open"] == "true",
    };
    Job::new(program(input)?, order)
}

fn program(input: &Value) -> Result<&'static Program, String> {
    let name = input["program"].as_str().unwrap_or_default();
    named(name).ok_or_else(|| format!("Name one of these in `program`: {}.", PROGRAMS.iter().map(|p| p.id).collect::<Vec<_>>().join(", ")))
}

fn expert(input: &Value, question: Option<Result<Asked, String>>, news: Option<&(dyn Fn(&str) + Send + Sync)>, stop: &Stop) -> Result<(String, Option<Picture>), String> {
    if !has_script("expert", input) {
        return program(input).map(|p| (how_to(p), None));
    }
    let asked = match question {
        Some(asked) => asked?,
        // What is wrong with the order itself helps more than that nobody was asked.
        None => return Err(job(input).err().unwrap_or_else(|| NOT_ASKED.into())),
    };
    let mut hear = |line: &str| {
        if let Some(news) = news {
            news(line);
        }
    };
    asked.run(&mut hear, stop).map(|done| (finished(&done), picture(&done)))
}

/// Everything a model needs to know about one program, told once.
fn how_to(program: &'static Program) -> String {
    let found = find().into_iter().find(|f: &Found| f.program.id == program.id);
    // The same files can be made without the program, so the way to do that is told at once.
    if found.is_none()
        && let Some(with) = match program.id {
            "excel" => Some("openpyxl"),
            "word" => Some("python-docx"),
            "powerpoint" => Some("python-pptx"),
            _ => None,
        }
        && let Some(python) = find().into_iter().find(|f: &Found| f.program.id == "python")
    {
        return format!("{} is not on this PC. Its files are made with expert python and {with} instead.\n{}", program.name, how_to(python.program));
    }
    let mut out = vec![match &found {
        Some(found) => format!("{} is at {}.", program.name, found.path.display()),
        None => format!("{} was not found on this PC.", program.name),
    }];
    if let Some(way) = &program.alone {
        out.push(format!("`script`: {}. It runs without a window in a new folder. Save with plain names, without paths, os or sys: then it starts at once, else the user is asked first. To show a file, open it afterwards by the path you get.", way.script.language()));
        out.extend(way.needs.map(|n| format!("`file`: {n}.")));
    }
    if let Some(way) = &program.open {
        let start = if program.alone.is_some() { "With open=true: " } else { "" };
        out.push(format!("{start}`script`: {}. {}", way.script.language(), way.shows));
    }
    out.push(format!("Makes {}.", program.makes));
    out.push(program.tips.into());
    out.join("\n")
}

fn finished(done: &Done) -> String {
    let mut out = vec![format!("Done in {:.1} s.", done.took.as_secs_f64())];
    if done.files.is_empty() {
        out.push("It made no files.".into());
    } else {
        let list: Vec<String> = done.files.iter().take(30).map(|(path, bytes)| format!("{} ({})", path.display(), size(*bytes))).collect();
        let more = done.files.len().saturating_sub(30);
        out.push(format!("Files:\n{}{}", list.join("\n"), if more > 0 { format!("\nand {more} more") } else { String::new() }));
    }
    let measured = measured(done);
    if !measured.is_empty() {
        out.extend(measured);
        out.push("Compare every number with what the user asked for. If one is wrong, mend the script and run it again before you say it is done.".into());
    }
    if !done.printed.is_empty() {
        out.push(format!("Printed:\n{}", done.printed));
    }
    out.join("\n")
}

/// A part is measured without being asked: a script that ran well can still have made the wrong thing.
fn measured(done: &Done) -> Vec<String> {
    let kind = |path: &Path| path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let parts = done.files.iter().filter(|(path, bytes)| ["stl", "dxf"].contains(&kind(path).as_str()) && *bytes < 60_000_000).take(4);
    parts.map(|(path, _)| {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match judge::measure(path, None) {
            Ok(part) => format!("{name}, measured:\n{}", judge::summary(&part)),
            Err(why) => format!("{name} could not be measured: {why}"),
        }
    }).collect()
}

/// The last picture that was made, so that whoever ordered it sees it.
fn picture(done: &Done) -> Option<Picture> {
    let is_one = |path: &Path| path.extension().is_some_and(|e| ["png", "jpg", "jpeg"].iter().any(|k| e.eq_ignore_ascii_case(k)));
    let (path, _) = done.files.iter().rev().find(|(path, bytes)| is_one(path) && *bytes < 4_000_000)?;
    glider_core::picture_of(&std::fs::read(path).ok()?).filter(|p| p.w.max(p.h) <= 4096)
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

fn measure(input: &Value, stop: &Stop) -> Result<String, String> {
    let file = input["file"].as_str().filter(|f| !f.trim().is_empty()).ok_or("Name the file to measure in `file`.")?;
    let path = Path::new(file.trim());
    if !path.is_file() {
        return Err(format!("There is no file {file}."));
    }
    let wants = Want::read(&input["want"])?;
    let unit = match input["unit"].as_str() {
        None => None,
        Some("mm") => Some(1.0),
        Some("cm") => Some(10.0),
        Some("m") => Some(1000.0),
        Some("in") => Some(25.4),
        Some(other) => return Err(format!("`unit` must be mm, cm, m or in, not {other}.")),
    };
    let ending = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let is_schematic = ending == "kicad_sch";
    if is_schematic && !wants.is_empty() {
        return Err("A schematic has no sizes to measure. Leave out `want`: KiCad checks its connections.".into());
    }
    let numbers = if is_schematic { None } else { Some(judge::verdict(&judge::measure(path, unit)?, &wants)) };
    let own = ending.starts_with("kicad_").then(|| match kicad::check(path, stop) {
        Some(Ok(report)) => report.text(),
        Some(Err(problem)) => format!("NOT CHECKED: {problem}"),
        None => "NOT CHECKED by KiCad's own rules: KiCad was not found on this PC.".into(),
    });
    Ok(own.into_iter().chain(numbers).collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_builds_something_new_needs_no_question() {
        let is_harmless = |input: Value| job(&input).unwrap().ask().unwrap().is_harmless();
        for program in ["blender", "kicad", "freecad", "python"] {
            assert!(is_harmless(json!({"program": program, "script": "import math\nprint(math.pi)"})), "{program}");
            assert!(!is_harmless(json!({"program": program, "script": "import os\nos.remove('a')"})), "{program}");
            assert!(!is_harmless(json!({"program": program, "script": "import math", "folder": "C:/Users"})), "{program}");
        }
        assert!(!is_harmless(json!({"program": "blender", "script": "import math", "file": "C:/a.blend"})));
    }

    #[test]
    fn the_tools_stay_cheap() {
        let tools = ExpertDeck::with(["blender", "kicad", "ffmpeg"].map(|id| named(id).unwrap()).to_vec(), None).tools();
        assert_eq!(tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["expert", "measure"]);
        let letters: usize = tools.iter().map(|t| t.about.len() + t.schema.to_string().len()).sum();
        // About four letters make a token, so this is some 450 tokens for everything.
        assert!(letters < 1800, "{letters}");
    }

    #[test]
    fn only_programs_that_take_scripts_are_offered_for_one() {
        let about = |ids: &[&str]| ExpertDeck::with(ids.iter().map(|id| named(id).unwrap()).collect(), None).tools()[0].about.clone();
        assert!(about(&["blender", "fusion", "ffmpeg"]).ends_with("On this PC: Blender, FFmpeg. Autodesk Fusion takes no scripts: ask here what it needs."));
        assert!(about(&["kicad"]).ends_with("On this PC: KiCad."));
        assert!(about(&["fusion"]).contains("On this PC: none. Autodesk Fusion takes no scripts"));
    }

    #[tokio::test]
    async fn only_a_script_with_its_question_runs() {
        let home = crate::run::private_home();
        let deck = ExpertDeck::new(None);
        // FFmpeg is not needed for this: every answer comes before anything could start.
        let input = json!({"program": "ffmpeg", "script": "-i a.mov -y b.mp4"});
        assert_eq!(deck.call("expert", input.clone(), &Stop::new()).await.text, NOT_ASKED);
        let ask = deck.risk("expert", &input).unwrap();
        assert_eq!(deck.risk("expert", &input).unwrap(), ask, "the same question, about the same file");
        let name = ask.detail.split("to read in ").nth(1).unwrap().split(". ").next().unwrap().trim_end_matches('.');
        let file = home.parent().unwrap().join(name);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "-i a.mov -y b.mp4");
        // Another script is another question. The yes to the first does not count for it.
        assert_eq!(deck.call("expert", json!({"program": "ffmpeg", "script": "-i a.mov -y c.mp4"}), &Stop::new()).await.text, NOT_ASKED);
        let stopped = Stop::new();
        stopped.cancel();
        assert!(deck.call("expert", input.clone(), &stopped).await.failed);
        assert_eq!(deck.call("expert", input, &Stop::new()).await.text, NOT_ASKED, "one question is good for one run");
        // What nobody said yes to does not pile up.
        let scripts: Vec<_> = (0..MOST_QUESTIONS + 3).map(|n| json!({"program": "ffmpeg", "script": format!("-i {n}.mov x.mp4")})).collect();
        scripts.iter().for_each(|s| assert!(deck.risk("expert", s).is_some()));
        assert_eq!(deck.questions().len(), MOST_QUESTIONS);
        assert_eq!(deck.call("expert", scripts[0].clone(), &Stop::new()).await.text, NOT_ASKED);
        let folder = deck.questions()[0].asked.as_ref().ok().unwrap().script().parent().unwrap().to_path_buf();
        assert!(folder.is_dir());
        drop(deck);
        assert!(!folder.exists());
        // An order that is wrong in itself says so.
        let deck = ExpertDeck::new(None);
        let wrong = json!({"program": "inkscape", "script": "export-do"});
        assert!(deck.risk("expert", &wrong).is_none());
        assert!(deck.call("expert", wrong, &Stop::new()).await.text.contains("needs `file`"));
    }

    #[tokio::test]
    async fn asking_how_is_free_of_questions() {
        let deck = ExpertDeck::new(None);
        let ask = json!({"program": "Fusion 360"});
        assert!(deck.risk("expert", &ask).is_none());
        let answer = deck.call("expert", ask, &Stop::new()).await;
        assert!(!answer.failed && answer.text.contains("27182"), "{}", answer.text);
        let answer = deck.call("expert", json!({"program": "paint"}), &Stop::new()).await;
        assert!(answer.failed && answer.text.contains("freecad, openscad"));
        assert!(deck.call("other", json!({}), &Stop::new()).await.failed);
    }

    #[tokio::test]
    async fn measuring_answers_in_words() {
        let deck = ExpertDeck::with(Vec::new(), None);
        let file = std::env::temp_dir().join(format!("glider-measure-{}.svg", std::process::id()));
        std::fs::write(&file, "<svg xmlns='http://www.w3.org/2000/svg' width='10mm' height='10mm' viewBox='0 0 10 10'><circle cx='5' cy='5' r='2'/></svg>").unwrap();
        let ask = json!({"file": file, "want": [{"hole": 4, "at": [5, 5]}, {"size": [4, 5]}]});
        assert!(deck.risk("measure", &ask).is_none());
        let answer = deck.call("measure", ask, &Stop::new()).await;
        std::fs::remove_file(&file).unwrap();
        assert!(!answer.failed && answer.text.starts_with("WRONG: 1 of 3 checks failed.\n- WRONG size y: wanted 5 ±0.05, is 4 (-1 mm)"), "{}", answer.text);
        let answer = deck.call("measure", json!({"file": "C:/no/part.stl"}), &Stop::new()).await;
        assert!(answer.failed && answer.text.contains("There is no file"));
    }
}
