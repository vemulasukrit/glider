//! Glider. Without words it opens the app. `--quiet` opens only the orb, `--mcp` lends the
//! running Glider's tools to another program over stdin and stdout. `--hidden` is for tests:
//! everything runs, but no window is ever shown and the microphone stays off. `--inside` is how the add-on in the
//! Claude app starts it: that app thinks and hears, and only the orb is there. `--show` brings the orb out at once;
//! without it only a sign in the message box is there, and nothing listens before the user presses it. `--ear`, `--engine` and `--folder` say where Claude's dictation is found.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod account;
mod doors;
mod engine;
mod imagine;
mod join;
mod one;
mod parent;
mod start;
mod switch;
mod tied;

use std::process::ExitCode;
use std::sync::Arc;

use glider_live::{Link, News};

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let has = |w: &str| words.iter().any(|x| x == w);
    let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(4).thread_name("glider work").on_thread_start(before_others).enable_all().build() {
        Ok(rt) => rt,
        Err(e) => return failed(&e.into()),
    };
    if has(glider_link::MCP_WORD) {
        // Stdout belongs to the other program. Nothing may be printed there.
        return match rt.block_on(join::lend()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e:#}");
                ExitCode::FAILURE
            }
        };
    }
    // A test must not wake the Glider that the user works with. Those with the same folder of their own belong together.
    let name = match std::env::var("GLIDER_HOME") {
        Ok(home) => format!("glider-test-{}", home.replace(['\\', '/', ':'], "-")),
        Err(_) if has("--hidden") => format!("glider-hidden-{}", std::process::id()),
        Err(_) => "glider".into(),
    };
    if has(glider_link::inside::WORD) {
        let after = |word: &str| words.iter().skip_while(|a| *a != word).nth(1).map(std::path::PathBuf::from);
        // The app does not tell its add-ons where its engine is, but the engine is what has started this program.
        let engine = after("--engine").or_else(parent::program).unwrap_or_default();
        // Always Claude's ear. If a part is missing it says so, and never listens with the weak one of Windows.
        let ear = glider_voice::ByClaude { engine, addon: after("--ear").unwrap_or_default(), folder: after("--folder").unwrap_or_default() };
        let done = inside(&rt, &name, ear, has("--hidden"), has(SHOW));
        if done.is_ok() && is_closed() {
            // Everything is saved. The usual way out can take seconds, and the user wants it off the screen now.
            unsafe {
                let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::System::Threading::GetCurrentProcess(), GONE);
            }
        }
        rt.shutdown_timeout(std::time::Duration::from_secs(2));
        return match done {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => failed(&e),
        };
    }
    let one = match one::only(&name) {
        Ok(Some(one)) => Arc::new(one),
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => return failed(&e),
    };
    let (link, news) = Link::new();
    let again = link.clone();
    one.when_called(move || again.tell(News::Open));
    let done = join::app(&rt, link, news, join::How { window: !has(start::QUIET), hidden: has("--hidden"), inside: None, ear: None, spot: None, awake: None, free: Default::default() });
    glider_core::trail::note("all parts are let go");
    // Work that hangs must not keep a closed Glider alive.
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
    glider_core::trail::note("closed");
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => failed(&e),
    }
}

const SHOW: &str = "--show";
/// It ends with this when the user has closed it for good, so that the add-on does not start it again.
const GONE: u32 = 9;

/// The user has closed it for good. Only a call by them (`SHOW`) ends that.
fn is_closed() -> bool {
    glider_core::paths::home().join(glider_live::CLOSED).exists()
}

/// Where a Glider inside the app stands.
#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum Stage {
    /// The Glider of another session is the one on the screen.
    Waits,
    /// Only its sign is there. Nothing listens, looks or thinks.
    Rests,
    Runs,
}

/// Glider as an add-on. It lives as long as the session that started it, and waits while another session has one.
/// `asked` = the user has just pressed. Otherwise it waits for a press, however often they used it before.
fn inside(rt: &tokio::runtime::Runtime, name: &str, ear: glider_voice::ByClaude, hidden: bool, asked: bool) -> anyhow::Result<()> {
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
    if asked {
        let _ = std::fs::remove_file(glider_core::paths::home().join(glider_live::CLOSED));
    } else if is_closed() {
        return Ok(());
    }
    let (link, news) = Link::new();
    let (runs, awake) = (Arc::new(one::Mark::new(&format!("{name}-runs"))?), Arc::new(one::Mark::new(&format!("{name}-awake"))?));
    let is_over = Arc::new(AtomicBool::new(false));
    let stage = Arc::new(AtomicU8::new(Stage::Waits as u8));
    // Somebody wants it out (true), or it is over (false).
    let (press, pressed) = std::sync::mpsc::channel::<bool>();
    let show = {
        let (stage, tell, press, all) = (stage.clone(), link.clone(), press.clone(), name.to_owned());
        move || match stage.load(Ordering::Relaxed) {
            // This only wakes the one of the other session.
            s if s == Stage::Waits as u8 => drop(one::only(&all)),
            s if s == Stage::Rests as u8 => drop(press.send(true)),
            _ => tell.tell(News::Shown),
        }
    };
    let (over, tell, ends, shows, ran) = (is_over.clone(), link.clone(), press.clone(), show.clone(), runs.clone());
    let _here = rt.enter();
    let free = Arc::new(AtomicBool::new(false));
    let asks_nothing = free.clone();
    let app = glider_link::inside::Inside::start(tokio::io::stdin(), tokio::io::stdout(), move |word| match word {
        "show" => shows(),
        "rest" => tell.tell(News::Rest),
        "off" | "" => {
            // Closed by the user, and not only the session that it lived in.
            if word == "off" {
                ran.set(false);
            }
            over.store(true, Ordering::Relaxed);
            let _ = ends.send(false);
            tell.tell(News::Quit);
            // Everything is saved within a tenth of a second. What still hangs on Windows after that must not keep
            // the next press of the button waiting.
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(900));
                // The usual exit asks every library to say goodbye first, and that took six seconds.
                unsafe {
                    let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::System::Threading::GetCurrentProcess(), 0);
                }
            });
        }
        // Glider asks as much or as little as the app itself.
        mode if mode.starts_with("mode ") => asks_nothing.store(mode == "mode bypassPermissions", Ordering::Relaxed),
        // Only for tests: words that count as typed.
        words if hidden => tell.tell(News::Typed(words.into())),
        _ => {}
    });
    app.tell(serde_json::json!({"now": "elsewhere"}));
    let Some(one) = rt.block_on(one::turn(name, || !is_over.load(Ordering::Relaxed) && !is_closed()))? else { return Ok(()) };
    stage.store(Stage::Rests as u8, Ordering::Relaxed);
    let one = Arc::new(one);
    one.when_called(show.clone());
    let spot = {
        let sign = Arc::new(std::sync::OnceLock::<glider_spot::Spot>::new());
        let (seen, tell) = (sign.clone(), link.clone());
        let spot = glider_spot::Spot::start(hidden, move || match seen.get().map(glider_spot::Spot::look) {
            Some(glider_spot::Look::Listening | glider_spot::Look::Working) => tell.tell(News::Rest),
            _ => show(),
        })?;
        let _ = sign.set(spot.clone());
        spot
    };
    // The one before went away with its session while the user had it out.
    let goes_on = !asked && runs.is_set();
    // In a test nobody listens.
    let warm = || if hidden { Ok(None) } else { ear.warm().map(Some) };
    let ear = if asked || goes_on {
        warm()?
    } else {
        app.tell(serde_json::json!({"now": "off"}));
        // The app has enough to do in its first seconds, and many sessions end within them.
        const CALM: std::time::Duration = std::time::Duration::from_secs(3);
        let early = match pressed.recv_timeout(CALM) {
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            other => Some(other == Ok(true)),
        };
        if early == Some(false) {
            return Ok(());
        }
        // It only gets ready. The microphone stays closed until the press.
        let ear = warm()?;
        if early.is_none() && pressed.recv() != Ok(true) {
            return Ok(());
        }
        ear
    };
    if !goes_on || awake.is_set() {
        link.tell(News::Shown);
    }
    runs.set(true);
    stage.store(Stage::Runs as u8, Ordering::Relaxed);
    app.tell(serde_json::json!({"now": "starting"}));
    spot.show(glider_spot::Look::Starting);
    let done = join::app(rt, link, news, join::How { window: false, hidden, inside: Some(app), ear, spot: Some(spot), awake: Some(awake), free });
    // The user has closed it by voice or at the orb. After a fault it may come back.
    if done.is_ok() && !is_over.load(Ordering::Relaxed) {
        runs.set(false);
    }
    done
}

/// "Stop" has to work at once, also while other programs keep the whole processor busy.
fn before_others() {
    use windows::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetPriorityClass,
        SetProcessInformation, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    // It rests nearly all the time. When it does something, somebody is waiting for it.
    let full_speed = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED, StateMask: 0 };
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
        let _ = SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const full_speed).cast(), size_of_val(&full_speed) as u32);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
}

/// The reason goes into a file, because a program without a window has nowhere to say it.
fn failed(e: &anyhow::Error) -> ExitCode {
    let text = format!("{e:?}\n");
    let _ = glider_core::paths::save(&glider_core::paths::file("last-error.txt"), text.as_bytes());
    eprint!("{text}");
    ExitCode::FAILURE
}
