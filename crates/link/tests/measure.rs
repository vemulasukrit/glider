//! Real numbers from this PC, and not a test. Nothing appears on the screen, and the
//! agents are pretend programs, so this measures Glider's part and not theirs.
//!
//! cargo test -p glider-link --test measure -- --ignored --nocapture

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs, process};

use async_trait::async_trait;
use glider_core::{AgentNews, Area, CallResult, Deck, Engine, Outside, Picture, Settings, Stop, Tool};
use glider_link::agents::{self, Nobody, Place};
use glider_link::{mcp, pipe};
use serde_json::{Value, json};
use tokio::time::sleep;

const FAKE: &str = env!("CARGO_BIN_EXE_glider_fake_agent");

/// Tools that take no time themselves.
#[derive(Default)]
struct Instantly {
    /// When a tool that waits heard that it should stop.
    noticed: Mutex<Option<Instant>>,
}

#[async_trait]
impl Deck for Instantly {
    fn tools(&self) -> Vec<Tool> {
        (0..25).map(|n| Tool { name: format!("tool_{n}"), about: "x".repeat(300), schema: json!({"type": "object"}) }).collect()
    }
    async fn call(&self, name: &str, _: Value, stop: &Stop) -> CallResult {
        if name == "wait" {
            stop.cancelled().await;
            *self.noticed.lock().unwrap() = Some(Instant::now());
        }
        let picture = (name == "picture").then(|| {
            let bytes: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
            Picture { w: 1176, h: 784, covers: Area::default(), bytes: bytes.into(), mime: "image/png", print: 0 }
        });
        CallResult { text: "ok".into(), picture, ..CallResult::default() }
    }
}

fn show(what: &str, mut times: Vec<Duration>) {
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let (middle, worst) = (times[times.len() / 2], times[times.len() - 1]);
    println!("{what:<62} middle {:>8.2} ms   worst {:>8.2} ms   ({} times)", ms(middle), ms(worst), times.len());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures, and uses the pipe the real app uses"]
async fn the_pipe() {
    let mut times = Vec::new();
    for _ in 0..50 {
        let began = Instant::now();
        assert!(pipe::join().await.is_none(), "Glider is running. Close it to measure.");
        times.push(began.elapsed());
    }
    show("pipe: join, app closed", times);

    let deck = Arc::new(Instantly::default());
    let hosting = tokio::spawn(pipe::host(deck.clone()));
    sleep(Duration::from_millis(100)).await;
    let mut times = Vec::new();
    for _ in 0..50 {
        let began = Instant::now();
        assert_eq!(pipe::join().await.unwrap().tools().len(), 25);
        times.push(began.elapsed());
    }
    show("pipe: join with 25 tools, app open", times);

    let guest = pipe::join().await.unwrap();
    for (what, name, count) in [("pipe: call and answer", "x", 1000), ("pipe: call and answer with a picture of 300 KB", "picture", 100)] {
        let mut times = Vec::new();
        for _ in 0..count {
            let began = Instant::now();
            assert!(!guest.call(name, json!({}), &Stop::new()).await.failed);
            times.push(began.elapsed());
        }
        show(what, times);
    }

    let (mut returned, mut noticed) = (Vec::new(), Vec::new());
    for _ in 0..50 {
        let stop = Stop::new();
        let (_, began) = tokio::join!(guest.call("wait", json!({}), &stop), async {
            sleep(Duration::from_millis(20)).await;
            let began = Instant::now();
            stop.cancel();
            began
        });
        returned.push(began.elapsed());
        let heard = loop {
            if let Some(heard) = deck.noticed.lock().unwrap().take() {
                break heard;
            }
            sleep(Duration::from_millis(1)).await;
        };
        noticed.push(heard - began);
    }
    show("pipe: stop, until the caller is free", returned);
    show("pipe: stop, until the tool in the app knows", noticed);
    hosting.abort();
}

#[test]
#[ignore = "measures"]
fn the_server() {
    let (mut greeting, mut calls, mut pictures) = (Vec::new(), Vec::new(), Vec::new());
    let (mut leaving, mut leaving_busy) = (Vec::new(), Vec::new());
    for round in 0..20 {
        let began = Instant::now();
        let mut process = Command::new(FAKE).arg("--mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (mut into, mut out) = (process.stdin.take().unwrap(), BufReader::new(process.stdout.take().unwrap()));
        let mut ask = |method: &str, params: Value, answered: bool| {
            let began = Instant::now();
            writeln!(into, "{}", json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})).unwrap();
            let mut line = String::new();
            if answered {
                out.read_line(&mut line).unwrap();
            }
            began.elapsed()
        };
        ask("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}), true);
        greeting.push(began.elapsed());
        for _ in 0..20 {
            calls.push(ask("tools/call", json!({"name": "echo", "arguments": {"text": "x"}}), true));
        }
        for _ in 0..3 {
            pictures.push(ask("tools/call", json!({"name": "picture", "arguments": {"bytes": 300_000}}), true));
        }
        let busy = round % 2 == 1;
        if busy {
            ask("tools/call", json!({"name": "stubborn"}), false);
            std::thread::sleep(Duration::from_millis(50));
        }
        let began = Instant::now();
        drop(into);
        assert!(process.wait().unwrap().success());
        if busy { &mut leaving_busy } else { &mut leaving }.push(began.elapsed());
    }
    show("mcp serve: start of the process to the answer to the greeting", greeting);
    show("mcp serve: call and answer", calls);
    show("mcp serve: call and answer with a picture of 300 KB", pictures);
    show("mcp serve: stdin closed to end of the process", leaving);
    show("mcp serve: the same, with a tool that does not stop", leaving_busy);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures"]
async fn other_servers() {
    let (mut opening, mut calls, mut stopping) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..10 {
        let server = Outside { name: "s".into(), command: FAKE.into(), args: vec!["mcp-server".into()], on: true, ..Outside::default() };
        let began = Instant::now();
        let decks = mcp::outside(&[server]).await;
        assert_eq!(decks[0].tools().len(), 9);
        opening.push(began.elapsed());
        for _ in 0..50 {
            let began = Instant::now();
            assert_eq!(decks[0].call("s__echo", json!({"text": "x"}), &Stop::new()).await.text, "x");
            calls.push(began.elapsed());
        }
        let stop = Stop::new();
        let (_, began) = tokio::join!(decks[0].call("s__sleep", json!({}), &stop), async {
            sleep(Duration::from_millis(20)).await;
            let began = Instant::now();
            stop.cancel();
            began
        });
        stopping.push(began.elapsed());
    }
    show("mcp outside: start of a server until its tools are there", opening);
    show("mcp outside: call and answer", calls);
    show("mcp outside: stop, until the caller is free", stopping);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures"]
async fn the_agents() {
    let home = env::temp_dir().join(format!("glider-measure-{}", process::id()));
    for engine in [Engine::ClaudeCode, Engine::Codex, Engine::Agent("gemini".into())] {
        let (mut cold, mut warm, mut stopping, mut resting) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for _ in 0..10 {
            let place = Place { program: Some(FAKE.into()), glider: PathBuf::from(r"C:\glider.exe"), home: home.clone() };
            let settings = Settings { engine: engine.clone(), ..Settings::default() };
            let began = Instant::now();
            let mut opened = agents::open_in(&settings, Arc::new(Nobody), place).unwrap();
            cold.push(first_word(&mut opened.agent, "hello", None).await - began);
            for _ in 0..10 {
                let began = Instant::now();
                warm.push(first_word(&mut opened.agent, "hello", None).await - began);
            }
            let stop = Stop::new();
            let pressed = first_word(&mut opened.agent, "slow", Some(&stop)).await;
            stopping.push(pressed.elapsed());
            first_word(&mut opened.agent, "hello", None).await;
            resting.push(pressed.elapsed());
        }
        let name = format!("{engine:?}");
        show(&format!("{name}: opened to first word"), cold);
        show(&format!("{name}: asked to first word, already open"), warm);
        show(&format!("{name}: stop, until the caller is free"), stopping);
        show(&format!("{name}: stop, until the next request is answered"), resting);
    }
    let began = Instant::now();
    let found = agents::found();
    println!("agents found on this PC: {} in {:.1} ms (nothing was started)", found.len(), began.elapsed().as_secs_f64() * 1000.0);
    let _ = fs::remove_dir_all(home);
}

/// Asks, and gives the moment the first word came. `stop` is pressed at that moment.
async fn first_word(agent: &mut Box<dyn glider_core::Agent>, words: &str, stop: Option<&Stop>) -> Instant {
    let mut first = None;
    let never = Stop::new();
    let mut news = |n| {
        if matches!(n, AgentNews::Text(_)) && first.is_none() {
            first = Some(Instant::now());
            if let Some(stop) = stop {
                stop.cancel();
            }
        }
    };
    let answer = agent.ask(words.into(), None, &mut news, stop.unwrap_or(&never)).await;
    assert_eq!(answer.is_ok(), stop.is_none());
    first.expect("it said nothing")
}
