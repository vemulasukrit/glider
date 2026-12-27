//! The whole brain works through a list of steps in a real browser that nobody can see, the way it does for the user:
//! find, press, look whether it had the effect. Each step's time and result goes into the timeline, as on the user's PC.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use glider_brain::mind::{Lane, NoMind};
use glider_brain::{Body, Brain, Doors, OpenChat};
use glider_core::{Act, Chat, ChatError, Command, Effort, Hands, Input, Kind, News, Read, Reply, Settings, Silent, Stop, Target, Usage, trail};

use crate::browser::Browser;
use crate::game::{NoFace, WindowEyes};
use crate::kit::*;

const TITLE: &str = "Glider test page";
const ROUNDS: usize = 4;

/// Says what stands in the script, one round for each answer.
struct Script(Arc<Mutex<VecDeque<String>>>);

#[async_trait::async_trait]
impl Chat for Script {
    async fn turn(&mut self, _: Vec<Input>, news: &mut (dyn FnMut(News) + Send), _: &Stop) -> Result<Reply, ChatError> {
        news(News::Text(self.0.lock().expect("one at a time").pop_front().unwrap_or_else(|| "done \"ok\"".into()) + "\n"));
        Ok(Reply::default())
    }
    fn spent(&self) -> Usage {
        Usage::default()
    }
}

pub fn page_steps_are_quick_and_certain() {
    let home = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("steps-home");
    std::fs::create_dir_all(&home).expect("a folder");
    // SAFETY: nothing else of this program reads the environment yet.
    unsafe { std::env::set_var("GLIDER_HOME", &home) };
    trail::begin(Instant::now());
    let browser = Browser::open("page.html", "?steps");
    assert!(browser.is_some(), "Edge is not installed");
    let hands = Arc::new(start_hands(&[]));
    let look = || hands.read(&Read { window: Some(TITLE.into()), ..Read::default() }).ok();
    let began = Instant::now();
    let scene = loop {
        if let Some(scene) = look().filter(|s| s.items.iter().any(|i| i.name == "Save")) {
            break scene;
        }
        assert!(began.elapsed() < Duration::from_secs(40), "the page never showed");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(hands.act(&Act::press(Target::Id(find(&scene, Kind::Button, "Save").id)), &Stop::new()).ok);
    let window = scene.window.clone().expect("a window");
    let mut rounds = VecDeque::new();
    for n in 1..=ROUNDS {
        // One that does something, then the next. "Print this page" has no effect at all, and that has to be noticed.
        rounds.push_back(format!(
            "press \"Save\"\ntoggle \"Send me news\" {}\nset \"Email\" \"maya{n}@example.com\"\nchoose \"Country\" \"{}\"\npress \"Div button\"\nset \"Count\" \"{}\"\npress \"Print this page\"\nset \"Comments\" \"Round {n}\"\npress \"Small\"\npress \"Large\"\npress \"Settings\"\nscroll down {}\nlook",
            if n % 2 == 0 { "off" } else { "on" },
            ["India", "Japan"][n % 2],
            n + 10,
            if n % 2 == 0 { -5 } else { 5 }
        ));
    }
    let script = Arc::new(Mutex::new(rounds));
    let chat: OpenChat = Arc::new(move |_| Ok(Box::new(Script(script.clone()))));
    let lane = |model: &str| Lane { model: model.into(), effort: Effort::Low, fast: false };
    let clock = Instant::now();
    let doors = Doors {
        library: None,
        imagine: None,
        free: Default::default(),
        chat,
        agent: Arc::new(|_| Err(ChatError::Other("none here".into()))),
        mind: Arc::new(NoMind { quick: lane("claude-sonnet-5-6"), strong: lane("claude-opus-5-6") }),
        clock: Arc::new(move || clock.elapsed().as_secs_f64()),
    };
    let body = Body { eyes: Arc::new(WindowEyes(window.hwnd, window.area)), hands: hands.clone(), face: Arc::new(NoFace), talk: Arc::new(Silent) };
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let took = || {
        let text = std::fs::read_to_string(home.join("last-talk.txt")).unwrap_or_default();
        text.lines().filter_map(|l| l.split_once("took ")).map(|(_, rest)| rest.to_owned()).collect::<Vec<_>>()
    };
    let all = ROUNDS * 12;
    runtime.block_on(async {
        let brain = Brain::start(body, Settings::default(), Vec::new(), doors);
        brain.send(Command::Say("fill in the form in this page and try out all of its buttons".into()));
        let until = Instant::now() + Duration::from_secs(45);
        while took().len() < all && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    let steps = took();
    let count = |word: &str| steps.iter().filter(|s| s.contains(word)).count();
    let mut ms: Vec<u32> = steps.iter().filter_map(|s| s.split(' ').next()?.parse().ok()).collect();
    ms.sort_unstable();
    println!(
        "  {} steps, middle {} ms, slowest tenth {} ms, confirmed {}, second tries {}, failed {}",
        steps.len(),
        ms[ms.len() / 2],
        ms[ms.len() * 9 / 10],
        count("Confirmed"),
        count("second try"),
        count("Failed")
    );
    let scene = look().expect("the page can be read");
    let value = |kind, name| find(&scene, kind, name).value.unwrap_or_default();
    let is = [value(Kind::Edit, "Email"), value(Kind::Edit, "Comments"), value(Kind::Combo, "Country")];
    assert_eq!(is, [format!("maya{ROUNDS}@example.com"), format!("Round {ROUNDS}"), "India".to_owned()], "{steps:#?}");
    assert_eq!((steps.len(), count("Failed"), count("Refused")), (all, 0, 0), "{steps:#?}");
}
