//! The memory and the long tasks, joined to the screen: commands go in, a finished picture of
//! everything comes out. The deciding happens in `glider-mind`.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use glider_brain::{Brain, OpenChat};
use glider_core::face::Question;
use glider_core::{Approval, Clock, Command, Decision, Effort, Face, Hands, Settings, Stop};
use glider_live::{Link, News};
use glider_mind::ladder::Dial;
use glider_mind::{Answer, AskUser, Event, Keeper, Options, Order, TaskRow, View, Workbench, goal::State, tuning::Tuning, world::PcWorld};
use glider_screens::window::{Facts, Goal, How, Job, Note, Recipe, Tap, Timer};

/// Commands after "/" that work without the screen: name and what it is for.
pub const COMMANDS: &[(&str, &str)] = &[
    ("/goal", "Keep going until something is true"),
    ("/plan", "Plan it first"),
    ("/schedule", "Do it later, or again and again"),
    ("/tasks", "What it is doing"),
    ("/background", "Go on behind the scenes"),
    ("/resume", "Go on with something from before"),
    ("/btw", "Ask something on the side"),
    ("/undo", "Go back to before the last change"),
    ("/recap", "Where are we?"),
    ("/compact", "Tidy up a long chat"),
    ("/effort", "Low, medium, high, extra, max"),
    ("/remember", "Keep something in mind"),
    ("/forget", "Remove something from memory"),
    ("/tried", "What failed, and why it is not tried again"),
    ("/recipes", "Jobs it can do by itself"),
    ("/deep-research", "Look into something properly"),
    ("/private", "Keep nothing of this chat"),
    ("/doctor", "Is everything all right?"),
];

/// Opens the memory. Inside the runtime.
pub fn open(settings: &Settings, clock: Clock, hands: Arc<dyn Hands>, link: &Link) -> Result<Keeper> {
    let world = Arc::new(PcWorld::new(hands));
    let keeper = Keeper::open(Options { home: glider_core::paths::home(), settings: settings.clone(), clock, world, tuning: Tuning::default() })?;
    for t in keeper.trouble() {
        link.tell(News::Note(t));
    }
    Ok(keeper)
}

/// After the brain has started: tasks in the background get their tools, and the window its rows.
pub fn attach(keeper: &Keeper, chat: OpenChat, brain: &Brain, settings: &Arc<RwLock<Settings>>, link: &Link) {
    let services = settings.read().unwrap_or_else(|e| e.into_inner()).services.clone();
    keeper.attach(Workbench { chat, deck: brain.deck(), services, ask: Arc::new(Screen(link.clone())) });
    let (link, seen) = (link.clone(), keeper.clone());
    show(&link, &seen.view(), seen.prefs().memory);
    keeper.on_change(Arc::new(move || show(&link, &seen.view(), seen.prefs().memory)));
}

/// A choice in the window, given to the memory too.
pub fn settings(keeper: &Keeper, s: &Settings) {
    keeper.settings(s);
    let mut p = keeper.prefs();
    let before = p.clone();
    (p.memory, p.recipes, p.effort) = (s.memory, s.recipes, level(s.effort));
    if p != before {
        keeper.set_prefs(p);
    }
}

/// Low is where the app starts, so it is no sign of a wish: Glider then decides by itself.
fn level(e: Effort) -> Dial {
    match e {
        Effort::Quick => Dial::Low,
        Effort::Low => Dial::Automatic,
        Effort::Medium => Dial::Medium,
        Effort::High => Dial::High,
        Effort::Extra => Dial::Extra,
        Effort::Max => Dial::Max,
    }
}

/// Tells the memory when the PC slept, the battery changed or nobody is there. One look every five
/// seconds, which costs nothing that can be measured.
pub async fn watch(keeper: Keeper) {
    let mut last = Pc::now();
    let mut away = false;
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let now = Pc::now();
        let slept = (now.with_sleep - last.with_sleep).saturating_sub(now.awake - last.awake) / 10_000_000;
        if slept >= 30 {
            keeper.event(Event::Slept { seconds: slept });
        }
        if (now.percent, now.plugged) != (last.percent, last.plugged)
            && let Some(percent) = now.percent
        {
            keeper.event(Event::Battery { percent, plugged: now.plugged });
        }
        if away != (now.idle >= QUIET) {
            away = !away;
            keeper.event(if away { Event::Quiet } else { Event::UserBack });
        }
        last = now;
    }
}

/// Seconds without a key or the mouse after which slow work may start.
const QUIET: u32 = 300;

struct Pc {
    /// In units of 100 nanoseconds, once with and once without the time asleep.
    with_sleep: u64,
    awake: u64,
    percent: Option<u8>,
    plugged: bool,
    idle: u32,
}

impl Pc {
    fn now() -> Pc {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        use windows::Win32::System::SystemInformation::GetTickCount;
        use windows::Win32::System::WindowsProgramming::{QueryInterruptTime, QueryUnbiasedInterruptTime};
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut awake = 0;
        let mut power = SYSTEM_POWER_STATUS::default();
        let mut input = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        unsafe {
            let with_sleep = QueryInterruptTime();
            let _ = QueryUnbiasedInterruptTime(&mut awake);
            let knows = GetSystemPowerStatus(&mut power).is_ok() && power.BatteryLifePercent <= 100;
            let idle = if GetLastInputInfo(&mut input).as_bool() { GetTickCount().wrapping_sub(input.dwTime) / 1000 } else { 0 };
            Pc { with_sleep, awake, percent: knows.then_some(power.BatteryLifePercent), plugged: power.ACLineStatus != 0, idle }
        }
    }
}

/// Reads a typed command. `None` = it is no command for the mind.
pub fn order(text: &str) -> Option<Order> {
    let (name, rest) = text.trim().split_once(char::is_whitespace).unwrap_or((text.trim(), ""));
    let rest = rest.trim();
    let own = || rest.to_owned();
    Some(match name {
        "/goal" => match rest {
            "" | "status" => Order::GoalStatus,
            "clear" | "stop" | "off" => Order::GoalClear,
            _ => Order::Goal { text: own() },
        },
        "/plan" => Order::PlanFirst,
        "/loop" | "/schedule" => Order::Timer { text: own() },
        "/tasks" | "/status" => Order::Tasks,
        "/background" => Order::Background,
        "/resume" => Order::Resume { task: rest.parse().ok() },
        "/btw" => Order::Aside { text: own() },
        "/undo" | "/rewind" => Order::Rewind { to_part: rest.parse().ok() },
        "/recap" => Order::Recap,
        "/compact" => Order::Fold,
        "/context" => Order::Context,
        "/model" => Order::Model { name: own() },
        "/effort" => Order::Effort { dial: dial(rest)?, only_now: false },
        "/remember" => Order::Remember { text: own() },
        "/forget" => Order::Forget { what: own() },
        "/tried" => match rest.strip_prefix("again ") {
            Some(card) => Order::Lift { card: card.trim().into() },
            None => Order::Tried,
        },
        "/recipes" | "/skills" => Order::Recipes,
        "/deep-research" => Order::Research { text: own() },
        "/private" => Order::Private { on: rest != "off" },
        "/doctor" => Order::Doctor,
        _ => return None,
    })
}

fn dial(word: &str) -> Option<Dial> {
    Some(match word.to_lowercase().as_str() {
        "auto" | "automatic" => Dial::Automatic,
        "low" => Dial::Low,
        "medium" => Dial::Medium,
        "high" => Dial::High,
        "extra" | "extra high" | "xhigh" => Dial::Extra,
        "max" => Dial::Max,
        _ => return None,
    })
}

/// What the mind says to an order goes on the screen, or on to the model.
pub fn answer(a: Answer, brain: &Brain, link: &Link) {
    match a {
        Answer::Text(t) | Answer::CannotDo(t) => link.tell(News::Note(t)),
        Answer::Which(all) => link.tell(News::Note(format!("Which one: {}?", all.join(", ")))),
        // Only `said` are the user's words, and only they can allow something. The note is background.
        Answer::AskModel { said, note } => {
            if !note.is_empty() {
                brain.note(note);
            }
            brain.send(Command::Say(said));
        }
    }
}

/// Presses in the window that belong to memory and tasks. True if it was one.
pub fn tap(t: &Tap, keeper: &Keeper, brain: &Brain, link: &Link) -> bool {
    let order = match t {
        Tap::EndGoal => Order::GoalClear,
        Tap::ForgetMemory(id) => match keeper.view().cards.iter().find(|c| number(&c.id) == *id) {
            Some(c) => Order::Forget { what: c.id.clone() },
            None => return true,
        },
        Tap::OpenJob(id) => Order::Resume { task: Some(*id) },
        Tap::StopJob(id) => Order::StopTask { task: *id },
        Tap::RunRecipe(n) => match keeper.view().recipes.get(*n) {
            Some(r) => Order::RunRecipe { id: r.id.clone() },
            None => return true,
        },
        Tap::DeleteRecipe(n) => match keeper.view().recipes.get(*n) {
            Some(r) => Order::DeleteRecipe { id: r.id.clone() },
            None => return true,
        },
        Tap::ToggleTimer(n) => match keeper.view().timers.get(*n) {
            Some(t) => Order::TimerOn { id: t.id, on: !t.on },
            None => return true,
        },
        _ => return false,
    };
    answer(keeper.order(order), brain, link);
    true
}

/// The window counts memories by number, the mind names them.
fn number(id: &str) -> u64 {
    let mut h = DefaultHasher::new();
    id.hash(&mut h);
    h.finish()
}

/// Copies what the mind knows into the window.
pub fn show(link: &Link, v: &View, memory_on: bool) {
    let jobs = v.tasks.iter().filter(|t| t.parent.is_some() || t.state != State::Running).map(job).collect();
    let goal = v.tasks.iter().find(|t| t.parent.is_none() && t.all.is_some() && live(t.state)).map(goal);
    let memory = v.cards.iter().map(|c| Note { id: number(&c.id), text: c.text.clone(), from: c.from.clone(), kind: c.kind.clone() }).collect();
    let recipes = v.recipes.iter().map(|r| Recipe { name: r.name.clone(), say: r.say.clone(), steps: r.steps, seconds: r.seconds }).collect();
    let timers = v.timers.iter().map(|t| Timer { name: t.name.clone(), when: t.when.clone(), on: t.on }).collect();
    link.window(move |f: &mut Facts| {
        f.memory_on = memory_on;
        (f.jobs, f.goal, f.memory, f.recipes, f.timers) = (jobs, goal, memory, recipes, timers);
    });
}

fn live(s: State) -> bool {
    matches!(s, State::Running | State::Waiting | State::Asleep | State::Paused)
}

fn job(t: &TaskRow) -> Job {
    let how = match t.state {
        _ if t.needs_you.is_some() => How::Waiting,
        State::Running => How::Running,
        State::Waiting | State::Asleep | State::Paused => How::Waiting,
        State::Proven | State::Finished => How::Done,
        State::NoWay | State::Impossible => How::Failed,
        State::Stopped => How::NotRun,
    };
    let note = t.needs_you.clone().unwrap_or_else(|| t.now.clone());
    let tokens = (t.usage.input + t.usage.cache_write + t.usage.output).min(u32::MAX as u64) as u32;
    Job { id: t.id, helper: t.parent.is_some(), name: t.title.clone(), note, how, seconds: t.seconds as f32, tokens }
}

fn goal(t: &TaskRow) -> Goal {
    let minutes = (t.seconds / 60.0) as u64;
    let since = if minutes < 60 { format!("{minutes} min") } else { format!("{} h {} min", minutes / 60, minutes % 60) };
    Goal { text: t.title.clone(), done: t.done, of: t.all.unwrap_or(0), since, ruled_out: t.ruled_out.clone() }
}

/// Questions of tasks that run in the background, asked on the screen.
pub struct Screen(pub Link);

#[async_trait]
impl AskUser for Screen {
    async fn ask(&self, _task: u64, question: &str, choices: &[String], stop: &Stop) -> Option<String> {
        tokio::select! {
            answer = self.0.ask(Question { text: question.into(), choices: choices.to_vec() }) => answer,
            () = stop.cancelled() => None,
        }
    }

    async fn approve(&self, _task: u64, a: Approval) -> Decision {
        let choices = vec![a.yes.clone(), "Not now".to_owned()];
        // Only the exact word on the button is a yes. Anything else that is typed is not.
        match self.0.ask(Question { text: format!("{} {}", a.title, a.detail), choices }).await {
            Some(said) if said == a.yes => Decision::Yes,
            _ => Decision::No,
        }
    }

    fn tell(&self, _task: u64, text: &str) {
        self.0.tell(News::Note(text.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_commands_become_orders() {
        assert_eq!(order("/goal all invoices are in the sheet"), Some(Order::Goal { text: "all invoices are in the sheet".into() }));
        assert_eq!(order("/goal"), Some(Order::GoalStatus));
        assert_eq!(order("/effort max"), Some(Order::Effort { dial: Dial::Max, only_now: false }));
        assert_eq!(order("/effort very"), None);
        assert_eq!(order("/tried again c12"), Some(Order::Lift { card: "c12".into() }));
        assert_eq!(order("write /goal into the file"), None);
    }

    #[test]
    fn every_command_in_the_list_is_understood() {
        for (name, _) in COMMANDS {
            let text = if *name == "/effort" { "/effort high".to_owned() } else { format!("{name} x") };
            assert!(order(&text).is_some(), "{name}");
        }
    }
}
