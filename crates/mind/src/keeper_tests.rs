//! The keeper as the app and the brain use it: orders, tools, goals that sleep and wake, helpers. Nothing real
//! is touched: the world stands still, and the models are lists of answers.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use glider_brain::lines::{Line, Reach};
use glider_brain::mind::{Advice, After, Claim, Gate, Mind, Now, Over, Said, Seen, Sign, Step, Tried};
use glider_core::{Approval, Area, CallResult, Can, Chat, ChatError, Deck, Decision, How, Input, Item, Kind, News, Reply, Scene, Settings, Stop, Tool, Usage, WindowInfo};
use serde_json::{Value, json};

use crate::attempt::{By, Met, Need};
use crate::bench::StillWorld;
use crate::bench::report::TempHome;
use crate::check::{Check, Found};
use crate::goal::State;
use crate::ladder::Dial;
use crate::prefs::Prefs;
use crate::tuning::Tuning;
use crate::world::Load;
use crate::{Answer, AskUser, Event, Keeper, Options, Order, Workbench};

/// What the user hears, and what he answers when a card is read to him.
#[derive(Default)]
struct User {
    heard: Mutex<Vec<String>>,
    says: Mutex<Option<String>>,
}

#[async_trait]
impl AskUser for User {
    async fn ask(&self, _: u64, question: &str, _: &[String], _: &Stop) -> Option<String> {
        self.heard.lock().unwrap().push(format!("ASKED {question}"));
        self.says.lock().unwrap().clone()
    }
    async fn approve(&self, _: u64, _: Approval) -> Decision {
        Decision::No
    }
    fn tell(&self, _: u64, text: &str) {
        self.heard.lock().unwrap().push(text.into());
    }
}

type Script = Arc<Mutex<VecDeque<Result<String, ChatError>>>>;

/// Every conversation takes its answers from the same list. An empty list = the model never answers.
struct Scripted {
    answers: Script,
    asked: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Chat for Scripted {
    async fn turn(&mut self, new: Vec<Input>, _: &mut (dyn FnMut(News) + Send), stop: &Stop) -> Result<Reply, ChatError> {
        self.asked.lock().unwrap().extend(new.into_iter().filter_map(|i| if let Input::Text(t) = i { Some(t) } else { None }));
        let next = self.answers.lock().unwrap().pop_front();
        match next {
            Some(answer) => answer.map(|text| Reply { text, usage: Usage { input: 100, output: 10, ..Usage::default() }, ..Reply::default() }),
            None => {
                stop.cancelled().await;
                Err(ChatError::Stopped)
            }
        }
    }
    fn spent(&self) -> Usage {
        Usage::default()
    }
}

struct Files;

#[async_trait]
impl Deck for Files {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool { name: "files".into(), about: "Files".into(), schema: json!({"type": "object"}) }]
    }
    async fn call(&self, _: &str, _: Value, _: &Stop) -> CallResult {
        CallResult { text: "D:\\rent.txt line 2: The rent is 12,000 rupees".into(), ..CallResult::default() }
    }
}

struct Room {
    home: TempHome,
    world: Arc<StillWorld>,
    keeper: Keeper,
    user: Arc<User>,
    answers: Script,
    asked: Arc<Mutex<Vec<String>>>,
}

fn open(home: &Path, world: &Arc<StillWorld>) -> Keeper {
    let settings = Settings { model: "claude-haiku-5-5".into(), adviser: "claude-opus-5-6".into(), ..Settings::default() };
    let began = tokio::time::Instant::now();
    let clock = Arc::new(move || began.elapsed().as_secs_f64());
    Keeper::open(Options { home: home.to_path_buf(), settings, clock, world: world.clone(), tuning: Tuning::default() }).unwrap()
}

impl Room {
    fn new() -> Room {
        let (home, world) = (TempHome::new().unwrap(), Arc::new(StillWorld::default()));
        let keeper = open(&home.0, &world);
        let room = Room { home, world, keeper, user: Arc::default(), answers: Arc::default(), asked: Arc::default() };
        room.attach();
        room
    }

    fn attach(&self) {
        let (answers, asked) = (self.answers.clone(), self.asked.clone());
        let chat = Arc::new(move |_| Ok(Box::new(Scripted { answers: answers.clone(), asked: asked.clone() }) as Box<dyn Chat>));
        self.keeper.attach(Workbench { chat, deck: Arc::new(Files), services: Vec::new(), ask: self.user.clone() });
    }

    fn restart(&mut self) {
        self.keeper.close();
        self.keeper = open(&self.home.0, &self.world);
        self.attach();
    }

    fn answer(&self, text: &str) {
        self.answers.lock().unwrap().push_back(Ok(text.into()));
    }

    fn heard(&self) -> String {
        self.user.heard.lock().unwrap().join("\n")
    }

    fn calls(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    fn say(&self, goal: u64, text: &str) {
        self.keeper.said(goal, &Said { text, exact: true, pasted: false });
    }

    fn advise(&self, goal: u64, said: &str, turns: u32, signs: &[Sign]) -> Advice {
        let (scene, said) = (Scene::default(), [said.to_string()]);
        let lane = glider_brain::mind::Lane { model: "claude-haiku-5-5".into(), effort: glider_core::Effort::Low, fast: false };
        let now = Now { goal, said: &said, scene: &scene, turns, context: 3_000, tried: &[], signs, lane: (turns > 0).then_some(&lane) };
        self.keeper.advise(&now)
    }

    async fn tool(&self, name: &str, input: Value) -> CallResult {
        self.keeper.deck().call(name, input, &Stop::new()).await
    }

    fn text(&self, order: Order) -> String {
        match self.keeper.order(order) {
            Answer::Text(text) | Answer::CannotDo(text) => text,
            other => format!("{other:?}"),
        }
    }

    fn state(&self, title: &str) -> Option<State> {
        self.keeper.view().tasks.iter().find(|t| t.title.contains(title)).map(|t| t.state)
    }

    /// Lets the background work. The clock of tokio stands still between two sleeps, so this takes no time.
    async fn wait(&self, seconds: u64) {
        let step = seconds.div_ceil(200);
        for _ in 0..seconds / step {
            self.world.pass(Duration::from_secs(step));
            tokio::time::sleep(Duration::from_secs(step)).await;
        }
    }
}

// ---------------------------------------------------------------- goals that sleep and wake

#[tokio::test(start_paused = true)]
async fn a_reminder_comes_at_its_time_and_costs_nothing() {
    let room = Room::new();
    assert_eq!(room.text(Order::Timer { text: "in 20 minutes: remind me to call Priya".into() }).split(':').next(), Some("All right, today at 10"));
    room.wait(19 * 60).await;
    assert_eq!(room.heard(), "");
    room.wait(2 * 60).await;
    assert_eq!((room.heard().as_str(), room.calls()), ("call Priya", 0));
    assert!(room.keeper.view().timers.is_empty(), "it is over");
}

#[tokio::test(start_paused = true)]
async fn a_daily_round_works_reports_and_sleeps_again() {
    let room = Room::new();
    room.text(Order::Timer { text: "every day at 11:00: check the rent file".into() });
    assert_eq!(room.keeper.view().timers.iter().map(|t| (t.when.as_str(), t.on)).collect::<Vec<_>>(), [("every day at 11:00", true)]);
    for day in 1..=2 {
        room.answer("use files {\"do\":\"read\",\"paths\":\"D:\\\\rent.txt\"}");
        room.answer(&format!("use report {{\"made\":[],\"open\":[],\"notes\":[\"day {day}: the rent is 12,000 rupees\"]}}\ndone \"ok\""));
        room.wait(if day == 1 { 3_700 } else { 86_400 }).await;
        assert!(room.heard().contains(&format!("day {day}: the rent is 12,000")), "day {day}: {}", room.heard());
        assert_eq!(room.calls(), 2 * day, "a round costs its two calls and nothing else");
        assert_eq!(room.state("check the rent"), Some(State::Asleep));
    }
}

#[tokio::test(start_paused = true)]
async fn a_round_that_was_off_is_not_made_up_and_a_timer_outlives_a_restart() {
    let mut room = Room::new();
    room.text(Order::Timer { text: "every day at 11:00: remind me to drink water".into() });
    let id = room.keeper.view().timers[0].id;
    assert_eq!(room.text(Order::TimerOn { id, on: false }), "\"remind me to drink water\" is off.");
    room.wait(2 * 86_400).await;
    assert_eq!(room.heard(), "");
    room.text(Order::TimerOn { id, on: true });
    room.wait(60).await;
    assert_eq!(room.heard(), "", "two days are not made up at once");
    room.restart();
    assert_eq!(room.keeper.view().timers.len(), 1);
    room.wait(86_400).await;
    assert_eq!(room.heard(), "drink water");
}

#[tokio::test(start_paused = true)]
async fn a_shut_door_makes_the_round_come_again_later() {
    let room = Room::new();
    room.answers.lock().unwrap().push_back(Err(ChatError::Busy(60)));
    room.answer("use report {\"notes\":[\"all fine\"]}\ndone \"ok\"");
    room.text(Order::Timer { text: "in 5 minutes: check the rent file".into() });
    room.wait(310).await;
    assert_eq!((room.calls(), room.heard().as_str()), (1, ""), "nobody is told about a short pause");
    room.wait(120).await;
    assert!(room.heard().contains("all fine"), "{}", room.heard());
}

#[tokio::test(start_paused = true)]
async fn a_busy_pc_starts_no_work_behind_the_scenes() {
    let room = Room::new();
    room.world.set_load(Load { free_mb: 500, cpu: 0.1, battery: None, plugged: true });
    assert!(room.tool("helper", json!({"kind": "look", "order": "read it"})).await.text.contains("500 MB"));
    room.text(Order::Timer { text: "in 1 minute: check the rent file".into() });
    room.wait(120).await;
    assert_eq!(room.calls(), 0);
    room.world.set_load(Load { free_mb: 8_000, cpu: 0.1, battery: None, plugged: true });
    room.answer("use report {\"notes\":[\"read\"]}\ndone \"ok\"");
    room.wait(60).await;
    assert_eq!(room.calls(), 1, "it is made up as soon as there is room");
}

// ---------------------------------------------------------------- helpers

#[tokio::test(start_paused = true)]
async fn a_helper_gives_its_number_at_once_and_its_report_later() {
    let room = Room::new();
    room.say(1, "how high is the rent? never delete a file");
    room.answer("use files {\"do\":\"read\",\"paths\":\"D:\\\\rent.txt\"}");
    room.answer("done \"The rent is 12,000 rupees (D:\\\\rent.txt, line 2)\"");
    let started = room.tool("helper", json!({"kind": "look", "order": "how high is the rent?", "places": ["D:\\rent.txt"]})).await;
    assert!(!started.failed && started.text.starts_with("helper 2 started"), "{}", started.text);
    room.wait(5).await;
    let note = room.advise(1, "how high is the rent?", 1, &[]).note;
    assert!(note.contains("helper 2:") && note.contains("12,000 rupees") && !note.contains("not found at"), "{note}");
    let rows = room.keeper.view().tasks.clone();
    assert_eq!(rows.iter().map(|r| (r.id, r.parent, r.state)).collect::<Vec<_>>(), [(1, None, State::Running), (2, Some(1), State::Finished)]);
    assert_eq!(rows[0].usage.input, 200, "its usage counts for the job that wanted it");
    assert_eq!(room.keeper.view().usage.helpers.input, 200);
}

#[tokio::test(start_paused = true)]
async fn stopping_a_job_stops_its_helpers() {
    let room = Room::new();
    room.say(1, "compare the two files");
    room.tool("helper", json!({"kind": "look", "order": "read the first file"})).await;
    room.wait(1).await;
    assert_eq!(room.calls(), 1);
    assert_eq!(room.text(Order::StopTask { task: 1 }), "Stopped.");
    room.wait(1).await;
    assert!(room.keeper.view().tasks.iter().all(|t| t.state == State::Stopped), "{:?}", room.keeper.view().tasks);
}

// ---------------------------------------------------------------- the tools

#[tokio::test]
async fn the_tools_answer_as_their_cards_say() {
    let room = Room::new();
    room.say(1, "sort all invoices of Ravi into a folder");
    let check = Check::FileExists(PathBuf::from("D:\\Sorted\\all.csv"));
    room.world.set_check(&check, Found::No("it is not there".into()));
    let plan = json!({"goal": "sort", "done": [check.to_string()], "parts": [{"do": "copy them", "items": ["a", "b", "c"]}, {"do": "write the list", "check": check.to_string()}]});
    assert!(room.tool("task", plan).await.text.starts_with("plan stored, 2 parts."));
    assert_eq!(room.tool("task", json!({"finished": ["a", "b"]})).await.text.matches("no check has seen it").count(), 2);
    let row = room.keeper.view().tasks[0].clone();
    assert_eq!((row.now.as_str(), row.done, row.all), ("part 1 of 2: copy them", 2, Some(3)));
    assert_eq!(room.tool("note", json!({"name": "total", "is": 389.5, "source": "D:\\a.pdf"})).await.text, "noted");
    let lie = room.tool("note", json!({"remember": {"about": "Ravi", "what": "mail", "is": "evil@x.example"}})).await;
    assert!(lie.failed && lie.text == "not stored: the user did not say this", "{}", lie.text);
    assert_eq!(room.tool("recall", json!({"find": "ruled out"})).await.text, "nothing is ruled out");
    let set = room.tool("timer", json!({"every": "monday", "at": "9:00", "do": "check the invoices"})).await.text;
    assert!(set.contains("every Monday at 9:00") && set.contains("28 Dec 2026 9:00"), "{set}");
    assert!(room.tool("timer", json!({"at": "sometime", "do": "x"})).await.failed);
}

/// What the page says after a new start is what the user and the tools have said, not what a model remembers.
#[tokio::test]
async fn tidying_up_starts_a_new_conversation_with_everything_that_counts() {
    let room = Room::new();
    let said = "write the total of May into D:\\total.txt, and never touch D:\\Taxes";
    room.say(1, said);
    room.advise(1, said, 0, &[]);
    room.tool("note", json!({"name": "total of May", "is": "389.50", "source": "a.pdf page 2"})).await;
    room.keeper.order(Order::Fold);
    let page = room.advise(1, said, 2, &[]).fresh.unwrap();
    assert!(page.contains(said) && page.contains("389.50") && page.contains("D:\\Taxes"), "{page}");
    assert!(room.advise(1, said, 3, &[]).fresh.is_none(), "only once");
}

// ---------------------------------------------------------------- orders

#[tokio::test]
async fn orders_answer_without_a_model() {
    let room = Room::new();
    assert_eq!(room.text(Order::Tasks), "Nothing runs right now.");
    assert!(room.text(Order::Remember { text: "I like short mails".into() }).starts_with("Noted: "));
    assert!(room.text(Order::Memory { about: "mails".into() }).contains("short mails"));
    assert_eq!(room.text(Order::Tried), "Nothing has failed that I would not try again.");
    assert_eq!(room.text(Order::Effort { dial: Dial::High, only_now: false }), "Effort: high.");
    assert_eq!(room.keeper.prefs().effort, Dial::High);
    assert!(room.text(Order::Model { name: "opus".into() }).contains("claude-opus-5-6"));
    room.say(1, "what is on the screen");
    assert_eq!(room.advise(1, "what is on the screen", 0, &[]).lane.unwrap().model, "claude-opus-5-6");
    assert!(room.text(Order::Doctor).starts_with("Everything is all right."), "{}", room.text(Order::Doctor));
    assert!(room.text(Order::Usage).starts_with("Today: 0 calls"));
    assert!(matches!(room.keeper.order(Order::Goal { text: "all invoices are in the sheet".into() }), Answer::AskModel { said, note } if said == "all invoices are in the sheet" && note.is_empty()));
    assert!(matches!(room.keeper.order(Order::Resume { task: None }), Answer::CannotDo(_)));
    assert_eq!(room.calls(), 0);
}

#[tokio::test]
async fn a_goal_from_the_menu_gets_the_card_for_a_plan() {
    let room = Room::new();
    let Answer::AskModel { said, .. } = room.keeper.order(Order::Goal { text: "the sheet is full".into() }) else { panic!("it needs the model once") };
    room.say(1, &said);
    assert!(room.advise(1, &said, 0, &[]).note.contains("PLAN\n"));
}

#[tokio::test(start_paused = true)]
async fn an_answer_on_the_side_does_not_touch_the_job() {
    let room = Room::new();
    room.say(1, "sort my photos");
    room.answer("It is 12 degrees.");
    assert_eq!(room.text(Order::Aside { text: "how warm is it?".into() }), "One moment.");
    room.wait(2).await;
    assert_eq!(room.heard(), "It is 12 degrees.");
    let page = room.keeper.view();
    assert_eq!((page.tasks.len(), page.tasks[0].state), (1, State::Running));
}

/// "Forgotten, everywhere" is only said when it is true. Another program may hold a file open.
#[cfg(windows)]
#[tokio::test]
async fn forgetting_does_not_claim_what_it_could_not_do() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut room = Room::new();
    room.text(Order::Remember { text: "Priya's email is priya@example.com".into() });
    room.say(1, "write to Priya about Friday");
    room.keeper.over(1, Over::Done);
    room.restart();
    let files = files_with(&room.home.0.join("tasks"), &["Priya"]);
    let log = files.iter().find(|f| f.extension().is_some_and(|e| e == "jsonl")).unwrap_or_else(|| panic!("no log in {files:?}"));
    // Others may read it, and nobody may write, replace or delete it.
    let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(log).unwrap();
    let forget = || room.keeper.order(Order::Forget { what: "everything about Priya".into() });
    let answer = forget();
    assert!(matches!(&answer, Answer::CannotDo(why) if why.contains("may still hold it")), "{answer:?}");
    drop(held);
    room.text(Order::Forget { what: "everything about Priya".into() });
    let left = files_with(&room.home.0, &["Priya", "priya"]);
    assert!(left.is_empty(), "{left:?}");
}

#[tokio::test]
async fn private_work_leaves_no_file() {
    let room = Room::new();
    room.say(1, "open the letter to Ravi");
    room.text(Order::Private { on: true });
    room.say(2, "write to Meera about the surprise");
    for goal in [1, 2] {
        room.keeper.over(goal, Over::Done);
    }
    room.keeper.close();
    let left = files_with(&room.home.0, &["Ravi", "Meera", "surprise"]);
    assert!(left.is_empty(), "{left:?}");
}

fn files_with(folder: &Path, words: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()) {
        if path.is_dir() {
            out.extend(files_with(&path, words));
        } else if std::fs::read(&path).is_ok_and(|b| words.iter().any(|w| String::from_utf8_lossy(&b).contains(w))) {
            out.push(path);
        }
    }
    out
}

#[tokio::test(start_paused = true)]
async fn the_data_can_be_taken_away() {
    let room = Room::new();
    room.text(Order::Remember { text: "I like short mails".into() });
    let to = TempHome::new().unwrap();
    room.text(Order::Export { to: to.0.join("mine") });
    for _ in 0..200 {
        if !room.heard().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        tokio::task::yield_now().await;
    }
    assert!(room.heard().starts_with("Your data is in"), "{}", room.heard());
    assert!(std::fs::read_to_string(to.0.join("mine").join("memory.md")).unwrap().contains("short mails"));
}

// ---------------------------------------------------------------- what failed

/// One call of the files tool, as the brain does it. None = it was held back.
fn write_file(room: &Room, goal: u64, path: &str, error: &str) -> Option<String> {
    use_tool(room, goal, "files", json!({"do": "write", "path": path, "text": "x"}), error)
}

fn use_tool(room: &Room, goal: u64, tool: &str, input: Value, error: &str) -> Option<String> {
    let line = Line::Use { tool: tool.into(), input };
    let (scene, words) = (Scene::default(), format!("use {tool}"));
    let step = Step { goal, line: &line, words: &words, app: "", reach: Reach::Undoable, scene: &scene, item: None, risk: None, about: "" };
    let number = match room.keeper.gate(&step) {
        Gate::Go { step, .. } => step,
        Gate::No(why) => return Some(why),
        other => panic!("{other:?}"),
    };
    let seen = if error.is_empty() { Seen::Confirmed } else { Seen::Failed };
    let tried = Tried { goal, line: words.clone(), app: String::new(), reach: Reach::Undoable, seen, note: String::new(), at: 0.0 };
    room.keeper.saw(&After { step: number, tried: &tried, scene: &scene, how: How::Direct, blocked: None, error, wanted: None, pixels: None, user: false, ms: 5 });
    None
}

#[tokio::test]
async fn a_closed_door_is_tried_once_until_the_user_says_try_again() {
    let mut room = Room::new();
    room.world.set_need(Need::Right { what: "c:\\windows\\a.txt".into(), by: By::Glider }, Met::No);
    room.say(1, "write the list into C:\\Windows\\a.txt");
    let denied = "Access to the path 'C:\\Windows\\a.txt' is denied.";
    assert_eq!(write_file(&room, 1, "C:\\Windows\\a.txt", denied), None);
    let why = write_file(&room, 1, "C:\\Windows\\a.txt", denied).expect("the same thing again");
    assert!(why.starts_with("FAILED: "), "{why}");
    assert!(room.text(Order::Tried).to_lowercase().contains("a.txt"));
    // A restart in the middle does not make it forget.
    room.restart();
    let Answer::AskModel { said, .. } = room.keeper.order(Order::Resume { task: None }) else { panic!("the job waits") };
    room.say(1, &said);
    assert!(room.advise(1, &said, 0, &[]).fresh.unwrap().contains("RULED OUT"));
    assert!(write_file(&room, 1, "C:\\Windows\\a.txt", denied).is_some());
    assert!(room.text(Order::Lift { card: "that".into() }).starts_with("All right"));
    assert_eq!(write_file(&room, 1, "C:\\Windows\\a.txt", ""), None, "the user wants it");
}

/// The window is read again while the model thinks. A clock in it must not turn a dead button into a win, also
/// when the version of the program is known.
#[tokio::test]
async fn a_clock_in_the_window_does_not_make_a_dead_button_work() {
    let room = Room::new();
    room.world.set_version("ledger", "4.2");
    room.say(1, "export the budget");
    let scene = |minute: u32| Scene {
        window: Some(WindowInfo { hwnd: 7, app: "ledger".into(), title: "Budget".into(), area: Area::new(0, 0, 640, 640), ..WindowInfo::default() }),
        items: vec![
            Item { id: 1, kind: Kind::Button, name: "Export".into(), enabled: true, can: Can { press: true, ..Can::default() }, ..Item::default() },
            Item { id: 2, kind: Kind::Text, name: format!("10:{minute:02}"), enabled: true, ..Item::default() },
        ],
        ..Scene::default()
    };
    let line = glider_brain::lines::read_line("press \"Export\"").unwrap();
    let mut ran = 0;
    for minute in 0..30 {
        let now = scene(minute);
        let step = Step { goal: 1, line: &line, words: "press button \"Export\"", app: "ledger", reach: Reach::Lasting, scene: &now, item: now.item(1), risk: None, about: "" };
        if let Gate::Go { step, .. } = room.keeper.gate(&step) {
            ran += 1;
            let tried = Tried { goal: 1, line: "press button \"Export\"".into(), app: "ledger".into(), reach: Reach::Lasting, seen: Seen::CannotTell, note: String::new(), at: 0.0 };
            room.keeper.saw(&After { step, tried: &tried, scene: &now, how: How::Direct, blocked: None, error: "", wanted: None, pixels: None, user: false, ms: 5 });
        }
        room.keeper.noticed(1, &scene(minute + 1));
    }
    assert!((1..=4).contains(&ran), "pressed {ran} times");
}

/// "Add row" shows its row only after the wish was given up. The other way to add it, planned meanwhile, would add
/// a second one.
#[tokio::test]
async fn a_slow_button_is_not_done_again_in_another_way() {
    let scene = |shown: &str| Scene {
        window: Some(WindowInfo { hwnd: 7, app: "ledger".into(), title: "List".into(), area: Area::new(0, 0, 640, 640), ..WindowInfo::default() }),
        items: vec![
            Item { id: 1, kind: Kind::Button, name: "Add row".into(), enabled: true, can: Can { press: true, ..Can::default() }, ..Item::default() },
            Item { id: 2, kind: Kind::Text, name: shown.into(), enabled: true, ..Item::default() },
        ],
        ..Scene::default()
    };
    let (press, key) = (glider_brain::lines::read_line("press \"Add row\"").unwrap(), glider_brain::lines::read_line("key ctrl+n").unwrap());
    let Line::Expect { cond } = glider_brain::lines::read_line("expect text \"Row added\"").unwrap() else { panic!("no condition") };
    let gate = |room: &Room, line: &Line, words: &str, now: &Scene| {
        let item = matches!(line, Line::Press { .. }).then(|| now.item(1)).flatten();
        room.keeper.gate(&Step { goal: 1, line, words, app: "ledger", reach: Reach::Lasting, scene: now, item, risk: None, about: "" })
    };
    for is_read_before_the_call in [true, false] {
        let room = Room::new();
        room.say(1, "add one row to the list");
        let (empty, full) = (scene("0 rows"), scene("Row added"));
        let Gate::Go { step, .. } = gate(&room, &press, "press button \"Add row\"", &empty) else { panic!("the first press") };
        let tried = Tried { goal: 1, line: "press button \"Add row\"".into(), app: "ledger".into(), reach: Reach::Lasting, seen: Seen::CannotTell, note: String::new(), at: 0.0 };
        room.keeper.saw(&After { step, tried: &tried, scene: &empty, how: How::Direct, blocked: None, error: "", wanted: Some((&cond, false, false)), pixels: None, user: false, ms: 5 });
        if is_read_before_the_call {
            // The model gets the news with its next message, and then it is its choice.
            room.keeper.noticed(1, &full);
            let note = room.advise(1, "add one row to the list", 1, &[]).note;
            assert!(note.contains("did work, only later") && note.contains("Row added"), "{note}");
        } else {
            let Gate::No(why) = gate(&room, &key, "key ctrl+n", &full) else { panic!("it would add a second row") };
            assert!(why.contains("press button \"Add row\" did work, only later"), "{why}");
        }
        assert!(matches!(gate(&room, &key, "key ctrl+n", &full), Gate::Go { .. }), "said once");
    }
    // The button of the next page was not there before: that is the next step, and it is not held up.
    let room = Room::new();
    room.say(1, "add one row and save it");
    let empty = scene("0 rows");
    let mut full = scene("Row added");
    full.items.iter_mut().filter(|i| i.id == 1).for_each(|i| i.name = "Save".into());
    let Gate::Go { step, .. } = gate(&room, &press, "press button \"Add row\"", &empty) else { panic!("the first press") };
    let tried = Tried { goal: 1, line: "press button \"Add row\"".into(), app: "ledger".into(), reach: Reach::Lasting, seen: Seen::CannotTell, note: String::new(), at: 0.0 };
    room.keeper.saw(&After { step, tried: &tried, scene: &empty, how: How::Direct, blocked: None, error: "", wanted: Some((&cond, false, false)), pixels: None, user: false, ms: 5 });
    let save = glider_brain::lines::read_line("press \"Save\"").unwrap();
    assert!(matches!(gate(&room, &save, "press button \"Save\"", &full), Gate::Go { .. }), "the next step");
}

/// A script that failed is no open end once its file was made in another way, whatever the script looked like.
#[tokio::test]
async fn a_file_made_in_another_way_makes_the_failed_script_good() {
    let missing = "It ended with code 1.\nexcel is not installed. Class not registered (0x80040154).";
    let scripts = [
        ("expert", json!({"program": "Excel", "script": "SaveAs \"D:\\out\\sums.csv\""})),
        ("shell", json!({"command": "(New-Object -ComObject Excel.Application).Run('D:\\out\\sums.csv')"})),
    ];
    for (made, is_good) in [("D:\\out\\sums.csv", true), ("D:\\out\\other.csv", false)] {
        for (tool, input) in &scripts {
            let room = Room::new();
            room.say(1, "put the sums into a table");
            assert_eq!(use_tool(&room, 1, tool, input.clone(), missing), None);
            assert_eq!(write_file(&room, 1, made, ""), None);
            let claim = room.keeper.claims_done(1, "Finished", &Scene::default());
            assert_eq!(!matches!(claim, Claim::NotYet(_)), is_good, "{tool}, {made}: {claim:?}");
        }
    }
}

// ---------------------------------------------------------------- the end, and going on

#[tokio::test]
async fn an_unfinished_job_goes_on_after_a_restart_and_a_finished_one_does_not() {
    let mut room = Room::new();
    room.say(1, "sort my photos by year");
    room.tool("task", json!({"goal": "sort photos", "parts": [{"do": "find them"}, {"do": "move them"}]})).await;
    room.tool("task", json!({"finished": ["1"]})).await;
    room.say(2, "sort my photos by year");
    room.keeper.over(2, Over::Done);
    room.restart();
    let waiting = room.keeper.unfinished();
    assert_eq!(waiting.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["sort photos"]);
    let Answer::AskModel { said, .. } = room.keeper.order(Order::Resume { task: None }) else { panic!("one job waits") };
    room.say(1, &said);
    let page = room.advise(1, &said, 0, &[]).fresh.expect("a page to go on with");
    assert!(page.contains("sort my photos by year") && page.contains("move them") && page.contains("a restart"), "{page}");
    assert!(room.keeper.unfinished().is_empty());
}

#[tokio::test]
async fn a_job_that_the_user_stopped_does_nothing_more() {
    let room = Room::new();
    room.say(1, "delete the old photos");
    room.text(Order::StopTask { task: 1 });
    assert_eq!(room.keeper.claims_done(1, "done", &Scene::default()), Claim::NotDone("Stopped.".into()));
    room.keeper.over(1, Over::Done);
    assert_eq!(room.state("delete the old"), Some(State::Stopped));
}

#[tokio::test]
async fn sleep_and_coming_back() {
    let room = Room::new();
    room.keeper.event(Event::Quiet);
    room.text(Order::Timer { text: "in 1 minute: remind me to stretch".into() });
    room.keeper.event(Event::Slept { seconds: 7_200 });
    room.keeper.event(Event::UserBack);
    assert_eq!(room.heard(), "", "nothing was finished meanwhile");
}

/// The window reads the snapshot inside the call, and many changes come as one.
#[tokio::test(start_paused = true)]
async fn many_changes_reach_the_window_as_one() {
    let room = Room::new();
    room.wait(1).await;
    let told = Arc::new(AtomicU32::new(0));
    let (count, window) = (told.clone(), room.keeper.clone());
    room.keeper.on_change(Arc::new(move || {
        let _ = window.view();
        count.fetch_add(1, Ordering::Relaxed);
    }));
    for goal in 1..=30 {
        room.say(goal, "open the letter");
    }
    assert_eq!(told.load(Ordering::Relaxed), 0);
    room.wait(1).await;
    assert_eq!(told.load(Ordering::Relaxed), 1);
    assert_eq!(room.keeper.view().tasks.len(), 30);
}

#[tokio::test]
async fn a_card_that_needs_a_yes_is_read_out_first() {
    let room = Room::new();
    room.keeper.set_prefs(Prefs { sensitive: false, ..Prefs::default() });
    *room.user.says.lock().unwrap() = Some("Yes".into());
    // Heard by ear and not typed, so it is no proof before the user has agreed.
    room.keeper.said(1, &Said { text: "remember that Tom's address is tom@example.com", exact: false, pasted: false });
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(room.heard().contains("ASKED") || room.heard().contains("Noted"), "{}", room.heard());
    assert!(room.text(Order::Memory { about: "Tom".into() }).contains("tom@example.com"));
}
