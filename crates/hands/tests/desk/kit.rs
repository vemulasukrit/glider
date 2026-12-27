//! Hands, a window to try them on, and short words for what the checks do all the time.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use glider_core::{Act, Area, Hands, Item, Kind, Outcome, Read, Scene, Stop, Target};
use glider_hands::{DeskHands, HandsOptions};

use crate::window::TITLE;

pub fn start_hands(hidden: &[&str]) -> DeskHands {
    let hidden_apps = hidden.iter().map(|h| (*h).to_owned()).collect();
    DeskHands::start(HandsOptions { hidden_apps, ignore_pid: 0 }).expect("the hands start")
}

pub fn read(hands: &DeskHands, window: &str) -> Scene {
    hands.read(&Read { window: Some(window.into()), ..Read::default() }).expect("the window can be read")
}

/// The one control of this kind and name. The names in the error are all from windows
/// these checks made themselves.
#[track_caller]
pub fn find(scene: &Scene, kind: Kind, name: &str) -> Item {
    let hits: Vec<&Item> = scene.items.iter().filter(|i| i.kind == kind && i.name == name).collect();
    let [hit] = hits[..] else {
        panic!("{} times {} {name:?} in:\n{}", hits.len(), kind.word(), scene.text(None));
    };
    hit.clone()
}

pub fn type_into(on: &Item, text: &str) -> Act {
    Act::Type { text: text.into(), on: Some(Target::Id(on.id)), replace: false, enter: false }
}

pub fn write_over(on: &Item, text: &str) -> Act {
    Act::Type { text: text.into(), on: Some(Target::Id(on.id)), replace: true, enter: false }
}

pub fn choose(on: &Item, option: &str) -> Act {
    Act::Choose { on: Target::Id(on.id), option: option.into() }
}

pub fn switch(on: &Item, to: Option<bool>) -> Act {
    Act::Toggle { on: Target::Id(on.id), to }
}

pub fn scroll(on: Option<Target>, down: i32) -> Act {
    Act::Scroll { on, down, right: 0 }
}

/// Hands, and a window to try them on.
pub struct Kit {
    pub hands: DeskHands,
    pub host: Host,
    pub title: &'static str,
}

impl Kit {
    /// The window with the old Windows controls.
    pub fn start() -> Kit {
        Kit::with(Host::start(), TITLE)
    }

    pub fn with(host: Host, title: &'static str) -> Kit {
        Kit { hands: start_hands(&[]), host, title }
    }

    #[track_caller]
    pub fn read(&self) -> Scene {
        read(&self.hands, self.title)
    }

    #[track_caller]
    pub fn item(&self, kind: Kind, name: &str) -> Item {
        find(&self.read(), kind, name)
    }

    pub fn act(&self, act: Act) -> Outcome {
        self.hands.act(&act, &Stop::new())
    }

    pub fn press(&self, on: &Item) -> Outcome {
        self.act(Act::press(Target::Id(on.id)))
    }

    /// Does something that has to work, and gives back what was said about it.
    #[track_caller]
    pub fn does(&self, act: Act) -> Outcome {
        let done = self.act(act);
        assert!(done.ok, "{done:?}");
        done
    }

    /// Does something that has to be refused, with these words in the reason.
    #[track_caller]
    pub fn refuses(&self, act: Act, because: &str) -> Outcome {
        let done = self.act(act);
        assert!(!done.ok && done.note.contains(because), "{done:?}");
        done
    }
}

/// The other program, with the window. It tells what really happened to it.
pub struct Host {
    process: Child,
    orders: Mutex<ChildStdin>,
    events: Mutex<Receiver<String>>,
    pub hwnd: isize,
}

impl Host {
    /// The window with the old Windows controls.
    pub fn start() -> Host {
        Host::with(Command::new(std::env::current_exe().expect("this program has a path")).arg("--window"))
    }

    /// A window made with Windows Forms ("forms") or WPF ("wpf").
    pub fn made_with(toolkit: &str) -> Host {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/desk/toolkits.ps1");
        Host::with(Command::new("powershell").args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File", script, toolkit]))
    }

    fn with(program: &mut Command) -> Host {
        let mut process = program.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("the window program starts");
        let orders = process.stdin.take().expect("its input");
        let output = BufReader::new(process.stdout.take().expect("its output"));
        let (tell, events) = channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if tell.send(line).is_err() {
                    break;
                }
            }
        });
        let mut host = Host { process, orders: Mutex::new(orders), events: Mutex::new(events), hwnd: 0 };
        host.hwnd = host.says("ready ").parse().expect("a window handle");
        host
    }

    /// Waits until the program says something that starts like this, and returns the rest.
    #[track_caller]
    pub fn says(&self, start: &str) -> String {
        // Starting PowerShell alone can take ten seconds on a busy PC.
        const LONGEST: Duration = Duration::from_secs(25);
        let until = Instant::now() + LONGEST;
        let mut heard = Vec::new();
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.events.lock().expect("one check at a time").recv_timeout(left) {
                Ok(event) => match event.strip_prefix(start) {
                    Some(rest) => return rest.to_owned(),
                    None => heard.push(event),
                },
                Err(_) => panic!("the window never said \"{start}\", only {heard:?}"),
            }
        }
    }

    /// Makes sure that nothing more happens to the window.
    #[track_caller]
    pub fn stays_quiet(&self) {
        let event = self.events.lock().expect("one check at a time").recv_timeout(Duration::from_millis(300));
        assert!(event.is_err(), "the window said {event:?}");
    }

    pub fn order(&self, what: &str) {
        writeln!(self.orders.lock().expect("one check at a time"), "{what}").expect("the window program listens");
    }

    /// Where its sheet of paper is on the screen.
    #[track_caller]
    pub fn paper(&self) -> Area {
        self.order("paper");
        let [x, y, w, h] = numbers(&self.says("paper at "))[..] else { panic!("four numbers") };
        Area::new(x, y, w, h)
    }

    /// What really stands in one of its controls.
    #[track_caller]
    pub fn text_in(&self, control: u32) -> String {
        self.order(&format!("tell {control}"));
        self.says("has ").trim_matches('"').replace("\\r\\n", "\n").replace("\\\"", "\"")
    }
}

/// Does something five times, and says how many milliseconds each of them took. What
/// happens in `between` is not counted.
pub fn five_times(mut what: impl FnMut(), mut between: impl FnMut()) -> Vec<u128> {
    let mut once = || {
        let started = Instant::now();
        what();
        let took = started.elapsed().as_millis();
        between();
        took
    };
    (0..5).map(|_| once()).collect()
}

pub fn numbers(text: &str) -> Vec<i32> {
    text.split(' ').filter_map(|n| n.parse().ok()).collect()
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
