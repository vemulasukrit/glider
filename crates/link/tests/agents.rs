//! The three kinds of agents, played by a small program of our own. No real one is ever
//! started here: those belong to the user, and every word costs money.

use std::future::pending;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs, process};

use async_trait::async_trait;
use glider_core::{AgentNews, Approval, Area, ChatError, Decision, Engine, Picture, Question, Settings, Stop};
use glider_link::agents::{self, Asker, Opened, Place};
use serde_json::Value;

const FAKE: &str = env!("CARGO_BIN_EXE_glider_fake_agent");

fn kinds() -> [Engine; 3] {
    // Only the name: Glider knows by itself how to make Gemini speak the protocol.
    [Engine::ClaudeCode, Engine::Codex, Engine::Agent("gemini".into())]
}

/// A pretend home for Glider, in which the pretend programs work.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let folder = env::temp_dir().join(format!("glider-agents-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Home(folder)
    }

    fn open(&self, engine: &Engine, asker: Arc<dyn Asker>) -> Opened {
        self.open_with(Settings { engine: engine.clone(), ..Settings::default() }, asker)
    }

    fn open_with(&self, settings: Settings, asker: Arc<dyn Asker>) -> Opened {
        let place = Place { program: Some(FAKE.into()), glider: PathBuf::from(r"C:\Glider\glider.exe"), home: self.0.clone() };
        agents::open_in(&settings, asker, place).unwrap()
    }

    /// How many agents are running.
    fn running(&self) -> usize {
        self.count("alive")
    }

    /// How many programs of this sort are running. Each keeps a file open that can't be
    /// deleted.
    fn count(&self, sort: &str) -> usize {
        let signs = fs::read_dir(&self.0).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with(sort));
        signs.filter(|f| fs::remove_file(f.path()).is_err()).count()
    }

    async fn all_gone(&self) {
        self.until("alive", 0).await;
    }

    /// Waits until an agent has started, found that it can't work, and ended.
    async fn come_and_gone(&self) {
        let came = || fs::read_dir(&self.0).unwrap().flatten().any(|f| f.file_name().to_string_lossy().starts_with("alive"));
        let began = Instant::now();
        while !came() {
            assert!(began.elapsed() < Duration::from_secs(20), "no agent was started");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        self.all_gone().await;
        // Glider hears of it a moment later.
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    async fn until(&self, sort: &str, count: usize) {
        let began = Instant::now();
        while self.count(sort) != count {
            assert!(began.elapsed() < Duration::from_secs(20), "{} of {sort} instead of {count}", self.count(sort));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Drop for Home {
    /// The agents were told to end a moment ago. Until they have, their folder can't go.
    fn drop(&mut self) {
        for _ in 0..200 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// A user who answers what the test wants, or never.
#[derive(Default)]
struct User {
    answer: Option<Decision>,
    asked: Mutex<Vec<String>>,
    /// Questions that disappeared from the screen without an answer.
    vanished: AtomicU32,
}

struct OnScreen<'a>(&'a AtomicU32);

impl Drop for OnScreen<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl Asker for User {
    async fn allow(&self, what: Approval) -> Decision {
        self.asked.lock().unwrap().push(format!("{} {}", what.title, what.detail));
        match self.answer {
            Some(decision) => decision,
            None => {
                let _question = OnScreen(&self.vanished);
                pending().await
            }
        }
    }
    async fn ask(&self, _: Question) -> Option<String> {
        None
    }
}

fn nobody() -> Arc<dyn Asker> {
    Arc::new(User { answer: Some(Decision::No), ..User::default() })
}

/// Asks, and gives the answer together with everything that was said on the way.
async fn ask(opened: &mut Opened, words: &str) -> (Result<String, ChatError>, String) {
    let mut said = String::new();
    let mut news = |n| {
        if let AgentNews::Text(piece) = n {
            said.push_str(&piece);
        }
    };
    let never = Stop::new();
    let asking = opened.agent.ask(words.into(), None, &mut news, &never);
    let answer = tokio::time::timeout(Duration::from_secs(60), asking).await.expect("it hangs");
    (answer, said)
}

/// Asks, and presses stop as soon as the first word appears. Gives the time from there.
async fn stop_at_first_word(opened: &mut Opened, words: &str) -> Duration {
    let stop = Stop::new();
    let mut pressed = None;
    let mut news = |n| {
        if matches!(n, AgentNews::Text(_)) && pressed.is_none() {
            pressed = Some(Instant::now());
            stop.cancel();
        }
    };
    let answer = opened.agent.ask(words.into(), None, &mut news, &stop).await;
    assert_eq!(answer, Err(ChatError::Stopped));
    pressed.expect("it said nothing").elapsed()
}

#[tokio::test]
async fn one_program_answers_one_request_after_the_other() {
    for engine in kinds() {
        let home = Home::new("talk");
        let mut opened = home.open(&engine, nobody());
        let (answer, said) = ask(&mut opened, "hello").await;
        assert_eq!(answer, Ok("Hello! (1)".into()), "{engine:?}");
        assert!(said.starts_with("Hello!"), "{engine:?}: {said}");
        assert_eq!(ask(&mut opened, "hello").await.0, Ok("Hello! (2)".into()), "{engine:?}");
        assert_eq!(home.running(), 1);
        drop(opened);
        home.all_gone().await;
    }
}

#[tokio::test]
async fn pictures_arrive_whole() {
    let bytes: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    for engine in kinds() {
        let home = Home::new("picture");
        let mut opened = home.open(&engine, nobody());
        let picture = Picture { w: 1176, h: 784, covers: Area::default(), bytes: bytes.clone().into(), mime: "image/png", print: 0 };
        let answer = opened.agent.ask("picture".into(), Some(picture), &mut |_| {}, &Stop::new()).await;
        // Three bytes become four letters.
        assert_eq!(answer, Ok("image/png 400000".into()), "{engine:?}");
    }
}

#[tokio::test]
async fn claude_code_gets_its_hands_and_its_instructions() {
    let home = Home::new("setup");
    let settings = Settings { engine: Engine::ClaudeCode, instructions: "Always say \"please\".\nBe kind.".into(), ..Settings::default() };
    let mut opened = home.open_with(settings, nobody());
    let setup: Value = serde_json::from_str(&ask(&mut opened, "setup").await.0.unwrap()).unwrap();
    let args: Vec<&str> = setup["args"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let after = |word: &str| args[args.iter().position(|a| *a == word).unwrap_or_else(|| panic!("no {word} in {args:?}")) + 1];
    assert_eq!((after("--permission-prompt-tool"), after("--allowedTools"), after("--permission-mode")), ("stdio", "mcp__glider", "default"));
    assert_eq!(after("--model"), Settings::default().model);
    let hands: Value = serde_json::from_str(&fs::read_to_string(after("--mcp-config")).unwrap()).unwrap();
    assert_eq!(hands["mcpServers"]["glider"]["command"], r"C:\Glider\glider.exe");
    assert_eq!(hands["mcpServers"]["glider"]["args"][0], "--mcp");
    let prompt = fs::read_to_string(after("--append-system-prompt-file")).unwrap();
    assert!(prompt.starts_with("You are the mind of Glider") && prompt.ends_with("Always say \"please\".\nBe kind."));
    // It works in an empty folder of Glider's own, and does not know if Glider was
    // started from another Claude Code.
    assert_eq!(PathBuf::from(setup["folder"].as_str().unwrap()), home.0.join("work"));
    assert_eq!(setup["nested"], false);
    // A console of its own means that no window can flash up.
    let console = setup["console"].as_array().unwrap();
    assert!(!console.is_empty() && !console.contains(&process::id().into()), "{console:?}");
}

#[tokio::test]
async fn the_user_decides() {
    for engine in kinds() {
        for (answer, words, expected, questions) in [
            (Decision::Yes, "ask", "allowed", 1),
            (Decision::No, "ask", "denied", 1),
            (Decision::Yes, "ask twice", "allowed, allowed", 2),
            // It is a push, so even a yes for the whole task is good for one of them only.
            (Decision::YesForTask, "ask twice", "allowed, allowed", 2),
        ] {
            let home = Home::new("ask");
            let user = Arc::new(User { answer: Some(answer), ..User::default() });
            let mut opened = home.open(&engine, user.clone());
            assert_eq!(ask(&mut opened, words).await.0, Ok(expected.into()), "{engine:?} {answer:?}");
            let asked = user.asked.lock().unwrap().clone();
            assert_eq!(asked.len(), questions, "{asked:?}");
            assert!(asked[0].ends_with("run this command? git push"), "{asked:?}");
        }
    }
}

#[tokio::test]
async fn stopping_is_quick_and_the_next_request_goes_on() {
    for engine in kinds() {
        let home = Home::new("stop");
        let mut opened = home.open(&engine, nobody());
        // The best of a few tries. Other programs can make a single one slow at any time;
        // a mistake of ours makes all of them slow.
        let mut best = Duration::MAX;
        for _ in 0..3 {
            best = best.min(stop_at_first_word(&mut opened, "slow").await);
            assert!(!opened.steer.say("nobody is there"));
        }
        assert!(best < Duration::from_millis(50), "{engine:?} took {best:?}");
        // It is still the same program.
        assert_eq!(ask(&mut opened, "hello").await.0, Ok("Hello! (4)".into()), "{engine:?}");
        assert_eq!(home.running(), 1);
    }
}

#[tokio::test]
async fn a_question_disappears_when_the_user_stops() {
    for engine in kinds() {
        let home = Home::new("vanish");
        let user = Arc::new(User::default());
        let mut opened = home.open(&engine, user.clone());
        let stop = Stop::new();
        let mut ignore = |_| {};
        let (answer, ()) = tokio::join!(opened.agent.ask("ask".into(), None, &mut ignore, &stop), async {
            while user.asked.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            stop.cancel();
        });
        assert_eq!(answer, Err(ChatError::Stopped));
        // The program was told no, so it is ready again.
        assert_eq!(ask(&mut opened, "hello").await.0, Ok("Hello! (2)".into()), "{engine:?}");
        assert_eq!(user.vanished.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn a_program_that_does_not_listen_is_replaced() {
    for engine in kinds() {
        let home = Home::new("deaf");
        let mut opened = home.open(&engine, nobody());
        ask(&mut opened, "hello").await.0.unwrap();
        assert!(stop_at_first_word(&mut opened, "deaf").await < Duration::from_secs(2), "the user had to wait");
        // The new one is told what was said before.
        let answer = ask(&mut opened, "repeat").await.0.unwrap();
        for part in ["User: hello\nYou: Hello! (1)", "User: deaf\nYou: (The user stopped this", "The user now says:]\n\nrepeat"] {
            assert!(answer.contains(part), "{engine:?}: {answer}");
        }
        assert_eq!(home.running(), 1);
    }
}

/// Nothing ends long work. But whoever waits can see that a program has gone silent, and that another one
/// has not, and that a question waits for the user and not for the program.
#[tokio::test]
async fn silence_can_be_seen_from_outside() {
    for engine in kinds() {
        let home = Home::new("silence");
        let user = Arc::new(User::default());
        let mut opened = home.open(&engine, user.clone());
        let pulse = opened.pulse.clone();
        ask(&mut opened, "hello").await.0.unwrap();
        assert_eq!(pulse.silent_for(), None, "{engine:?}: nothing is running");

        let (never, mut ignore) = (Stop::new(), |_| {});
        let (mut talking, mut looks) = (Duration::MAX, 0);
        tokio::select! {
            answer = opened.agent.ask("slow".into(), None, &mut ignore, &never) => panic!("{answer:?}"),
            _ = async { while looks < 100 {
                tokio::time::sleep(Duration::from_millis(10)).await;
                (talking, looks) = (talking.min(pulse.silent_for().unwrap()), looks + 1);
            } } => {}
        }
        // It speaks every 20 ms. The best look counts, because the PC may be busy.
        assert!(talking < Duration::from_millis(500), "{engine:?}: {talking:?}");

        tokio::select! {
            answer = opened.agent.ask("ask".into(), None, &mut ignore, &never) => panic!("{answer:?}"),
            _ = async { while user.asked.lock().unwrap().is_empty() || pulse.silent_for().is_some() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            } } => {}
        }

        tokio::select! {
            answer = opened.agent.ask("deaf".into(), None, &mut ignore, &never) => panic!("{answer:?}"),
            _ = async { while pulse.silent_for().is_none_or(|s| s < Duration::from_secs(1)) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            } } => {}
        }
        assert_eq!(pulse.silent_for(), None, "{engine:?}: nobody waits any more");
    }
}

#[tokio::test]
async fn new_words_change_a_running_request() {
    for engine in kinds() {
        let home = Home::new("steer");
        let mut opened = home.open(&engine, nobody());
        let steer = opened.steer.clone();
        let mut said = false;
        let mut news = |n| {
            if matches!(n, AgentNews::Text(_)) && !std::mem::replace(&mut said, true) {
                assert!(steer.say("hello"));
            }
        };
        let answer = opened.agent.ask("slow".into(), None, &mut news, &Stop::new()).await.unwrap();
        // Codex takes the words into the same turn. The others are interrupted and go on.
        let expected = if engine == Engine::Codex { "Changed to: hello" } else { "Hello! (2)" };
        assert_eq!(answer, expected, "{engine:?}");
        assert!(!opened.steer.say("too late"));
    }
}

#[tokio::test]
async fn rubbish_and_floods_do_no_harm() {
    for engine in kinds() {
        let home = Home::new("noise");
        let mut opened = home.open(&engine, nobody());
        assert_eq!(ask(&mut opened, "noise").await.0, Ok("still fine".into()), "{engine:?}");
        let (answer, said) = ask(&mut opened, "flood").await;
        assert_eq!(answer, Ok("flooded".into()), "{engine:?}");
        assert!(said.starts_with("0 1 2 ") && said.contains(" 19999 "), "{engine:?}");
    }
}

#[tokio::test]
async fn a_crash_is_explained_and_survived() {
    for engine in kinds() {
        let home = Home::new("crash");
        let mut opened = home.open(&engine, nobody());
        ask(&mut opened, "hello").await.0.unwrap();
        let why = ask(&mut opened, "die").await.0.unwrap_err().to_string();
        assert!(why.ends_with("closed by itself. It said: Error: out of memory"), "{engine:?}: {why}");
        assert!(why.contains(agents::CLOSED_BY_ITSELF) && agents::has_closed(&ChatError::Other(why)));
        assert!(!agents::has_closed(&ChatError::Stopped));
        let answer = ask(&mut opened, "repeat").await.0.unwrap();
        assert!(answer.contains("User: die\nYou: (This was not done: "), "{engine:?}: {answer}");

        // One that ends between two requests is not even noticed.
        ask(&mut opened, "leave").await.0.unwrap();
        home.all_gone().await;
        // Windows closes a program's files a moment before the program counts as ended.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(ask(&mut opened, "hello").await.0, Ok("Hello! (1)".into()), "{engine:?}");
    }
}

#[tokio::test]
async fn a_crash_is_noticed_even_if_something_holds_the_line_open() {
    for engine in kinds() {
        let home = Home::new("clinging");
        let mut opened = home.open(&engine, nobody());
        let began = Instant::now();
        let why = ask(&mut opened, "die badly").await.0.unwrap_err().to_string();
        assert!(why.ends_with("closed by itself. It said: Error: out of memory"), "{engine:?}: {why}");
        assert!(began.elapsed() < Duration::from_secs(15), "it waited for the wrong program");
        assert_eq!(ask(&mut opened, "hello").await.0, Ok("Hello! (1)".into()), "{engine:?}");
    }
}

#[tokio::test]
async fn signing_in_is_explained_and_noticed() {
    for (engine, name, command) in kinds().into_iter().zip(["Claude Code", "Codex", "Gemini CLI"]).zip(["claude", "codex", "gemini"]).map(|((e, n), c)| (e, n, c)) {
        let home = Home::new("signed-out");
        fs::write(home.0.join("signed-out"), "").unwrap();
        let mut opened = home.open(&engine, nobody());
        let why = ask(&mut opened, "hello").await.0.unwrap_err();
        let expected = format!("{name} is installed but signed out. Open a terminal, type {command}, press Enter, and sign in. Then ask Glider again.");
        assert_eq!(why, ChatError::Other(expected));
        fs::remove_file(home.0.join("signed-out")).unwrap();
        assert_eq!(ask(&mut opened, "hello").await.0, Ok("Hello! (1)".into()), "{engine:?}");

        drop(opened);
        home.all_gone().await;

        // Opened too early, for example when Windows started. That is forgotten.
        fs::write(home.0.join("signed-out"), "").unwrap();
        let mut opened = home.open(&engine, nobody());
        // Claude Code only says so once it is asked something, and stays until then.
        if engine != Engine::ClaudeCode {
            home.come_and_gone().await;
        }
        fs::remove_file(home.0.join("signed-out")).unwrap();
        assert_eq!(ask(&mut opened, "hello").await.0, Ok("Hello! (1)".into()), "{engine:?}");
    }
}

#[tokio::test]
async fn leaving_in_the_middle_leaves_nothing_behind() {
    for engine in kinds() {
        let home = Home::new("leave");
        let mut opened = home.open(&engine, nobody());
        let (never, mut ignore) = (Stop::new(), |_| {});
        tokio::select! {
            answer = opened.agent.ask("deaf".into(), None, &mut ignore, &never) => panic!("{answer:?}"),
            _ = home.until("hung", 1) => {}
        }
        assert_eq!(home.running(), 1);
        drop(opened);
        home.all_gone().await;
    }
}

#[tokio::test]
async fn apps_the_user_can_see_outlive_the_agent() {
    let home = Home::new("family");
    let mut opened = home.open(&Engine::Codex, nobody());
    ask(&mut opened, "open an app").await.0.unwrap();
    // One helper belongs to the agent, the other one to the app.
    home.until("shown", 1).await;
    home.until("helper", 2).await;
    drop(opened);
    home.all_gone().await;
    home.until("helper", 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((home.count("window"), home.count("helper")), (1, 1));
    fs::write(home.0.join("close"), "").unwrap();
    home.until("window", 0).await;
    home.until("helper", 0).await;
}

#[tokio::test]
async fn no_agent_goes_on_working_after_glider_has_crashed() {
    let home = Home::new("crashed-host");
    let mut host = process::Command::new(FAKE).arg("host").arg(&home.0).spawn().unwrap();
    // Now it hears nothing any more, and could go on for ever.
    home.until("hung", 1).await;
    // Like a crash: nothing of ours gets to run any more.
    host.kill().unwrap();
    host.wait().unwrap();
    home.all_gone().await;
}

#[test]
fn it_can_be_opened_before_anything_else_runs() {
    let home = Home::new("early");
    let mut opened = home.open(&Engine::Codex, nobody());
    let tokio = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    assert_eq!(tokio.block_on(ask(&mut opened, "hello")).0, Ok("Hello! (1)".into()));
    // Outlives its runtime without a panic.
    drop(tokio);
    drop(opened);
}

#[tokio::test]
async fn what_cannot_be_opened_says_why() {
    let engine = |engine: Engine| Settings { engine, ..Settings::default() };
    assert!(agents::open(&engine(Engine::OpenAi)).err().unwrap().to_string().contains("not an agent"));
    assert!(agents::open(&engine(Engine::Agent("  ".into()))).err().unwrap().to_string().contains("No agent is chosen"));

    let home = Home::new("missing");
    let place = Place { program: None, glider: "x".into(), home: home.0.clone() };
    let missing = Engine::Agent("glider-no-such-agent --acp".into());
    let mut opened = agents::open_in(&engine(missing), nobody(), place).unwrap();
    let why = ask(&mut opened, "hello").await.0.unwrap_err();
    assert_eq!(why.to_string(), "“glider-no-such-agent” was not found on this PC. Is it installed?");
}
