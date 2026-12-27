//! How long the user waits: sentences are spoken word by word on a pretend PC, and the time from the last word to the
//! first real step is measured. Nothing on the real screen is touched and no model is asked.
//!
//! ```text
//! cargo run -p glider-brain --example race              the ear writes a full stop with the last word
//! cargo run -p glider-brain --example race -- --bare    it does not, so the silence behind the sentence has to tell
//! ```
//!
//! Two clocks: "heard" begins when the last word reaches Glider, "spoken" adds what the ear itself needs (0.6 s).
//! The pretend model answers as late as the real one did when it was measured, and only its waiting is pretended.

mod desk;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use desk::{Desk, Stagehand, field, item, window};
use glider_brain::mind::{Lane, NoMind};
use glider_brain::{Body, Brain, Doors, OpenChat};
use glider_core::*;

/// Claude Sonnet, first whole line, the middle of eight everyday requests on 2026-12-25.
const MODEL_MS: u64 = 1070;
const EAR_MS: i64 = 600;
const PER_WORD_MS: u64 = 370;

/// What is said, what has to happen first, and whether code alone should do it.
const SAID: [(&str, &str, bool); 34] = [
    ("scroll down", "scroll 5 0", true),
    ("scroll down a bit", "scroll", true),
    ("Go back", "key alt+left", true),
    ("open YouTube", "open https://www.youtube.com", true),
    ("Can you open Gmail for me", "open https://mail.google.com", true),
    ("open notepad", "open notepad", true),
    ("new tab", "key ctrl+t", true),
    ("close this tab", "key ctrl+w", true),
    ("go to the third tab", "key ctrl+3", true),
    ("search for red pandas on YouTube", "open https://www.youtube.com/results?search_query=red+pandas", true),
    ("Google how tall is the Eiffel Tower", "open https://www.google.com/search?q=how+tall+is+the+Eiffel+Tower", true),
    ("search for invoices", "write Search mail = invoices", true),
    ("go to drafts", "press Drafts", true),
    ("click compose", "press Compose", true),
    ("open settings", "press Settings", true),
    ("press the settings button", "press Settings", true),
    ("press escape", "key escape", true),
    ("press control shift t", "key ctrl+shift+t", true),
    ("select all", "key ctrl+a", true),
    ("copy that", "key ctrl+c", true),
    ("undo that", "key ctrl+z", true),
    ("zoom in", "key ctrl+", true),
    ("tick remember me", "toggle Remember me", true),
    ("switch to Spotify", "window Spotify Premium Focus", true),
    ("minimize Spotify", "window Spotify Premium Minimize", true),
    ("go to the bottom", "key", true),
    ("refresh the page", "key f5", true),
    ("open notepad and type Hello World", "open notepad", true),
    ("open notepad and write a poem about rain", "open notepad", true),
    ("search for flights to Goa on google and tell me the cheapest", "open https://www.google.com/search?q=flights+to+Goa", true),
    ("play blinding lights on YouTube", "open https://www.youtube.com/results?search_query=blinding+lights", true),
    ("write to Maya that I am late", "press Compose", false),
    ("I want to answer the bank mail", "press Compose", false),
    ("get rid of this window and show me what Ravi said", "press Compose", false),
];

/// New ways to say things, written down before anybody looked whether they work. "" = only the model may act.
const FRESH: [(&str, &str, bool); 44] = [
    ("can you scroll down a little bit", "scroll", true),
    ("keep going down", "scroll", true),
    ("scroll back to the top", "key ctrl+home", true),
    ("take me to YouTube", "open https://www.youtube.com", true),
    ("okay now open up Google Docs", "open https://docs.google.com", true),
    ("pull up my Gmail", "open https://mail.google.com", true),
    ("I want to go to Reddit", "open https://www.reddit.com", true),
    ("open Google Chrome", "open Google Chrome", true),
    ("open a new tab", "key ctrl+t", true),
    ("open a new tab and go to GitHub", "key ctrl+t", true),
    ("close the tab", "key ctrl+w", true),
    ("reopen the last tab", "key ctrl+shift+t", true),
    ("go to the next tab", "key ctrl+tab", true),
    ("go to the previous tab", "key ctrl+shift+tab", true),
    ("look up the weather in Mumbai", "open https://www.google.com/search", true),
    ("search Google for the best laptop under fifty thousand", "open https://www.google.com/search", true),
    ("search on YouTube for how to tie a tie", "open https://www.youtube.com/results", true),
    ("find lo fi music on YouTube", "open https://www.youtube.com/results", true),
    ("search my mail for the electricity bill", "write Search mail", true),
    ("open my drafts", "press Drafts", true),
    ("go to my inbox", "press Inbox", true),
    ("show me the sent mails", "press Sent", true),
    ("click on settings", "press Settings", true),
    ("hit compose", "press Compose", true),
    ("click the compose button please", "press Compose", true),
    ("press enter", "key enter", true),
    ("hit the escape key", "key escape", true),
    ("save this file", "key ctrl+s", true),
    ("paste it here", "key ctrl+v", true),
    ("undo the last thing", "key ctrl+z", true),
    ("make the page bigger", "key ctrl+plus", true),
    ("check the remember me box", "toggle Remember me", true),
    ("go to Spotify", "window Spotify Premium Focus", true),
    ("bring up Word", "window Report.docx - Word Focus", true),
    ("minimize this window", "window", true),
    ("find the word invoice on this page", "key ctrl+f", true),
    ("reply to Ravi and tell him I am coming", "press Compose", false),
    ("open the mail from the bank", "press Bank", true),
    ("delete the mail from the bank", "press Compose", false),
    ("type a short thank you note to Ravi", "press Compose", false),
    ("search for a gift for my mother that she would like", "press Compose", false),
    ("go to the one we looked at yesterday", "press Compose", false),
    ("open the settings and turn on dark mode", "press Settings", true),
    ("don't open Gmail open YouTube", "press Compose", false),
];

#[tokio::main]
async fn main() {
    let file = std::env::args().skip_while(|a| a != "--exam").nth(1);
    let list: &'static [(&str, &str, bool)] = if let Some(file) = file { exam(&file) } else if std::env::args().any(|a| a == "--fresh") { &FRESH } else { &SAID };
    let bare = std::env::args().any(|a| a == "--bare");
    // Every sentence has its own PC, so they can all be spoken at the same time.
    let all: Vec<_> = list.iter().map(|&(said, wanted, code)| tokio::spawn(async move { (said, wanted, code, one(said, bare).await) })).collect();
    let (mut code_ms, mut model_ms, mut wrong) = (Vec::new(), Vec::new(), 0);
    println!("{:<64}{:>9}{:>9}  first step", "said", "heard", "spoken");
    for race in all {
        let (said, wanted, code, (first, asked, asked_ms)) = race.await.expect("a race ends");
        // The pretend model always presses the same button, and is asked back if that has nothing to do with the words.
        if !code && first.is_none() && asked {
            model_ms.push(asked_ms);
            if asked_ms > 1500 {
                println!("{said:<64}{asked_ms:>6} ms  LATE (model)");
            }
            continue;
        }
        let Some((ms, step)) = first else {
            println!("{said:<64}{:>9}{:>9}  NOTHING", "-", "-");
            wrong += 1;
            continue;
        };
        let small = |t: &str| t.to_lowercase().replace("https://", "").replace("www.", "").replace("write search mail = ", if wanted.starts_with("type") { "type " } else { "write search mail = " });
        // A page that moved on the first words is put right by the ones behind: that is judged by all the steps together.
        let fits = small(&step).contains(&small(wanted)) && (code || asked);
        wrong += usize::from(!fits);
        println!("{said:<64}{ms:>6} ms{:>6} ms  {step}{}{}", ms + EAR_MS, if asked { "  (model)" } else { "" }, if fits { "" } else { "  <- WRONG" });
        if code { code_ms.push(ms) } else { model_ms.push(ms) }
    }
    for (name, mut ms) in [("by code", code_ms), ("by the model", model_ms)] {
        ms.sort_unstable();
        if let (Some(worst), Some(middle)) = (ms.last(), ms.get(ms.len() / 2)) {
            println!("{name}: {} sentences, middle {middle} ms, worst {worst} ms after the last word was heard ({} and {} ms after it was spoken)", ms.len(), middle + EAR_MS, worst + EAR_MS);
        }
    }
    println!("{wrong} wrong or missing");
}

/// Sentences that somebody else wrote: what is said, "code" or "mind", and the first step, with tabs between them.
fn exam(file: &str) -> &'static [(&'static str, &'static str, bool)] {
    let text: &'static str = std::fs::read_to_string(file).expect("the file with the sentences").leak();
    let line = |l: &'static str| {
        let mut parts = l.split('\t').map(str::trim);
        Some((parts.next().filter(|s| !s.is_empty())?, parts.next()? == "code", parts.next().unwrap_or_default())).map(|(said, code, step)| (said, if code { step } else { "press Compose" }, code))
    };
    text.lines().filter_map(line).collect::<Vec<_>>().leak()
}

/// The first step and how many ms after the last word it came (below zero: while still speaking), and whether a model wrote it.
async fn one(said: &'static str, bare: bool) -> (Option<(i64, String)>, bool, i64) {
    let (desk, face) = (mail_page(), Arc::new(Stagehand::default()));
    let wrote: Arc<Mutex<Option<Instant>>> = Arc::default();
    let mark = wrote.clone();
    let chat: OpenChat = Arc::new(move |_| Ok(Box::new(Late { wrote: mark.clone() })));
    let began = Instant::now();
    let lane = |model: &str| Lane { model: model.into(), effort: Effort::Low, fast: false };
    let doors = Doors {
        library: None,
        imagine: None,
        free: Default::default(),
        chat,
        agent: Arc::new(|_| Err(ChatError::Other("none here".into()))),
        mind: Arc::new(NoMind { quick: lane("claude-sonnet-5-6"), strong: lane("claude-opus-5-6") }),
        clock: Arc::new(move || began.elapsed().as_secs_f64()),
    };
    desk.slow_reading(Duration::from_millis(60));
    let body = Body { eyes: desk.clone(), hands: desk.clone(), face: face.clone(), talk: face.clone() };
    let brain = Brain::start(body, Settings::default(), Vec::new(), doors);
    brain.get_ready();
    tokio::time::sleep(Duration::from_millis(400)).await;
    let (take, at) = (1, began.elapsed().as_secs_f64());
    brain.hear(Heard::Began { take, at });
    let words: Vec<&str> = said.split(' ').collect();
    let mut last = Instant::now();
    for n in 1..=words.len() {
        tokio::time::sleep(Duration::from_millis(PER_WORD_MS)).await;
        let stop = if n == words.len() && !bare { "." } else { "" };
        last = Instant::now();
        brain.hear(Heard::Words { take, text: words[..n].join(" ") + stop, calm: false, at });
    }
    brain.hear(Heard::Ended { take, at });
    tokio::time::sleep(Duration::from_millis(250)).await;
    let text = format!("{said}{}", if bare { "" } else { "." });
    brain.hear(Heard::Final { take, text, by: By::Call, at });
    let until = Instant::now() + Duration::from_secs(8);
    while desk.times().is_empty() && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let mut first = desk.times().first().copied().zip(desk.log().first().cloned());
    if first.as_ref().is_some_and(|(_, step)| step.starts_with("scroll")) {
        // "Scroll down", "a bit": what counts is where the page is in the end.
        tokio::time::sleep(Duration::from_millis(700)).await;
        let far: i32 = desk.log().iter().filter_map(|l| l.strip_prefix("scroll ")?.split(' ').next()?.parse::<i32>().ok()).sum();
        let key = desk.log().iter().find(|l| l.starts_with("key ")).cloned();
        if let Some((_, step)) = &mut first {
            *step = key.map_or(format!("scroll {far} 0"), |k| format!("{k}, scroll {far} 0"));
        }
    }
    let model = *wrote.lock().unwrap_or_else(PoisonError::into_inner);
    let asked = model.is_some_and(|m| first.as_ref().is_none_or(|(t, _)| m <= *t));
    let asked_ms = model.map_or(0, |m| if m >= last { (m - last).as_millis() as i64 } else { 0 });
    (first.map(|(t, step)| (if t >= last { (t - last).as_millis() as i64 } else { -((last - t).as_millis() as i64) }, step)), asked, asked_ms)
}

fn mail_page() -> Arc<Desk> {
    let items = vec![
        item(1, Kind::Link, "Inbox 12"),
        item(2, Kind::Link, "Drafts"),
        item(3, Kind::Link, "Sent"),
        item(4, Kind::Button, "Compose"),
        Item { focused: true, ..field(5, "Search mail", "") },
        item(6, Kind::Check, "Remember me"),
        item(7, Kind::Button, "Settings"),
        item(8, Kind::Row, "Bank, Your statement"),
        item(9, Kind::Row, "Ravi, Are you coming?"),
    ];
    let mut scene = window("chrome", "Inbox (12) - Gmail - Google Chrome", items);
    let other = |app: &str, title: &str| WindowInfo { app: app.into(), title: title.into(), ..WindowInfo::default() };
    scene.others = vec![other("spotify", "Spotify Premium"), other("winword", "Report.docx - Word")];
    Desk::new(scene)
}

/// Always presses "Compose", as late as the real model.
struct Late {
    wrote: Arc<Mutex<Option<Instant>>>,
}

#[async_trait]
impl Chat for Late {
    async fn turn(&mut self, _: Vec<Input>, news: &mut (dyn FnMut(News) + Send), stop: &Stop) -> Result<Reply, ChatError> {
        tokio::select! {
            () = stop.cancelled() => return Err(ChatError::Stopped),
            () = tokio::time::sleep(Duration::from_millis(MODEL_MS)) => {}
        }
        self.wrote.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(Instant::now);
        news(News::Text("press \"Compose\"\ndone \"Ready\"\n".into()));
        Ok(Reply::default())
    }
    fn spent(&self) -> Usage {
        Usage::default()
    }
}
