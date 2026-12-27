//! Talk to Glider's brain on a pretend PC. Everything that goes to the model and comes back is
//! printed, with times and tokens. Nothing on the real screen is touched.
//!
//! ```text
//! cargo run -p glider-brain --example talk                          type sentences, a pretend model answers (free)
//! cargo run -p glider-brain --example talk -- "scroll down"         only this sentence
//! cargo run -p glider-brain --example talk -- --live "write to Maya that I am late"
//! ```
//!
//! A sentence that begins with "~" is spoken: its words arrive one after the other, as fast as people talk, and
//! the whole sentence a second after the last one. `--canvas` puts Excalidraw on the screen instead of the mail.
//!
//! `--measure` says how much time Glider itself needs between the model's words and the PC.
//!
//! `--live` asks the user's own Claude Code and uses a little of the plan. `--model NAME` picks
//! another model, `--quiet` leaves out what is sent. `--program PATH` starts that program instead
//! of Claude Code: with `glider_fake_agent` and the word "lines" the real door is tried for free.

mod desk;

use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use async_trait::async_trait;
use desk::{Desk, Stagehand, field, item, window};
use glider_brain::mind::{Lane, NoMind};
use glider_brain::{Body, Brain, Doors, OpenChat};
use glider_core::*;
use glider_link::agents::{Place, chat_in};

#[tokio::main]
async fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let live = take(&mut args, "--live");
    let quiet = take(&mut args, "--quiet");
    if take(&mut args, "--measure") {
        return measure().await;
    }
    let model = value(&mut args, "--model").unwrap_or_else(|| Settings::default().model);
    let program = value(&mut args, "--program");

    let canvas = take(&mut args, "--canvas");
    let desk = if canvas { drawing_page() } else if take(&mut args, "--chrome") { browser() } else { mail_program() };
    desk.print();
    let face = Arc::new(Stagehand::loud());
    let spent: Arc<Mutex<Usage>> = Arc::default();
    let sum = spent.clone();
    let chat: OpenChat = Arc::new(move |setup| {
        println!("-- a conversation with {} opens, {} tokens of fixed text", setup.model, setup.system.len() / 4);
        let inner: Box<dyn Chat> = match &program {
            Some(program) => {
                let place = Place { program: Some(program.into()), home: std::env::temp_dir().join("glider-talk"), ..Place::default() };
                chat_in(setup, place)?
            }
            None if live => glider_link::agents::chat(setup)?,
            None => Box::new(Pretend::default()),
        };
        Ok(Box::new(Printed { inner, quiet, spent: sum.clone() }))
    });
    let began = Instant::now();
    let brain = start(&desk, &face, chat, model);
    brain.get_ready();
    // The program of the model starts in the background, as it does for the user.
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;

    if args.is_empty() {
        println!("Type a sentence. An empty line ends it.");
        loop {
            print!("> ");
            let _ = std::io::stdout().flush();
            let words = tokio::task::spawn_blocking(|| std::io::stdin().lock().lines().next().and_then(Result::ok)).await.ok().flatten();
            match words.filter(|w| !w.trim().is_empty()) {
                Some(words) => ask(&brain, &face, words).await,
                None => break,
            }
        }
    }
    for (n, words) in args.into_iter().enumerate() {
        println!("> {words}");
        match words.strip_prefix('~') {
            Some(words) => speak(&brain, &face, &desk, n as Take + 1, words.trim(), began.elapsed().as_secs_f64()).await,
            None => ask(&brain, &face, words).await,
        }
    }
    let u = *spent.lock().unwrap_or_else(PoisonError::into_inner);
    println!("Altogether: {} new, {} from the cache, {} written to it, {} answered, ${:.6}", u.input, u.cache_read, u.cache_write, u.output, u.cost);
}

fn start(desk: &Arc<Desk>, face: &Arc<Stagehand>, chat: OpenChat, model: String) -> Brain {
    let began = Instant::now();
    let lane = |model: &str| Lane { model: model.into(), effort: Effort::Low, fast: false };
    let doors = Doors {
        library: None,
        imagine: None,
        free: Default::default(),
        chat,
        agent: Arc::new(|_| Err(ChatError::Other("there is no agent in this example".into()))),
        mind: Arc::new(NoMind { quick: lane(&model), strong: lane("claude-opus-5-6") }),
        clock: Arc::new(move || began.elapsed().as_secs_f64()),
    };
    let body = Body { eyes: desk.clone(), hands: desk.clone(), face: face.clone(), talk: face.clone() };
    Brain::start(body, Settings { model, ..Settings::default() }, vec![Arc::new(Board)], doors)
}

/// The clipboard, only printed.
struct Board;

#[async_trait]
impl Deck for Board {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool {
            name: "clipboard".into(),
            about: "Reads or sets the clipboard.".into(),
            schema: serde_json::json!({"type": "object", "properties": {"do": {"type": "string", "enum": ["read", "set"]}, "text": {"type": "string"}}, "required": ["do"]}),
        }]
    }
    async fn call(&self, _: &str, input: serde_json::Value, _: &Stop) -> CallResult {
        println!("  CLIPBOARD {input}");
        CallResult { text: "ok".into(), ..CallResult::default() }
    }
}

/// Says it as a person does, 170 words a minute, and tells when the first thing was done.
async fn speak(brain: &Brain, face: &Stagehand, desk: &Desk, take: Take, text: &str, at: f64) {
    let (began, done, told) = (Instant::now(), desk.log().len(), face.log().len());
    let words: Vec<&str> = text.split_whitespace().collect();
    let first = |what: &str| {
        if desk.log().len() > done { println!("  == first deed {} ms after the first word, {what}", began.elapsed().as_millis()) }
        desk.log().len() > done
    };
    let mut seen = false;
    brain.hear(Heard::Began { take, at });
    for n in 1..=words.len() {
        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
        brain.hear(Heard::Words { take, text: words[..n].join(" ").trim_end_matches(['.', ',']).to_string(), calm: false, at });
        seen = seen || first("while still speaking");
    }
    let over = Instant::now();
    brain.hear(Heard::Ended { take, at });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    brain.hear(Heard::Words { take, text: text.into(), calm: true, at });
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    brain.hear(Heard::Final { take, text: text.into(), by: By::Call, at });
    let is_end = |l: &String| ["DONE", "TROUBLE", "asks:", "card:", "not for us", "doze"].iter().any(|w| l.starts_with(w));
    while over.elapsed().as_secs() < 60 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        if !seen && first("after the sentence") {
            seen = true;
            println!("  == that is {} ms after the last word", over.elapsed().as_millis());
        }
        if face.log().iter().skip(told).any(is_end) {
            break;
        }
    }
    println!("-- over {} ms after the last word", over.elapsed().as_millis());
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
}

/// How many steps are measured.
const STEPS: usize = 200;

/// The pretend PC and the pretend model take no time, so what is left is Glider's own.
async fn measure() {
    let written: Arc<Mutex<Option<Instant>>> = Arc::default();
    let mark = written.clone();
    let chat: OpenChat = Arc::new(move |_| Ok(Box::new(Quick { written: mark.clone() })));
    let (desk, face) = (mail_program(), Arc::new(Stagehand::default()));
    let brain = start(&desk, &face, chat, Settings::default().model);
    brain.get_ready();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let said = Instant::now();
    ask(&brain, &face, format!("fill in {STEPS} things")).await;
    let times = desk.times();
    let (Some(first), Some(last)) = (times.first(), times.last()) else { return println!("nothing was done: {:?}", face.log()) };
    let model = written.lock().unwrap_or_else(PoisonError::into_inner).unwrap_or(said);
    println!("from the words to the message for the model: {:.2} ms (it waits for a quiet screen only after own steps)", (model - said).as_secs_f64() * 1000.0);
    println!("from a finished line to the step on the PC: {:.2} ms", (*first - model).as_secs_f64() * 1000.0);
    println!("each more step, with reading back: {:.2} ms ({} steps)", (*last - *first).as_secs_f64() * 1000.0 / (times.len() - 1).max(1) as f64, times.len());
}

/// Answers at once with many steps.
struct Quick {
    written: Arc<Mutex<Option<Instant>>>,
}

#[async_trait]
impl Chat for Quick {
    async fn turn(&mut self, _: Vec<Input>, news: &mut (dyn FnMut(News) + Send), _: &Stop) -> Result<Reply, ChatError> {
        *self.written.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        for n in 0..STEPS {
            news(News::Text(format!("set 2 \"{n}\"\n")));
        }
        news(News::Text("done \"Filled\"".into()));
        Ok(Reply::default())
    }
    fn spent(&self) -> Usage {
        Usage::default()
    }
}

fn take(args: &mut Vec<String>, name: &str) -> bool {
    let before = args.len();
    args.retain(|a| a != name);
    args.len() < before
}

fn value(args: &mut Vec<String>, name: &str) -> Option<String> {
    let at = args.iter().position(|a| a == name).filter(|at| at + 1 < args.len())?;
    args.drain(at..at + 2).nth(1)
}

/// Sends the words and waits until something ended, or a question stands open.
async fn ask(brain: &Brain, face: &Stagehand, words: String) {
    let is_end = |l: &String| ["DONE", "TROUBLE", "asks:", "card:", "not for us", "[Idle]"].iter().any(|w| l.starts_with(w));
    let (before, began) = (face.log().len(), Instant::now());
    brain.send(Command::Say(words));
    while began.elapsed().as_secs() < 180 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let log = face.log();
        // Some commands only say something, and nothing ends.
        let is_said = log.len() > before && log[before..].iter().all(|l| l.starts_with("bubble") || l.starts_with("hurry")) && began.elapsed().as_millis() > 400;
        if is_said || log.iter().skip(before).any(is_end) {
            break;
        }
    }
    println!("-- {} ms", began.elapsed().as_millis());
}

fn drawing_page() -> Arc<Desk> {
    let tools = ["Selection", "Rectangle", "Diamond", "Ellipse", "Arrow", "Line", "Draw", "Text", "Eraser"];
    let mut all: Vec<Item> = tools.iter().enumerate().map(|(n, name)| item(n as u32 + 1, Kind::Radio, name)).collect();
    all.push(item(20, Kind::Document, "Excalidraw Whiteboard"));
    Desk::new(window("chrome", "Excalidraw Whiteboard - Google Chrome", all))
}

/// A news page in front, and Gmail in the tab beside it.
fn browser() -> Arc<Desk> {
    const MAIL: &str = "Inbox (3) - me@example.com - Gmail";
    let tabs = || vec![item(1, Kind::Tab, "Cricket news - ESPNcricinfo"), item(2, Kind::Tab, MAIL), field(3, "Address and search bar", ""), item(4, Kind::Button, "Open Gemini in Chrome")];
    let news = [tabs(), vec![item(5, Kind::Link, "Live scores"), item(6, Kind::Link, "IPL 2027 trade window"), item(7, Kind::Link, "Series")]].concat();
    let desk = Desk::new(window("chrome", "Cricket news - ESPNcricinfo - Google Chrome", news));
    let mail = move || {
        let rows = vec![item(8, Kind::Row, "PaisaBazaar, Your credit report is ready"), item(9, Kind::Row, "Maya Chen, Lunch on Friday?"), item(10, Kind::Row, "Hostel office, Fee receipt"), item(11, Kind::Button, "Compose")];
        window("chrome", &format!("{MAIL} - Google Chrome"), [tabs(), rows].concat())
    };
    desk.on_press(2, move |scene| *scene = mail());
    desk.on_press(8, move |scene| *scene = window("chrome", "Your credit report is ready - me@example.com - Gmail - Google Chrome", [tabs(), vec![item(12, Kind::Button, "Delete"), item(13, Kind::Button, "Reply")]].concat()));
    desk.on_press(12, move |scene| *scene = mail());
    desk
}

fn mail_program() -> Arc<Desk> {
    let inbox = || {
        window(
            "outlook",
            "Inbox",
            vec![item(1, Kind::Button, "New mail"), item(2, Kind::Item, "Maya Chen, Lunch on Friday?"), item(3, Kind::Item, "Bank, Your statement"), item(4, Kind::Button, "Reply"), item(5, Kind::Button, "Delete")],
        )
    };
    let desk = Desk::new(inbox());
    for id in [1, 4] {
        desk.on_press(id, |scene| {
            let fields = vec![field(11, "To", ""), field(12, "Subject", ""), field(13, "Body", ""), item(14, Kind::Button, "Send"), item(15, Kind::Button, "Discard")];
            *scene = window("outlook", "New message", fields);
        });
    }
    for id in [14, 15] {
        desk.on_press(id, move |scene| *scene = inbox());
    }
    desk
}

/// Prints what goes in and what comes out.
struct Printed {
    inner: Box<dyn Chat>,
    quiet: bool,
    spent: Arc<Mutex<Usage>>,
}

#[async_trait]
impl Chat for Printed {
    async fn turn(&mut self, new: Vec<Input>, news: &mut (dyn FnMut(News) + Send), stop: &Stop) -> Result<Reply, ChatError> {
        let mut letters = 0;
        for input in &new {
            match input {
                Input::Text(text) => {
                    letters += text.len();
                    if !self.quiet {
                        text.lines().for_each(|l| println!("  to the model | {l}"));
                    }
                }
                Input::Picture(p) => println!("  to the model | a picture, {} x {}, about {} tokens", p.w, p.h, p.w * p.h / 750),
                Input::Result(_) => {}
            }
        }
        println!("  -- sent, about {} tokens", letters / 4);
        let began = Instant::now();
        let mut line = String::new();
        let mut show = |n: News| {
            if let News::Text(text) = &n {
                line += text;
                while let Some(end) = line.find('\n') {
                    let whole: String = line.drain(..=end).collect();
                    println!("  {:>5} ms model | {}", began.elapsed().as_millis(), whole.trim_end());
                }
            }
            news(n);
        };
        let reply = self.inner.turn(new, &mut show, stop).await;
        if !line.is_empty() {
            println!("  {:>5} ms model | {line}", began.elapsed().as_millis());
        }
        match &reply {
            Ok(r) => {
                let u = r.usage;
                println!("  -- first word after {} ms, over after {} ms. New {}, from the cache {}, written to it {}, answer {}, ${:.6}", r.first_ms, r.total_ms, u.input, u.cache_read, u.cache_write, u.output, u.cost);
                *self.spent.lock().unwrap_or_else(PoisonError::into_inner) += u;
            }
            Err(e) => println!("  -- {e}"),
        }
        reply
    }

    async fn warm(&mut self) -> Result<(), ChatError> {
        let began = Instant::now();
        let ready = self.inner.warm().await;
        println!("-- ready after {} ms: {ready:?}", began.elapsed().as_millis());
        ready
    }

    fn spent(&self) -> Usage {
        self.inner.spent()
    }
    fn sees(&self) -> bool {
        self.inner.sees()
    }
    fn picture_box(&self) -> (u32, u32) {
        self.inner.picture_box()
    }
}

/// A model that only knows a few tricks. It is slow like a real one.
#[derive(Default)]
struct Pretend {
    spent: Usage,
    context: u64,
}

impl Pretend {
    fn answer(told: &str) -> &'static str {
        let words = told.lines().rev().find(|l| ["USER", "MORE", "CHANGED"].iter().any(|w| l.starts_with(w))).unwrap_or_default().to_lowercase();
        let has = |all: &[&str]| all.iter().any(|w| words.contains(w));
        if words.is_empty() {
            "done \"Finished\""
        } else if has(&["send"]) && told.contains("\"Send\"") {
            "press \"Send\"\ndone \"Sent\""
        } else if has(&["write", "mail", "tell"]) {
            "press \"New mail\"\nset \"To\" \"Maya Chen\"\nset \"Subject\" \"Friday\"\nset \"Body\" \"Hi Maya, I am a little late.\"\ndone \"The mail is ready\""
        } else if has(&["draw"]) {
            "draw pen <<\n<svg viewBox=\"0 0 600 400\">\n<circle cx=\"300\" cy=\"200\" r=\"90\"/>\n<path d=\"M210 200L390 200\"/>\n</svg>\n>>\ndone \"Drawn\""
        } else if has(&["teach", "show me"]) {
            "spotlight \"New mail\"\nsay \"Press New mail.\"\nuntil window \"New message\"\ndone \"Well done\""
        } else if has(&["when", "whenever"]) {
            "when window \"New message\" do say \"The window is open.\""
        } else if words.contains('?') || has(&["what", "who", "how"]) {
            "say \"I am only a pretend model. Start me with --live for a real answer.\"\ndone \"Answered\""
        } else {
            "skip"
        }
    }
}

#[async_trait]
impl Chat for Pretend {
    async fn turn(&mut self, new: Vec<Input>, news: &mut (dyn FnMut(News) + Send), stop: &Stop) -> Result<Reply, ChatError> {
        let began = Instant::now();
        let told = new.iter().filter_map(|i| if let Input::Text(t) = i { Some(t.as_str()) } else { None }).collect::<Vec<_>>().join("\n");
        let answer = Pretend::answer(&told);
        let write = async {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            for word in answer.split_inclusive([' ', '\n']) {
                news(News::Text(word.into()));
                tokio::time::sleep(std::time::Duration::from_millis(8)).await;
            }
        };
        tokio::select! {
            () = stop.cancelled() => return Err(ChatError::Stopped),
            () = write => {}
        }
        let usage = Usage { input: told.len() as u64 / 4, cache_read: self.context, output: answer.len() as u64 / 4, ..Usage::default() };
        self.context += usage.input + usage.output;
        self.spent += usage;
        Ok(Reply { text: answer.into(), usage, context: self.context, first_ms: 400, total_ms: began.elapsed().as_millis() as u32, ..Reply::default() })
    }
    fn spent(&self) -> Usage {
        self.spent
    }
}
