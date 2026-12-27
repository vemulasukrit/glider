//! Files, commands, the clipboard and the small controls of this PC, offered to the model
//! as four tools. And the rules for what needs the user's yes, in [`risk`].

mod ask;
mod capture;
mod clipboard;
mod files;
mod pc;
pub mod risk;
mod secrets;
mod shell;
#[cfg(test)]
mod testing;
mod win;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use glider_core::{Approval, CallResult, Deck, Risk, Settings, Stop, Tool, paths};
use serde_json::Value;
use tokio::sync::oneshot;

use ask::Ask;
pub use capture::CaptureDeck;
use files::places::Places;
use files::{Covers, Files};

/// What a tool says when it is done, or why it could not be done.
type Answer = Result<String, String>;

/// How long a question stays good after it was last handed out. Until then the brain gets
/// the same one if it asks again, and the call that belongs to it may come.
const SAME_QUESTION: Duration = Duration::from_secs(120);
/// How many open questions are remembered.
const MOST_QUESTIONS: usize = 20;
/// How long the disk may take to tell what a question is about.
const LONGEST_LOOK: Duration = Duration::from_secs(3);
/// Time for the files tool to say how far it came after a stop, because half of the files
/// may be somewhere else by then. The other tools have nothing to say. The clock of
/// Windows may add another 16 ms, and all of it has to stay under 50.
const LAST_WORDS: Duration = Duration::from_millis(25);
/// The answer to something risky that came without its question. Asking is the only way
/// to the user's yes, so a caller that forgets to ask gets nowhere.
const NOT_ASKED: &str = "Nothing was done. This needs the user's yes, and the user was not asked yet. Try again.";

/// The tools that work on this PC without looking at the screen. Cheap to clone.
#[derive(Clone)]
pub struct PcDeck {
    inner: Arc<Inner>,
}

struct Inner {
    files: Files,
    /// Built once, because the list is asked for before every call.
    tools: Vec<Tool>,
    ask_first: Vec<Risk>,
    questions: Mutex<Vec<Question>>,
}

/// A question that was handed out by `risk`, until the call that belongs to it comes.
struct Question {
    tool: String,
    input: Value,
    at: Instant,
    approval: Approval,
    covers: Covers,
}

impl PcDeck {
    pub fn new(settings: &Settings) -> PcDeck {
        let files = Files::new(Places::of_this_pc(), &paths::home(), &settings.hidden_apps);
        PcDeck::with(files, settings)
    }

    fn with(files: Files, settings: &Settings) -> PcDeck {
        let tools = vec![files::tool(), shell::tool(), clipboard::tool(), pc::tool()];
        PcDeck { inner: Arc::new(Inner { files, tools, ask_first: settings.ask_first.clone(), questions: Mutex::default() }) }
    }

    fn ask_about_files(&self, input: &Value) -> Option<(Approval, Covers)> {
        if files::is_free(input) {
            return None;
        }
        let (inner, asked) = (self.inner.clone(), input.clone());
        let look = win::with_limit(LONGEST_LOOK, move || inner.files.question(&Ask::read(&asked, "paths")));
        // If a drive does not answer in time, it is better to ask once too often.
        look.unwrap_or_else(|| Some((files::question_as_written(input), Covers::AsWritten)))
    }
}

#[async_trait]
impl Deck for PcDeck {
    fn tools(&self) -> Vec<Tool> {
        self.inner.tools.clone()
    }

    /// Something risky only happens if `risk` was asked about the same input before.
    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult {
        let covers = self.inner.take_question(name, &input);
        let last_words = if name == "files" { LAST_WORDS } else { Duration::ZERO };
        let (inner, name, their_stop) = (self.inner.clone(), name.to_string(), stop.clone());
        let answer = on_its_own_thread(stop, last_words, move || inner.run(&name, &input, covers, &their_stop)).await;
        let failed = answer.is_err();
        CallResult { text: secrets::without_keys(&answer.unwrap_or_else(|why| why)), failed, ..CallResult::default() }
    }

    fn risk(&self, name: &str, input: &Value) -> Option<Approval> {
        if let Some(approval) = self.inner.same_question(name, input) {
            return Some(approval);
        }
        let (approval, covers) = match name {
            "files" => self.ask_about_files(input)?,
            "shell" => (self.inner.ask_about_command(input)?, Covers::AsWritten),
            _ => return None,
        };
        let mut questions = self.inner.questions();
        questions.retain(|q| !q.is_about(name, input));
        if questions.len() >= MOST_QUESTIONS {
            questions.remove(0);
        }
        questions.push(Question { tool: name.into(), input: input.clone(), at: Instant::now(), approval: approval.clone(), covers });
        Some(approval)
    }
}

impl Question {
    fn is_about(&self, tool: &str, input: &Value) -> bool {
        self.tool == tool && self.input == *input
    }

    fn is_fresh(&self) -> bool {
        self.at.elapsed() < SAME_QUESTION
    }
}

impl Inner {
    fn questions(&self) -> MutexGuard<'_, Vec<Question>> {
        self.questions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The question that was handed out for this before. Its time starts again, so that it
    /// cannot run out between the user's yes and the call.
    fn same_question(&self, name: &str, input: &Value) -> Option<Approval> {
        let mut questions = self.questions();
        let known = questions.iter_mut().find(|q| q.is_about(name, input) && q.is_fresh())?;
        known.at = Instant::now();
        Some(known.approval.clone())
    }

    /// One question is good for one call.
    fn take_question(&self, name: &str, input: &Value) -> Option<Covers> {
        let mut questions = self.questions();
        let at = questions.iter().position(|q| q.is_about(name, input))?;
        let question = questions.remove(at);
        question.is_fresh().then_some(question.covers)
    }

    fn ask_about_command(&self, input: &Value) -> Option<Approval> {
        let script = shell::script(&Ask::read(input, "command")).ok()?;
        risk::command_approval(&script, &self.ask_first)
    }

    fn run(&self, name: &str, input: &Value, covers: Option<Covers>, stop: &Stop) -> Answer {
        if stop.is_cancelled() {
            return Err("Stopped.".into());
        }
        match name {
            "files" => self.files.call(&Ask::read(input, "paths"), covers, stop),
            "shell" => {
                let ask = Ask::read(input, "command");
                if covers.is_none() && risk::command(&shell::script(&ask)?).is_some() {
                    return Err(NOT_ASKED.into());
                }
                let folder = self.files.working_folder(shell::folder(&ask).as_deref())?;
                shell::run(&ask, &folder, stop)
            }
            "clipboard" => clipboard::call(&Ask::read(input, "text")),
            "pc" => pc::call(&Ask::read(input, "do")),
            _ => Err(format!("There is no tool called {name}.")),
        }
    }
}

/// Runs a tool on a thread that nobody else needs. A drive that does not answer can keep
/// that thread forever, but never the user: `last_words` after a stop this returns.
async fn on_its_own_thread(stop: &Stop, last_words: Duration, work: impl FnOnce() -> Answer + Send + 'static) -> Answer {
    let (tell, hear) = oneshot::channel();
    let started = win::start_thread(move || {
        let _ = tell.send(work());
    });
    if let Err(e) = started {
        return Err(format!("The tool did not start. {}", win::trouble(&e)));
    }
    let given_up = async {
        stop.cancelled().await;
        if !last_words.is_zero() {
            tokio::time::sleep(last_words).await;
        }
    };
    tokio::select! {
        biased;
        answer = hear => answer.unwrap_or_else(|_| Err("The tool broke down in the middle. Look at what is there before trying again.".into())),
        () = given_up => Err("Stopped.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use serde_json::json;

    fn deck() -> (Folder, PcDeck) {
        let temp = Folder::new();
        let files = Files::new(Places::inside(temp.path()), &temp.path().join(".glider-test"), &[]);
        (temp, PcDeck::with(files, &Settings::default()))
    }

    #[test]
    fn the_tools_are_few_and_small() {
        let (_temp, deck) = deck();
        let tools = deck.tools();
        assert_eq!(tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["files", "shell", "clipboard", "pc"]);
        for tool in &tools {
            assert!(tool.about.contains("Example: {\"") && tool.schema["type"] == "object", "{}", tool.name);
            let example = tool.about.split("Example: ").nth(1).unwrap();
            let example: Value = serde_json::from_str(example).unwrap();
            for field in example.as_object().unwrap().keys() {
                assert!(tool.schema["properties"].get(field).is_some(), "{}: {field}", tool.name);
            }
        }
        let letters: usize = tools.iter().map(|t| t.about.len() + t.schema.to_string().len()).sum();
        assert!(letters < 5_500, "{letters}");
    }

    #[tokio::test]
    async fn results_and_problems_come_back() {
        let (temp, deck) = deck();
        temp.file("Downloads/a.txt", "hello");
        let good = deck.call("files", json!({"do": "read", "paths": ["Downloads/a.txt"]}), &Stop::new()).await;
        assert!(!good.failed && good.text.contains("hello"), "{good:?}");
        let bad = deck.call("files", json!({"do": "read", "paths": ["Downloads/b.txt"]}), &Stop::new()).await;
        assert!(bad.failed && bad.text.contains("There is no b.txt"), "{bad:?}");
        assert!(deck.call("fly", json!({}), &Stop::new()).await.failed);
        let where_am_i = deck.call("shell", json!({"command": "(Get-Location).Path", "folder": "Downloads"}), &Stop::new()).await;
        assert_eq!(where_am_i.text, format!("Done.\n{}", temp.path().join("Downloads").display()));
    }

    #[tokio::test]
    async fn keys_stay_in_the_file_and_out_of_the_answer() {
        let (temp, deck) = deck();
        let key = format!("sk-{}", "aB3dE5gH7j".repeat(4));
        let file = temp.file("Documents/run.ps1", format!("$key = '{key}'\nrun it\n"));
        let call = async |input: Value| deck.call("files", input, &Stop::new()).await;
        let seen = call(json!({"do": "read", "paths": ["Documents/run.ps1"]})).await;
        assert!(seen.text.contains("$key = '[key hidden by Glider]'") && !seen.text.contains(&key), "{seen:?}");
        assert!(call(json!({"do": "edit", "paths": ["Documents/run.ps1"], "old": "$key = '[key hidden by Glider]'\nrun it", "new": "x"})).await.failed);
        assert!(!call(json!({"do": "edit", "paths": ["Documents/run.ps1"], "old": "run it", "new": "run all"})).await.failed);
        assert_eq!(std::fs::read_to_string(file).unwrap(), format!("$key = '{key}'\nrun all\n"));
    }

    #[tokio::test]
    async fn a_yes_is_for_the_files_that_were_shown() {
        let (temp, deck) = deck();
        temp.file("Downloads/a.pdf", "x");
        let input = json!({"do": "recycle", "paths": ["Downloads/*.pdf"]});
        let first = deck.risk("files", &input).unwrap();
        assert_eq!((first.title.as_str(), first.risk), ("Delete a.pdf?", Risk::Delete));
        // Arrives while the user thinks about it.
        let late = temp.file("Downloads/b.pdf", "x");
        assert_eq!(deck.risk("files", &input).unwrap(), first, "the same question gets the same answer");
        assert!(!deck.call("files", input.clone(), &Stop::new()).await.failed);
        assert!(late.exists());
        assert_eq!(deck.risk("files", &input).unwrap().title, "Delete b.pdf?");
    }

    #[tokio::test]
    async fn nothing_risky_happens_without_its_question() {
        let (temp, deck) = deck();
        let (a, b) = (temp.file("Documents/a.txt", "a"), temp.file("Documents/b.txt", "b"));
        temp.file("Downloads/a.txt", "x");
        temp.file("Downloads/b.txt", "x");
        for (tool, input) in [
            ("files", json!({"do": "recycle", "paths": ["Documents/a.txt"]})),
            ("files", json!({"do": "move", "paths": ["Downloads/*.txt"], "to": "Documents", "replace": true})),
            ("files", json!({"do": "write", "paths": ["Desktop/start.bat"], "text": "calc"})),
            ("shell", json!({"command": "Remove-Item a.txt", "folder": "Documents"})),
        ] {
            let said = deck.call(tool, input.clone(), &Stop::new()).await;
            assert!(said.failed && said.text == NOT_ASKED, "{input}: {said:?}");
        }
        assert!(!temp.path().join("Desktop/start.bat").exists());
        assert_eq!((std::fs::read(a).unwrap(), std::fs::read(b).unwrap()), (b"a".to_vec(), b"b".to_vec()));
    }

    #[tokio::test]
    async fn an_old_question_is_no_longer_good() {
        let (temp, deck) = deck();
        let file = temp.file("Downloads/a.txt", "a");
        let input = json!({"do": "recycle", "paths": ["Downloads/a.txt"]});
        let wait = |time: Duration| deck.inner.questions().iter_mut().for_each(|q| q.at = q.at.checked_sub(time).unwrap());
        deck.risk("files", &input).unwrap();
        // Asking again keeps it alive.
        wait(SAME_QUESTION / 4 * 3);
        deck.risk("files", &input).unwrap();
        wait(SAME_QUESTION / 4 * 3);
        assert!(deck.inner.questions()[0].is_fresh());
        wait(SAME_QUESTION / 4);
        assert_eq!(deck.call("files", input, &Stop::new()).await.text, NOT_ASKED);
        assert!(file.exists());
    }

    #[tokio::test]
    async fn a_yes_for_the_request_as_written_is_enough() {
        let (temp, deck) = deck();
        let (old, new) = (temp.file("Downloads/a.txt", "a"), temp.file("Documents/a.txt", "old"));
        // What `risk` does when a drive takes too long.
        let call = async |input: Value| {
            let approval = files::question_as_written(&input);
            let question = Question { tool: "files".into(), input: input.clone(), at: Instant::now(), approval: approval.clone(), covers: Covers::AsWritten };
            deck.inner.questions().push(question);
            let said = deck.call("files", input, &Stop::new()).await;
            assert!(!said.failed, "{said:?}");
            approval
        };
        let asked = call(json!({"do": "copy", "paths": ["Downloads/*.txt"], "to": "Documents", "replace": true})).await;
        assert_eq!((asked.title.as_str(), asked.risk), ("Do this with your files?", Risk::Command));
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "a");
        let asked = call(json!({"do": "delete", "paths": ["Downloads/*.txt"]})).await;
        assert_eq!((asked.title.as_str(), asked.risk), ("Delete these files?", Risk::Delete));
        assert!(asked.detail.starts_with("Downloads/*.txt\n") && !old.exists());
    }

    #[test]
    fn commands_are_free_only_if_they_look() {
        let (_temp, deck) = deck();
        let risk = |command: &str| deck.risk("shell", &json!({"command": command})).map(|a| a.risk);
        assert_eq!(risk("Get-Process | Sort-Object CPU -Descending | Select-Object -First 5"), None);
        assert_eq!(risk("cd C:\\work && git status"), None);
        assert_eq!(risk("cd C:\\work && Remove-Item a.txt"), Some(Risk::Delete));
        assert_eq!(risk("winget install Zoom.Zoom"), Some(Risk::Install));
        assert_eq!(risk("```powershell\nStop-Process -Name chrome\n```"), Some(Risk::Command));
        for free in [("pc", json!({"do": "volume", "to": "30"})), ("clipboard", json!({"do": "read"})), ("files", json!({"do": "undo"}))] {
            assert_eq!(deck.risk(free.0, &free.1), None);
        }
    }

    #[tokio::test]
    async fn a_stop_is_answered_at_once() {
        let stop = Stop::new();
        let soon = stop.clone();
        let canceller = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            soon.cancel();
            Instant::now()
        });
        // Hangs like a network drive that is gone.
        let hanging = || {
            std::thread::sleep(Duration::from_secs(3));
            Ok("late".into())
        };
        assert_eq!(on_its_own_thread(&stop, LAST_WORDS, hanging).await, Err("Stopped.".into()));
        let took = canceller.await.unwrap().elapsed();
        assert!(took < Duration::from_millis(500), "{took:?}");
    }

    #[tokio::test]
    async fn a_tool_may_say_how_far_it_came() {
        let stop = Stop::new();
        stop.cancel();
        // Far more time than usual, because the PC may be busy while this runs.
        let said = on_its_own_thread(&stop, Duration::from_secs(20), || Ok("half of it".into())).await;
        assert_eq!(said, Ok("half of it".into()));
    }

    #[tokio::test]
    async fn a_broken_tool_is_only_a_failed_call() {
        // Like a panic, but without the message on the screen of the test.
        let broken = || std::panic::resume_unwind(Box::new(()));
        assert!(on_its_own_thread(&Stop::new(), LAST_WORDS, broken).await.unwrap_err().contains("broke down"));
    }
}
