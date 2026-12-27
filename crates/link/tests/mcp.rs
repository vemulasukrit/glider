//! MCP between real processes, both ways. The other side is always a small program of
//! our own.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::{env, fs, process};

use glider_core::{CallResult, Deck, Outside, Risk, Stop};
use glider_link::mcp;
use serde_json::{Value, json};
use tokio::time::sleep;

const FAKE: &str = env!("CARGO_BIN_EXE_glider_fake_agent");

// ---------------------------------------------------------------- Glider as a server

/// `glider --mcp` with a small deck, seen the way Claude Code sees it.
struct Served {
    process: Child,
    into: Option<ChildStdin>,
    out: BufReader<ChildStdout>,
}

impl Served {
    fn start() -> Served {
        let pipe = Stdio::piped;
        let mut process = Command::new(FAKE).arg("--mcp").stdin(pipe()).stdout(pipe()).stderr(pipe()).spawn().unwrap();
        let (into, out) = (process.stdin.take(), BufReader::new(process.stdout.take().unwrap()));
        let mut served = Served { process, into, out };
        let hello = json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}});
        assert_eq!(served.ask(0, "initialize", hello)["result"]["serverInfo"]["name"], "glider");
        served.say(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        served
    }

    fn say(&mut self, message: Value) {
        self.into.as_mut().unwrap().write_all(format!("{message}\n").as_bytes()).unwrap();
    }

    /// The next line must be the answer. Anything else on stdout fails the test.
    fn ask(&mut self, id: u32, method: &str, params: Value) -> Value {
        self.say(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"));
        assert_eq!(answer["id"], id, "{line}");
        answer
    }

    fn call(&mut self, id: u32, name: &str, input: Value) -> Value {
        self.ask(id, "tools/call", json!({"name": name, "arguments": input}))["result"].clone()
    }

    /// Closes the connection like Claude Code does. Gives how long the program took to
    /// end, and what it had printed besides the protocol.
    fn leave(mut self) -> (Duration, String) {
        let began = Instant::now();
        drop(self.into.take());
        assert!(self.process.wait().unwrap().success());
        let took = began.elapsed();
        let mut rest = String::new();
        self.out.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "", "something was printed after the last answer");
        let mut complaints = String::new();
        self.process.stderr.take().unwrap().read_to_string(&mut complaints).unwrap();
        (took, complaints)
    }
}

/// Claude Code waits 300 ms and then ends the program by force.
const PATIENCE: Duration = Duration::from_millis(300);

#[test]
fn only_the_protocol_goes_to_stdout() {
    let mut served = Served::start();
    assert_eq!(served.ask(1, "tools/list", json!({}))["result"]["tools"].as_array().unwrap().len(), 5);
    assert_eq!(served.call(2, "echo", json!({"text": "Grüße 🙂"}))["content"][0]["text"], "Grüße 🙂");
    // This tool prints, and starts a program that prints.
    assert_eq!(served.call(3, "chatter", json!({}))["content"][0]["text"], "quiet");
    let picture = served.call(4, "picture", json!({"bytes": 1_500_000}))["content"][1].clone();
    assert_eq!((picture["mimeType"].as_str(), picture["data"].as_str().map(str::len)), (Some("image/jpeg"), Some(2_000_000)));
    let (_, complaints) = served.leave();
    assert!(complaints.contains("a careless print") && complaints.contains("a careless program"), "{complaints}");
}

#[test]
fn it_ends_before_the_client_loses_patience() {
    // The best of a few tries. Other programs can make a single one slow at any time; a
    // mistake of ours makes all of them slow.
    let quickest = |once: fn() -> Duration| (0..5).map(|_| once()).min().unwrap();
    let idle = quickest(|| Served::start().leave().0);
    assert!(idle < PATIENCE, "{idle:?}");

    // Also in the middle of things, even if a tool does not want to stop.
    let busy = quickest(|| {
        let mut served = Served::start();
        for (id, name) in [(1, "wait"), (2, "stubborn")] {
            served.say(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name}}));
        }
        served.ask(3, "tools/list", json!({}));
        let began = Instant::now();
        drop(served.into.take());
        assert!(served.process.wait().unwrap().success());
        began.elapsed()
    });
    assert!(busy < PATIENCE, "{busy:?}");
}

// ---------------------------------------------------------------- other servers for Glider

/// A file that shows what a server has gone through: "x" for a start, "." for a
/// peaceful end. While it runs, nobody else can open the file for writing.
struct Life(PathBuf);

impl Life {
    fn new(name: &str) -> Life {
        let file = env::temp_dir().join(format!("glider-mcp-{}-{name}", process::id()));
        let _ = fs::remove_file(&file);
        Life(file)
    }
    fn story(&self) -> String {
        fs::read_to_string(&self.0).unwrap_or_default()
    }
    /// Waits until the server has ended.
    async fn whole_story(&self) -> String {
        let began = Instant::now();
        while File::options().append(true).open(&self.0).is_err() {
            assert!(began.elapsed() < Duration::from_secs(20), "the server was left behind");
            sleep(Duration::from_millis(5)).await;
        }
        self.story()
    }
}

impl Drop for Life {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn server(life: &Life, how: &[&str]) -> Outside {
    let args = ["mcp-server"].iter().chain(how).map(|a| a.to_string()).collect();
    let env = BTreeMap::from([("LIFE_FILE".into(), life.0.display().to_string()), ("FAKE_SETTING".into(), "from the settings".into())]);
    Outside { name: "My Notes".into(), command: FAKE.into(), args, env, on: true }
}

async fn open(life: &Life, how: &[&str]) -> Arc<dyn Deck> {
    let deck = mcp::outside(&[server(life, how)]).await.pop().unwrap();
    until_ready(&deck).await;
    deck
}

async fn until_ready(deck: &Arc<dyn Deck>) {
    let began = Instant::now();
    while deck.tools().is_empty() {
        assert!(began.elapsed() < Duration::from_secs(30), "it never started");
        sleep(Duration::from_millis(10)).await;
    }
}

async fn call(deck: &Arc<dyn Deck>, name: &str, input: Value) -> CallResult {
    deck.call(&format!("My_Notes__{name}"), input, &Stop::new()).await
}

#[tokio::test]
async fn a_server_becomes_a_deck() {
    let life = Life::new("deck");
    // It also prints things that do not belong into the protocol.
    let deck = open(&life, &["--noisy"]).await;
    let tools = deck.tools();
    assert_eq!(tools.len(), 9);
    assert_eq!((tools[0].name.as_str(), tools[0].about.as_str()), ("My_Notes__echo", "Says it again."));
    assert_eq!(tools[0].schema, json!({"type": "object", "properties": {"text": {"type": "string"}}}));

    assert_eq!(call(&deck, "echo", json!({"text": "hi"})).await.text, "hi");
    assert_eq!(call(&deck, "setting", json!({})).await.text, "from the settings");
    let huge = call(&deck, "huge", json!({})).await.text;
    assert!(huge.starts_with("begin word") && huge.ends_with("word  end") && huge.chars().count() < 17_000, "{}", huge.len());
    let shot = call(&deck, "shot", json!({})).await;
    let picture = shot.picture.unwrap();
    assert_eq!((shot.text.as_str(), picture.w, picture.h, picture.mime), ("look", 1, 1, "image/png"));
    let no = call(&deck, "refuse", json!({})).await;
    assert_eq!((no.text.as_str(), no.failed), ("There is no such note.", true));
    assert!(call(&deck, "unheard_of", json!({})).await.failed);

    let ask = deck.risk("My_Notes__delete_note", &json!({"text": "Tuesday"})).unwrap();
    assert_eq!((ask.risk, ask.title.as_str(), ask.detail.as_str()), (Risk::Delete, "Let “My Notes” do this: Delete note?", "text: Tuesday"));
    assert!(deck.risk("My_Notes__read_note", &json!({})).is_none() && deck.risk("My_Notes__echo", &json!({})).is_none());

    assert_eq!(life.story(), "x");
    drop(deck);
    life.whole_story().await;
}

#[tokio::test]
async fn a_server_may_put_its_things_in_order() {
    // On a very busy PC its half second can be too short. Not five times in a row.
    for _ in 0..5 {
        let (life, other) = (Life::new("order"), Life::new("order-hand-over"));
        drop((open(&life, &[]).await, open(&other, &["--hand-over"]).await));
        if (life.whole_story().await.as_str(), other.whole_story().await.as_str()) == ("x.", "x.") {
            return;
        }
    }
    panic!("they were not given the time to end by themselves");
}

#[tokio::test]
async fn a_server_that_dies_gets_one_more_chance() {
    let life = Life::new("dies");
    let deck = open(&life, &[]).await;
    let lost = call(&deck, "die", json!({})).await;
    assert!(lost.failed && lost.text.contains("It may be half done") && lost.text.ends_with("It said: Error: the disk is full"), "{}", lost.text);
    // Still offered, because the next call starts it again.
    assert_eq!(deck.tools().len(), 9);
    assert_eq!(call(&deck, "echo", json!({"text": "back"})).await.text, "back");
    assert_eq!(life.story(), "xx");
    call(&deck, "die", json!({})).await;
    let lost = call(&deck, "echo", json!({"text": "?"})).await;
    assert!(lost.failed && lost.text == "“My Notes” keeps stopping. It said: Error: the disk is full", "{}", lost.text);
    assert_eq!(life.story(), "xx");
}

#[tokio::test]
async fn a_death_is_noticed_even_if_something_holds_the_line_open() {
    let life = Life::new("clinging");
    let deck = open(&life, &["--clinging"]).await;
    let began = Instant::now();
    let lost = call(&deck, "die", json!({})).await;
    assert!(lost.failed && lost.text.ends_with("It said: Error: the disk is full"), "{}", lost.text);
    assert_eq!(call(&deck, "echo", json!({"text": "back"})).await.text, "back");
    assert!(began.elapsed() < Duration::from_secs(15), "it waited for the wrong program");
    drop(deck);
    life.whole_story().await;
}

#[tokio::test]
async fn a_server_may_hand_over_to_another_program() {
    let life = Life::new("hand-over");
    let deck = open(&life, &["--hand-over"]).await;
    for _ in 0..3 {
        // The first program has ended by now, and that is fine.
        sleep(Duration::from_millis(300)).await;
        assert_eq!(call(&deck, "echo", json!({"text": "still here"})).await.text, "still here");
    }
    assert_eq!(life.story(), "x", "it was started again for nothing");
    drop(deck);
    life.whole_story().await;
}

#[tokio::test]
async fn an_impatient_user_does_not_use_up_that_chance() {
    let life = Life::new("impatient");
    let deck = open(&life, &["--slow-start"]).await;
    call(&deck, "die", json!({})).await;
    // Stopped while the server is being started again.
    let stop = Stop::new();
    let (got, ()) = tokio::join!(deck.call("My_Notes__echo", json!({}), &stop), async {
        while life.story() != "xx" {
            sleep(Duration::from_millis(5)).await;
        }
        stop.cancel();
    });
    assert_eq!(got.text, "Stopped.");
    assert_eq!(call(&deck, "echo", json!({"text": "back"})).await.text, "back");
    assert_eq!(life.story(), "xxx");
    drop(deck);
    life.whole_story().await;
}

#[tokio::test]
async fn stopping_a_call_reaches_the_server() {
    let life = Life::new("stop");
    let deck = open(&life, &[]).await;
    let stop = Stop::new();
    let (got, ()) = tokio::join!(deck.call("My_Notes__sleep", json!({}), &stop), async {
        sleep(Duration::from_millis(100)).await;
        stop.cancel();
    });
    assert_eq!((got.text.as_str(), got.failed), ("Stopped.", true));
    // This server ends when it hears of the cancellation. No other server would.
    assert_eq!(life.whole_story().await, "x");
}

#[tokio::test]
async fn a_slow_server_joins_later() {
    let (slow, quick) = (Life::new("slow"), Life::new("quick"));
    let list = [server(&slow, &["--slow-start"]), Outside { name: "Quick".into(), ..server(&quick, &[]) }];
    let decks = mcp::outside(&list).await;
    assert!(decks[0].tools().is_empty(), "it waited for the slow one");
    until_ready(&decks[1]).await;
    assert_eq!(decks[1].tools().len(), 9);
    until_ready(&decks[0]).await;
    assert_eq!(call(&decks[0], "echo", json!({"text": "here"})).await.text, "here");
    drop(decks);
    // Both have ended, and each was started once.
    let stories = [slow.whole_story().await, quick.whole_story().await];
    assert!(stories.iter().all(|story| story.matches('x').count() == 1), "{stories:?}");
}

#[tokio::test]
async fn a_server_nobody_wants_any_more_does_not_finish_starting() {
    let life = Life::new("unwanted");
    let decks = mcp::outside(&[server(&life, &["--stuck"])]).await;
    while life.story().is_empty() {
        sleep(Duration::from_millis(5)).await;
    }
    drop(decks);
    assert_eq!(life.whole_story().await, "x");
}

#[tokio::test]
async fn the_settings_page_hears_what_is_wrong() {
    let life = Life::new("check");
    let why = mcp::check(&server(&life, &["--die-early"])).await.unwrap_err();
    assert_eq!(why, "It stopped before it was ready. It said: Error: the config file is missing");
    assert_eq!(mcp::check(&server(&life, &[])).await.unwrap().len(), 9);
    // Checking leaves nothing running.
    assert!(life.whole_story().await.starts_with("xx"));
}

/// Both halves at once: Glider using another Glider.
#[tokio::test]
async fn glider_can_use_glider() {
    let other = Outside { name: "glider".into(), command: FAKE.into(), args: vec!["--mcp".into()], on: true, ..Outside::default() };
    let deck = mcp::outside(&[other]).await.pop().unwrap();
    until_ready(&deck).await;
    assert_eq!(deck.tools().len(), 5);
    let shot = deck.call("glider__picture", json!({"bytes": 400_000}), &Stop::new()).await;
    // Not a real picture, so its size can't be read. It is still passed on or said plainly.
    assert!(shot.text.starts_with("here"), "{}", shot.text);
    assert_eq!(deck.call("glider__echo", json!({"text": "ping"}), &Stop::new()).await.text, "ping");
}
