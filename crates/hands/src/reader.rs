//! Reads a whole window: decides how to ask its program, wakes sleeping web pages,
//! and gives up on programs that hang.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use glider_core::{Kind, Stop, WindowInfo};
use windows::Win32::UI::WindowsAndMessaging::{IsHungAppWindow, IsWindowVisible};

use crate::crew::{Crew, NoAnswer};
use crate::desktop::{inner_windows, old_dropdown_is_open, popups_of, visible_area};
use crate::node::{Maker, Node};
use crate::uia::{Client, Fault, Snapshot};
use crate::win::{Handle, class, hwnd};

/// Longest a reading may take, with every fallback.
const READ_LIMIT: Duration = Duration::from_secs(7);
/// Longest for going through a window control by control.
const WALK_LIMIT: Duration = Duration::from_millis(2500);
/// A page needs a moment after being asked for the first time.
const WAKE_LIMIT: Duration = Duration::from_millis(1500);
const WAKE_PAUSE: Duration = Duration::from_millis(80);
/// A page that stays empty is asked again only after this long.
const WAKE_AGAIN: Duration = Duration::from_secs(30);

pub struct Reader {
    client: Arc<Client>,
    crew: Crew,
    /// Pages that were asked to describe themselves, and when.
    woken: Mutex<HashMap<Handle, Instant>>,
    /// Windows that choked on being read in one go.
    slow: Mutex<HashSet<Handle>>,
}

/// How one window has to be asked.
struct Plan {
    window: Handle,
    popups: Vec<Handle>,
    /// Windows with a web page in them that still sleeps.
    pages: Vec<Handle>,
    everything: bool,
    /// Asking for the whole window at once would never end.
    step_by_step: bool,
}

struct Reading {
    snapshot: Snapshot,
    /// The window choked on being read in one go.
    choked: bool,
}

impl Reader {
    pub fn new(client: Arc<Client>, crew: Crew) -> Reader {
        Reader { client, crew, woken: Mutex::default(), slow: Mutex::default() }
    }

    /// What the program tells about a window: what is on screen, or `everything`.
    /// The error is written for the model.
    pub fn read(&self, w: &WindowInfo, everything: bool, stop: Option<&Stop>) -> Result<Snapshot, String> {
        if unsafe { IsHungAppWindow(hwnd(w.hwnd)) }.as_bool() {
            return Err(format!("{} is not responding right now, so its window cannot be read", w.app));
        }
        // In a minimized window nothing is on screen.
        let plan = self.plan(w, everything || w.minimized);
        let pages = plan.pages.clone();
        let client = self.client.clone();
        let answer = self.crew.ask(READ_LIMIT, stop, move || plan.carry_out(&client));
        match answer {
            Ok(Ok(reading)) => {
                self.remember(w.hwnd, &pages, reading.choked);
                Ok(reading.snapshot)
            }
            Ok(Err(Fault::Gone)) => Err(format!("the window of {} closed while it was being read", w.app)),
            Ok(Err(_)) => Err(format!("{} does not let its window be read; look at a picture instead", w.app)),
            Err(NoAnswer::NoThread) => Err("too many programs are not responding; wait a little".into()),
            Err(NoAnswer::Stopped) => Err("stopped".into()),
            Err(_) => {
                self.remember(w.hwnd, &pages, true);
                Err(format!("{} did not answer in time; look at a picture, or try again", w.app))
            }
        }
    }

    fn plan(&self, w: &WindowInfo, everything: bool) -> Plan {
        let woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        let asleep = |page: &Handle| woken.get(page).is_none_or(|at| at.elapsed() > WAKE_AGAIN);
        Plan {
            window: w.hwnd,
            popups: popups_of(w.hwnd, w.pid),
            pages: pages_in(w.hwnd).into_iter().filter(asleep).collect(),
            everything,
            step_by_step: chokes(&class(w.hwnd)) || self.is_slow(w.hwnd) || old_dropdown_is_open(),
        }
    }

    fn is_slow(&self, window: Handle) -> bool {
        self.slow.lock().unwrap_or_else(PoisonError::into_inner).contains(&window)
    }

    fn remember(&self, window: Handle, pages: &[Handle], choked: bool) {
        let mut woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        woken.retain(|&page, _| crate::desktop::is_window(page));
        woken.extend(pages.iter().map(|&page| (page, Instant::now())));
        let mut slow = self.slow.lock().unwrap_or_else(PoisonError::into_inner);
        slow.retain(|&w| crate::desktop::is_window(w));
        if choked {
            slow.insert(window);
        }
    }

    /// True if a page in this window was already asked to describe itself. Asking a
    /// page that nobody works with would only make the user's browser slower.
    pub fn is_awake(&self, window: Handle) -> bool {
        let pages = pages_in(window);
        let woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        pages.is_empty() || pages.iter().any(|p| woken.contains_key(p))
    }
}

impl Plan {
    fn carry_out(&self, client: &Client) -> Result<Reading, Fault> {
        let mut snapshot = Snapshot::default();
        for &popup in &self.popups {
            // A menu may close while it is being read. That is no reason to fail.
            let _ = client.read_window(popup, self.everything, &mut snapshot);
        }
        snapshot.popups_end = snapshot.nodes.len();
        let choked = self.read_main(client, &mut snapshot)?;
        if !self.pages.is_empty() && !choked {
            self.wake(client, &mut snapshot);
        }
        Ok(Reading { snapshot, choked })
    }

    /// True if the window choked on being asked for everything at once.
    fn read_main(&self, client: &Client, into: &mut Snapshot) -> Result<bool, Fault> {
        let at_once = if self.step_by_step { None } else { Some(client.read_window(self.window, self.everything, into)) };
        match at_once {
            Some(Ok(())) => return Ok(false),
            Some(Err(Fault::Gone)) => return Err(Fault::Gone),
            Some(Err(_)) | None => {}
        }
        client.walk_window(self.window, Instant::now() + WALK_LIMIT, into)?;
        Ok(at_once.is_some())
    }

    /// Asks sleeping pages for their name and reads again until they have content.
    fn wake(&self, client: &Client, snapshot: &mut Snapshot) {
        let until = Instant::now() + WAKE_LIMIT;
        while is_asleep(snapshot) && Instant::now() < until {
            for &page in &self.pages {
                let _ = client.wake_page(page);
            }
            std::thread::sleep(WAKE_PAUSE);
            let mut again = Snapshot { popups_end: snapshot.popups_end, ..Snapshot::default() };
            again.nodes.extend_from_slice(&snapshot.nodes[..snapshot.popups_end]);
            again.elements.extend_from_slice(&snapshot.elements[..snapshot.popups_end]);
            if self.read_main(client, &mut again).is_err() {
                return;
            }
            *snapshot = again;
        }
    }
}

/// The window part that draws a web page, in every program built on Chromium.
fn pages_in(window: Handle) -> Vec<Handle> {
    let shows = |&w: &Handle| unsafe { IsWindowVisible(hwnd(w)) }.as_bool() && !visible_area(w).is_empty();
    inner_windows(window).into_iter().filter(|&w| class(w) == "Chrome_RenderWidgetHostHWND").filter(shows).collect()
}

/// LibreOffice hangs when asked for a whole window at once (seen by cua-driver).
fn chokes(class: &str) -> bool {
    class.starts_with("SAL")
}

/// True while no page in the window has said anything about its contents.
fn is_asleep(snapshot: &Snapshot) -> bool {
    let speaks = |(i, n): (usize, &Node)| n.kind == Kind::Document && n.maker == Maker::Web && n.end > i + 1;
    !snapshot.nodes.iter().enumerate().skip(snapshot.popups_end).any(speaks)
}
