//! Which window Glider works in, and where that window is now. Windows is asked on a thread
//! of its own, so a slow answer never holds a picture. While nobody wants to know, the thread
//! sleeps and costs nothing.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use glider_core::{Area, Point};

/// The window it works in, in desktop pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Found {
    pub id: isize,
    pub area: Area,
    /// Maximised, minimised or out of sight.
    pub shut: bool,
    /// Another window lies over the edge that the petals sit on.
    pub covered: bool,
    /// Width of its three buttons, 0 if Windows does not say.
    pub buttons: i32,
}

enum Order {
    At(Point),
    Rest,
}

/// How often the window is looked at: while it moves, and while it stands still.
const MOVING: Duration = Duration::from_millis(12);
const CALM: Duration = Duration::from_millis(70);
/// A menu or a hint may lie over it for a moment. After this the petals go to the top.
const COVERED: Duration = Duration::from_millis(450);

pub struct Seek {
    ask: Sender<Order>,
    answers: Receiver<Option<Found>>,
    /// The thread is awake.
    awake: bool,
    now: Option<Found>,
}

/// The two questions to Windows, so tests can answer them.
pub trait Ask: Send + 'static {
    fn at(&self, p: Point) -> Option<isize>;
    fn about(&self, id: isize) -> Option<Found>;
    /// It is on the screen: not minimised, not on another desktop.
    fn is_there(&self, _id: isize) -> bool {
        true
    }
    /// Another window lies over this spot of it.
    fn is_under(&self, _id: isize, _p: Point) -> bool {
        false
    }
}

impl Seek {
    /// `wake` is called when there is something new.
    pub fn new(windows: impl Ask, wake: impl Fn() + Send + 'static) -> Seek {
        let (ask, orders) = channel();
        let (tell, answers) = channel();
        // Without the thread it simply never knows a window, and stays at the top.
        let _ = std::thread::Builder::new().name("glider window".into()).spawn(move || watch(&windows, &orders, &tell, &wake));
        Seek { ask, answers, awake: false, now: None }
    }

    /// Glider went to work at this spot.
    pub fn look_at(&mut self, p: Point) {
        self.awake = true;
        let _ = self.ask.send(Order::At(p));
    }

    /// The work is over.
    pub fn rest(&mut self) {
        if std::mem::take(&mut self.awake) {
            let _ = self.ask.send(Order::Rest);
        }
        self.now = None;
    }

    /// What is known now. Never waits.
    pub fn found(&mut self) -> Option<Found> {
        while let Ok(f) = self.answers.try_recv() {
            self.now = f;
        }
        self.now.filter(|_| self.awake)
    }
}

fn watch(windows: &impl Ask, orders: &Receiver<Order>, tell: &Sender<Option<Found>>, wake: &impl Fn()) {
    let (mut id, mut last, mut pause) = (None, None, CALM);
    let mut under: Option<Instant> = None;
    loop {
        let order = match id {
            Some(_) => orders.recv_timeout(pause),
            None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match order {
            Ok(Order::At(p)) => id = windows.at(p),
            Ok(Order::Rest) => id = None,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let mut now = id.and_then(|h| windows.about(h));
        if let Some(f) = &mut now {
            let since = f.covered.then(|| *under.get_or_insert_with(Instant::now));
            under = since;
            f.covered = since.is_some_and(|t| t.elapsed() >= COVERED);
            f.shut |= f.covered;
        }
        if now.is_none() {
            id = None; // It was closed.
        }
        pause = if now == last { CALM.min(pause + Duration::from_millis(2)) } else { MOVING };
        if now != last {
            last = now;
            if tell.send(now).is_err() {
                return;
            }
            wake();
        }
    }
}

/// What a choice between windows needs to know about each of them.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    id: isize,
    area: Area,
    /// It belongs to Glider.
    ours: bool,
    /// The mouse goes through it, or nobody can see it.
    ghost: bool,
    /// The desktop, the taskbar and the like: nothing to sit on.
    shell: bool,
}

/// `all` is in the order of the screen, front first.
fn pick(all: &[Seen], p: Point) -> Option<isize> {
    let front = all.iter().find(|w| !w.ghost && w.area.contains(p))?;
    // If Glider's own window is in front there, the one behind it is not the one it works in.
    (!front.ours && !front.shell).then_some(front.id)
}

/// Where the petals sit on a window with these buttons, about. This part must be free.
fn edge(a: Area, buttons: i32) -> Point {
    Point::new(a.x + (a.w - buttons.max(138) * 3 / 2).max(a.w / 2), a.y + 6)
}

pub use real::Real;

mod real {
    use super::*;
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Dwm::*;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::BOOL;

    /// Every question here is answered by Windows itself. None waits for the other program,
    /// so a program that hangs is no problem.
    pub struct Real;

    const SHELL: &[&str] = &["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow"];

    fn hwnd(h: isize) -> HWND {
        HWND(h as *mut _)
    }
    fn area_of(r: RECT) -> Area {
        Area::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
    }
    fn attribute<T: Default>(h: isize, which: DWMWINDOWATTRIBUTE) -> Option<T> {
        let mut value = T::default();
        unsafe { DwmGetWindowAttribute(hwnd(h), which, (&raw mut value).cast(), size_of::<T>() as u32) }.ok()?;
        Some(value)
    }

    /// Without the invisible border that Windows adds for resizing.
    fn area(h: isize) -> Area {
        attribute::<RECT>(h, DWMWA_EXTENDED_FRAME_BOUNDS).map(area_of).filter(|a| !a.is_empty()).unwrap_or_else(|| {
            let mut r = RECT::default();
            unsafe { GetWindowRect(hwnd(h), &mut r) }.map_or(Area::default(), |()| area_of(r))
        })
    }
    fn is_hidden(h: isize) -> bool {
        !unsafe { IsWindowVisible(hwnd(h)) }.as_bool() || attribute::<u32>(h, DWMWA_CLOAKED).is_some_and(|c| c != 0)
    }

    fn see(h: isize) -> Seen {
        if is_hidden(h) || unsafe { IsIconic(hwnd(h)) }.as_bool() {
            return Seen { id: h, ghost: true, ..Seen::default() };
        }
        let extra = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(hwnd(h), GWL_EXSTYLE) } as u32);
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd(h), Some(&mut pid)) };
        let ours = pid == unsafe { GetCurrentProcessId() };
        // Glider's ink, petals and glass float over everything. Only its main window is a place.
        let floats = ours && extra.contains(WS_EX_TOOLWINDOW);
        let mut name = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd(h), &mut name) }.max(0) as usize;
        let shell = SHELL.contains(&String::from_utf16_lossy(&name[..n]).as_str());
        Seen { id: h, area: area(h), ours, ghost: floats || extra.contains(WS_EX_TRANSPARENT), shell }
    }

    fn owner(h: isize) -> isize {
        unsafe { GetAncestor(hwnd(h), GA_ROOTOWNER) }.0 as isize
    }

    /// Looks through everything in front of it. Its own menus and dialogs do not count.
    fn is_covered(id: isize, p: Point) -> bool {
        let mut h = id;
        // The order can change meanwhile, so there is an end to it.
        for _ in 0..500 {
            h = match unsafe { GetWindow(hwnd(h), GW_HWNDPREV) } {
                Ok(next) if !next.is_invalid() => next.0 as isize,
                _ => return false,
            };
            let w = see(h);
            if !w.ghost && w.area.contains(p) && owner(h) != id {
                return true;
            }
        }
        false
    }

    impl Ask for Real {
        fn at(&self, p: Point) -> Option<isize> {
            unsafe extern "system" fn note(h: HWND, list: LPARAM) -> BOOL {
                unsafe { &mut *(list.0 as *mut Vec<isize>) }.push(h.0 as isize);
                true.into()
            }
            let mut all: Vec<isize> = Vec::with_capacity(256);
            let _ = unsafe { EnumWindows(Some(note), LPARAM(&raw mut all as isize)) };
            let seen: Vec<Seen> = all.into_iter().map(see).collect();
            let found = pick(&seen, p)?;
            // A menu or a dialog belongs to the window it came from.
            let main = owner(found);
            Some(if main == 0 || is_hidden(main) { found } else { main })
        }

        fn about(&self, id: isize) -> Option<Found> {
            if !unsafe { IsWindow(Some(hwnd(id))) }.as_bool() {
                return None;
            }
            let shut = is_hidden(id) || unsafe { IsIconic(hwnd(id)).as_bool() || IsZoomed(hwnd(id)).as_bool() };
            let buttons = attribute::<RECT>(id, DWMWA_CAPTION_BUTTON_BOUNDS).map_or(0, |r| r.right - r.left);
            let area = area(id);
            Some(Found { id, area, shut, buttons, covered: !shut && is_covered(id, edge(area, buttons)) })
        }

        fn is_there(&self, id: isize) -> bool {
            !is_hidden(id) && !unsafe { IsIconic(hwnd(id)) }.as_bool()
        }
        fn is_under(&self, id: isize, p: Point) -> bool {
            is_covered(id, p)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    const P: Point = Point { x: 300, y: 300 };

    fn seen(id: isize) -> Seen {
        Seen { id, area: Area::new(100, 100, 800, 600), ..Seen::default() }
    }

    #[test]
    fn gliders_own_windows_are_never_taken() {
        let ink = Seen { ours: true, ghost: true, ..seen(1) };
        let own = Seen { ours: true, ..seen(2) };
        assert_eq!(pick(&[ink, seen(3), own], P), Some(3), "its ink is looked through");
        assert_eq!(pick(&[ink, own, seen(3)], P), None, "what lies behind its own window is not meant");
        assert_eq!(pick(&[seen(3)], Point { x: 5, y: 5 }), None);
        assert_eq!(pick(&[Seen { shell: true, ..seen(4) }, seen(3)], P), None, "nobody sits on the taskbar");
    }

    /// Windows that take their time to answer.
    struct Slow(Arc<Mutex<Option<Found>>>, Arc<AtomicU32>);
    impl Ask for Slow {
        fn at(&self, _: Point) -> Option<isize> {
            std::thread::sleep(Duration::from_millis(150));
            Some(7)
        }
        fn about(&self, _: isize) -> Option<Found> {
            self.1.fetch_add(1, Ordering::Relaxed);
            *self.0.lock().unwrap()
        }
    }

    fn wait_for(s: &mut Seek, want: Option<Area>) {
        let from = Instant::now();
        while s.found().map(|f| f.area) != want {
            assert!(from.elapsed().as_secs() < 20, "never came: {want:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_slow_answer_holds_nobody_and_a_moving_window_is_followed() {
        let a = Area::new(10, 20, 300, 200);
        let (now, asked) = (Arc::new(Mutex::new(Some(Found { id: 7, area: a, ..Found::default() }))), Arc::new(AtomicU32::new(0)));
        let mut s = Seek::new(Slow(now.clone(), asked.clone()), || {});
        let t = Instant::now();
        s.look_at(P);
        assert_eq!(s.found(), None);
        assert!(t.elapsed() < Duration::from_millis(100), "it waited {:?}", t.elapsed());
        wait_for(&mut s, Some(a));
        let b = Area { x: 90, ..a };
        now.lock().unwrap().as_mut().unwrap().area = b;
        wait_for(&mut s, Some(b));
        // The work is over: nobody asks Windows any more.
        s.rest();
        assert_eq!(s.found(), None);
        std::thread::sleep(Duration::from_millis(300));
        let before = asked.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(asked.load(Ordering::Relaxed), before);
        // It was closed while Glider worked in it.
        s.look_at(P);
        wait_for(&mut s, Some(b));
        *now.lock().unwrap() = None;
        wait_for(&mut s, None);
    }

    /// Only looks. Nothing on the desktop is touched.
    #[test]
    fn the_real_question_is_quick() {
        let t = Instant::now();
        if let Some(id) = Real.at(P) {
            assert!(Real.about(id).is_some_and(|f| f.id == id));
        }
        assert!(Real.about(0).is_none());
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    }

    #[test]
    fn it_leaves_a_window_that_another_one_covers_but_not_for_a_menu() {
        let a = Area::new(10, 20, 300, 200);
        let now = Arc::new(Mutex::new(Some(Found { id: 7, area: a, ..Found::default() })));
        let cover = |yes: bool| now.lock().unwrap().as_mut().unwrap().covered = yes;
        let mut s = Seek::new(Slow(now.clone(), Arc::default()), || {});
        s.look_at(P);
        wait_for(&mut s, Some(a));
        cover(true);
        std::thread::sleep(Duration::from_millis(150));
        cover(false);
        std::thread::sleep(Duration::from_millis(400));
        assert!(!s.found().unwrap().shut, "a menu is no reason to go");
        cover(true);
        let from = Instant::now();
        while !s.found().unwrap().shut {
            assert!(from.elapsed().as_secs() < 20, "it stays on top of another window");
            std::thread::sleep(Duration::from_millis(5));
        }
        cover(false);
        while s.found().unwrap().shut {
            assert!(from.elapsed().as_secs() < 40, "it never comes back");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_edge_it_needs_is_on_the_window() {
        for (w, buttons) in [(200, 0), (700, 138), (3000, 280)] {
            let a = Area::new(-900, 40, w, 500);
            assert!(a.contains(edge(a, buttons)), "{w}");
        }
    }

    /// Two windows, side by side.
    struct Pair;
    impl Ask for Pair {
        fn at(&self, p: Point) -> Option<isize> {
            std::thread::sleep(Duration::from_millis(80));
            Some(if p.x < 500 { 1 } else { 2 })
        }
        fn about(&self, id: isize) -> Option<Found> {
            Some(Found { id, area: Area::new(id as i32 * 500, 0, 400, 300), ..Found::default() })
        }
    }

    #[test]
    fn an_answer_for_the_last_task_is_not_taken_for_this_one() {
        let mut s = Seek::new(Pair, || {});
        s.look_at(P);
        std::thread::sleep(Duration::from_millis(20));
        s.rest();
        s.look_at(Point { x: 900, y: 10 });
        let from = Instant::now();
        loop {
            match s.found().map(|f| f.id) {
                Some(id) => return assert_eq!(id, 2, "it went to the window of the last task"),
                None => assert!(from.elapsed().as_secs() < 20, "never came"),
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
