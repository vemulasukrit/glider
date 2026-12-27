//! One screen, and the thread that watches it.
//!
//! The thread keeps an up-to-date copy of the screen, the still, for as long as somebody needs
//! one. Pictures and backdrops are made from the still, so they never wait for the screen. When
//! nobody needed anything for a while, it gives everything back to Windows and sleeps.

use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use glider_core::{Area, Stop};
use windows::Win32::Foundation::RECT;

use crate::backdrop::Pane;
use crate::desk::Desk;
use crate::hurry::Hurry;
use crate::lock::{GLANCE, lock, wait};
use crate::motion::Judge;
use crate::port::{Fresh, Port, Trouble, whole};
use crate::screens::{Place, RealPixels};
use crate::still::{Keeper, Still, bounds, clip, drop_ignored, empty, overlap, touch};

/// Nobody can use more pictures per second than this gives, however fast the screen is.
const PACE: Duration = Duration::from_millis(15);
/// After so many images in a row that nobody needed, one now and then is enough.
const BORED: u32 = 20;
const NOW_AND_THEN: Duration = Duration::from_millis(50);
/// Who was away for longer than this may have missed something.
const AWAY: Duration = Duration::from_millis(30);
/// The thread looks up at least this often, to see whether it is still needed. Who starts to wait
/// for a still screen gets the first answer after this.
const LONG: Duration = Duration::from_millis(100);
const FOREVER: Duration = Duration::from_secs(3600);
/// A backdrop could not be painted because its texture was in use. Try again after this.
const SOON: Duration = Duration::from_millis(8);
/// Some ports cannot tell when something changes. They are asked this often.
const POLL: Duration = Duration::from_millis(66);
/// How long to be content with such a port before trying for a better one.
const CONTENT: Duration = Duration::from_secs(10);

/// How the pixels of a screen are read right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// Not at all, because nobody needs them.
    Asleep,
    /// Desktop Duplication: fast, and costs nothing while the screen does not change.
    Duplication,
    /// Copied with GDI, the slow way, and this is why.
    Copying(String),
    /// Windows does not let anybody see this screen, and this is why.
    Blind(String),
}

pub(crate) struct Monitor {
    pub area: Area,
    desk: Weak<Desk>,
    place: Mutex<Place>,
    state: Mutex<State>,
    /// Rings when the thread has something to do.
    bell: Condvar,
    /// Rings when the thread has done something.
    news: Condvar,
}

struct State {
    rung: bool,
    quit: bool,
    /// There is no thread, because it has ended or could not start.
    gone: bool,
    /// Whoever needs an image raises `asked`. The thread raises `answered` to what `asked` was
    /// before it looked.
    asked: u64,
    answered: u64,
    /// How many are waiting for an answer, or just got one.
    askers: u32,
    /// Which part the askers need.
    want: RECT,
    /// When somebody last needed this screen.
    needed: Instant,
    still: Option<Arc<Still>>,
    /// The thread is listening and has missed nothing, so the still shows the screen as it is now.
    current: bool,
    /// All changes until this moment have been seen for sure. Between now and then there may be one
    /// that has not reached us yet, because the PC is busy.
    known: Instant,
    /// Counts the images. As long as it stays the same, nothing changed.
    images: u64,
    trouble: Option<Trouble>,
    way: Way,
    /// Everybody who is waiting for this screen to keep still.
    watchers: Vec<Wish>,
    /// Since when nothing worth waiting for happened. `None` until watching works.
    quiet_since: Option<Instant>,
    judge: Judge,
}

/// Somebody wants to know when the screen has been still for `quiet`.
#[derive(Clone, Copy)]
struct Wish {
    begun: Instant,
    quiet: Duration,
}

impl State {
    /// When the next wish comes true if nothing happens until then.
    fn next_wish(&self) -> Option<Instant> {
        let since = self.quiet_since?;
        self.watchers.iter().map(|w| since.max(w.begun) + w.quiet).filter(|due| *due > self.known).min()
    }
}

impl Monitor {
    /// Starts watching a screen, or rather sleeping until somebody needs it.
    ///
    /// If Windows has no thread to spare, the screen is still in the list and says what is wrong
    /// with it, and whoever needs it makes the next try.
    pub fn start(desk: &Arc<Desk>, place: Place) -> Arc<Monitor> {
        let now = Instant::now();
        let area = place.screen.area;
        let state = State {
            rung: false,
            quit: false,
            gone: true,
            asked: 0,
            answered: 0,
            askers: 0,
            want: RECT::default(),
            needed: now.checked_sub(Duration::from_secs(3600)).unwrap_or(now),
            still: None,
            current: false,
            known: now,
            images: 0,
            trouble: None,
            way: Way::Asleep,
            watchers: Vec::new(),
            quiet_since: None,
            judge: Judge::new(area.w, area.h, place.screen.scale, now),
        };
        let monitor = Arc::new(Monitor {
            area,
            desk: Arc::downgrade(desk),
            place: Mutex::new(place),
            state: Mutex::new(state),
            bell: Condvar::new(),
            news: Condvar::new(),
        });
        monitor.revive();
        monitor
    }

    /// Makes sure that there is a thread.
    fn revive(self: &Arc<Monitor>) {
        // Taken before the lock and so let go after it: the last one to let go of the desk locks
        // every screen.
        let Some(desk) = self.desk.upgrade() else { return };
        let mut state = lock(&self.state);
        if !state.gone || state.quit {
            return;
        }
        let (weak, me) = (self.desk.clone(), self.clone());
        match desk.world.thread(Box::new(move || work(weak, me))) {
            Ok(()) => (state.gone, state.trouble, state.way) = (false, None, Way::Asleep),
            Err(e) => {
                let trouble = Trouble::Other(format!("Windows could not start what watches this screen: {e}"));
                state.way = Way::Blind(trouble.to_string());
                state.trouble = Some(trouble);
            }
        }
    }

    pub fn place(&self) -> Place {
        lock(&self.place).clone()
    }

    /// The taskbar or the scaling changed, but not a single pixel moved.
    pub fn update(&self, place: Place) {
        lock(&self.state).judge.set_scale(place.screen.scale);
        *lock(&self.place) = place;
    }

    pub fn way(&self) -> Way {
        lock(&self.state).way.clone()
    }

    pub fn quit(&self) {
        self.ring(|state| state.quit = true);
    }

    /// Lets the thread see what is new for it.
    pub fn wake(self: &Arc<Monitor>) {
        self.revive();
        self.ring(|_| ());
    }

    /// Says that this screen is needed soon, so that waking up can start.
    pub fn need(self: &Arc<Monitor>) {
        self.revive();
        self.ring(|state| state.needed = Instant::now());
    }

    fn ring(&self, change: impl FnOnce(&mut State)) {
        let mut state = lock(&self.state);
        change(&mut state);
        state.rung = true;
        self.bell.notify_all();
    }

    /// What there is right now, up to date or not.
    pub fn still(&self) -> Option<Arc<Still>> {
        lock(&self.state).still.clone()
    }

    /// The number of the newest image, if the still is up to date.
    pub fn image(&self) -> Option<u64> {
        let state = lock(&self.state);
        state.current.then_some(state.images)
    }

    /// The still, once it shows this part of the screen as it is now.
    pub fn current(self: &Arc<Monitor>, want: RECT, until: Instant, stop: Option<&Stop>) -> Result<Arc<Still>, Trouble> {
        self.revive();
        let mut state = lock(&self.state);
        state.needed = Instant::now();
        if !state.current {
            state.want = if state.asked == state.answered { want } else { bounds(&[state.want, want]) };
            state.asked += 1;
            state.askers += 1;
            state.rung = true;
            self.bell.notify_all();
            let ticket = state.asked;
            let is_stopped = || stop.is_some_and(Stop::is_cancelled);
            while state.answered < ticket && !state.gone && Instant::now() < until && !is_stopped() {
                let left = until.saturating_duration_since(Instant::now());
                state = wait(&self.news, state, if stop.is_some() { left.min(GLANCE) } else { left });
            }
            state.askers -= 1;
            if state.answered < ticket && !state.gone && state.trouble.is_none() {
                return Err(Trouble::Other("the screen does not answer".into()));
            }
        }
        match (&state.trouble, &state.still) {
            (None, Some(still)) => Ok(still.clone()),
            (Some(trouble), _) => Err(trouble.clone()),
            (None, None) => Err(Trouble::Moved),
        }
    }

    /// Starts noticing whether the screen keeps still, until the result is dropped.
    pub fn watch(self: &Arc<Monitor>, quiet: Duration) -> Watch {
        self.revive();
        let now = Instant::now();
        self.ring(|state| {
            state.needed = now;
            state.watchers.push(Wish { begun: now, quiet });
            if state.watchers.len() == 1 {
                state.judge.begin(now);
                state.quiet_since = state.current.then_some(now);
            }
            if !state.current {
                state.asked += 1;
                state.want = whole(self.area.w, self.area.h);
            }
        });
        Watch { monitor: self.clone(), wish: Wish { begun: now, quiet }, known: now }
    }
}

/// Somebody waiting for a screen to keep still.
pub(crate) struct Watch {
    pub monitor: Arc<Monitor>,
    wish: Wish,
    /// What was known when somebody last asked.
    known: Instant,
}

impl Watch {
    /// For how long nothing worth waiting for has happened, as far as we know for sure. `None`
    /// while the screen is still being opened.
    pub fn quiet_for(&mut self) -> Result<Option<Duration>, Trouble> {
        let state = lock(&self.monitor.state);
        self.known = state.known;
        match &state.trouble {
            Some(trouble) if !trouble.passes() => Err(trouble.clone()),
            _ if state.gone => Err(Trouble::Moved),
            _ => Ok(state.quiet_since.map(|since| state.known.saturating_duration_since(since.max(self.wish.begun)))),
        }
    }

    /// Waits for news since the last question, at most this long.
    pub fn wait(&self, limit: Duration) {
        let state = lock(&self.monitor.state);
        if state.known == self.known {
            drop(wait(&self.monitor.news, state, limit));
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let mut state = lock(&self.monitor.state);
        let mine = |w: &Wish| (w.begun, w.quiet) == (self.wish.begun, self.wish.quiet);
        if let Some(n) = state.watchers.iter().position(mine) {
            state.watchers.swap_remove(n);
        }
        if state.watchers.is_empty() {
            state.judge.end(Instant::now(), self.wish.quiet);
            state.quiet_since = None;
        }
    }
}

/// What the thread should do next.
#[derive(Debug, PartialEq)]
enum Step {
    Quit,
    /// Give everything back and wait until somebody rings.
    Sleep,
    Open,
    /// Leave the screen alone for so long, unless somebody rings.
    Pause(Duration),
    /// Wait for the screen to change, at most this long.
    Look(Duration),
}

/// All that this depends on.
#[derive(Clone, Copy)]
struct Facts {
    quit: bool,
    /// Somebody waits for an answer.
    asked: bool,
    /// They started waiting after the last failure, so they deserve a new try.
    asked_anew: bool,
    /// There is a backdrop, or somebody is waiting for something.
    live: bool,
    /// How long to stay awake without being needed.
    linger: Duration,
    open: bool,
    /// When a new try makes sense after a failure.
    retry: Duration,
    /// How long the port has been open.
    opened: Duration,
    /// The port cannot tell when something changes.
    copying: bool,
    /// How long the port needs to tell everything that changed while nobody listened.
    catch_up: Duration,
    /// No change was missed since the last image.
    following: bool,
    bored: bool,
    /// A backdrop still waits for its paint.
    owed: bool,
    /// Until then nothing may happen, for somebody to hear that the screen is still.
    wish: Option<Duration>,
    /// Time since the last look.
    since: Duration,
}

fn plan(f: Facts) -> Step {
    if f.quit {
        return Step::Quit;
    }
    if !f.asked && !f.live && f.linger.is_zero() {
        return Step::Sleep;
    }
    if !f.open {
        return if f.asked_anew || f.retry.is_zero() { Step::Open } else { Step::Pause(f.retry) };
    }
    if f.copying {
        return plan_copying(f);
    }
    if f.asked && !f.following {
        return Step::Look(f.catch_up);
    }
    if f.bored && !f.live {
        return Step::Pause(f.linger);
    }
    let pace = if f.bored { NOW_AND_THEN } else { PACE };
    if f.since < pace {
        return Step::Pause(pace - f.since);
    }
    Step::Look(match f.following {
        false => f.catch_up,
        true if f.owed => SOON,
        // A bit longer, so that it is certain afterwards.
        true => f.wish.map_or(LONG, |wish| wish + Duration::from_millis(1)).min(LONG),
    })
}

fn plan_copying(f: Facts) -> Step {
    if f.opened >= CONTENT {
        Step::Open
    } else if f.asked || f.live && f.since >= POLL {
        Step::Look(Duration::ZERO)
    } else {
        Step::Pause(if f.live { POLL - f.since } else { f.linger })
    }
}

/// How long to wait before the next try, after so many failures in a row.
fn patience(failures: u32) -> Duration {
    match failures {
        0 | 1 => Duration::ZERO,
        n => Duration::from_millis(100 << (n - 2).min(4)).min(Duration::from_secs(1)),
    }
}

/// The thread's own things. Everybody else only sees the [`Monitor`].
struct Worker {
    desk: Weak<Desk>,
    me: Arc<Monitor>,
    port: Box<dyn Port>,
    keeper: Option<Keeper>,
    open: bool,
    opened: Instant,
    failures: u32,
    failed: Instant,
    /// The last question that was tried for.
    tried: u64,
    following: bool,
    /// Images in a row that nobody needed.
    boring: u32,
    looked: Instant,
}

fn work(desk: Weak<Desk>, me: Arc<Monitor>) {
    /// Nobody may wait for a thread that ended, for whatever reason.
    struct Farewell(Arc<Monitor>);
    impl Drop for Farewell {
        fn drop(&mut self) {
            let mut state = lock(&self.0.state);
            (state.gone, state.current, state.still) = (true, false, None);
            self.0.news.notify_all();
        }
    }
    let _farewell = Farewell(me.clone());
    let _real = RealPixels::on();
    // It does little, but late news is bad news: a look that does not know of the newest image yet
    // would show an old one.
    let _hurry = Hurry::up();
    let Some(port) = desk.upgrade().map(|d| d.world.port(&me.place())) else { return };
    let now = Instant::now();
    let mut worker = Worker {
        desk,
        me,
        port,
        keeper: None,
        open: false,
        opened: now,
        failures: 0,
        failed: now,
        tried: 0,
        following: false,
        boring: 0,
        looked: now,
    };
    while worker.step().is_some() {}
}

impl Worker {
    fn step(&mut self) -> Option<()> {
        match plan(self.facts()?) {
            Step::Quit => return None,
            Step::Sleep => self.sleep(),
            Step::Open => self.open()?,
            Step::Pause(limit) => self.pause(limit),
            Step::Look(limit) => self.look(limit)?,
        }
        Some(())
    }

    /// `None` when nobody uses the eyes any more.
    fn facts(&mut self) -> Option<Facts> {
        let desk = self.desk.upgrade()?;
        let panes = desk.panes_on(&self.me);
        let since = self.looked.elapsed();
        self.following &= since <= AWAY;
        let mut state = lock(&self.me.state);
        let live = !panes.is_empty() || !state.watchers.is_empty() || state.askers > 0;
        if live {
            state.needed = Instant::now();
        }
        Some(Facts {
            quit: state.quit,
            asked: state.asked > state.answered,
            asked_anew: state.asked > self.tried.max(state.answered),
            live,
            linger: desk.options.linger.saturating_sub(state.needed.elapsed()),
            open: self.open,
            retry: patience(self.failures).saturating_sub(self.failed.elapsed()),
            opened: self.opened.elapsed(),
            copying: self.port.copying().is_some(),
            catch_up: self.port.catch_up(),
            following: self.following,
            bored: self.boring >= BORED,
            owed: panes.iter().any(|p| p.is_owed()),
            wish: state.next_wish().map(|due| due.saturating_duration_since(Instant::now())),
            since,
        })
    }

    fn sleep(&mut self) {
        self.shut();
        self.keeper = None;
        let mut state = lock(&self.me.state);
        let still = state.still.take();
        state.trouble = None;
        state.way = Way::Asleep;
        drop(state);
        if let (Some(still), Some(desk)) = (still, self.desk.upgrade()) {
            let luid = still.luid;
            drop(still);
            desk.rest(luid);
        }
        self.wait_for_bell(FOREVER);
    }

    fn shut(&mut self) {
        self.not_listening();
        self.port.close();
        (self.open, self.following, self.boring) = (false, false, 0);
    }

    /// From now on, whoever needs the newest image has to ask for it.
    fn not_listening(&self) {
        lock(&self.me.state).current = false;
    }

    fn pause(&self, limit: Duration) {
        if limit <= PACE {
            // Waiting for a bell can take a tick of the clock too long, which is too much here.
            thread::sleep(limit);
        } else {
            self.not_listening();
            self.wait_for_bell(limit);
        }
    }

    fn wait_for_bell(&self, limit: Duration) {
        let end = Instant::now() + limit;
        let mut state = lock(&self.me.state);
        while !state.rung && Instant::now() < end {
            state = wait(&self.me.bell, state, end.saturating_duration_since(Instant::now()));
        }
        state.rung = false;
    }

    fn open(&mut self) -> Option<()> {
        self.tried = lock(&self.me.state).asked;
        self.shut();
        match self.port.open() {
            Ok(()) => {
                (self.open, self.opened) = (true, Instant::now());
                let way = self.port.copying().map_or(Way::Duplication, |why| Way::Copying(why.into()));
                lock(&self.me.state).way = way;
                if let Some(card) = self.port.card() {
                    self.desk.upgrade()?.prepare(card.luid);
                }
            }
            Err(trouble) => self.fail(&self.desk.upgrade()?, trouble),
        }
        Some(())
    }

    fn look(&mut self, limit: Duration) -> Option<()> {
        let (ticket, want) = self.listen();
        let start = Instant::now();
        let fresh = self.port.next(limit, &want);
        self.looked = Instant::now();
        // This thread may have to wait in line before it can go on, and does not know what happens
        // meanwhile. So only the time that Windows watched for us counts.
        let known = if matches!(fresh, Ok(None)) { self.looked.min(start + limit) } else { start };
        if !matches!(fresh, Ok(None)) {
            // Taking in a new image can take long on a busy PC, and until then the still is old.
            self.not_listening();
        }
        let desk = self.desk.upgrade()?;
        match fresh.and_then(|fresh| self.use_image(&desk, fresh, &want)) {
            Ok(painted) => {
                self.answer(ticket, known);
                painted.iter().for_each(|pane| pane.tell());
            }
            Err(trouble) => self.fail(&desk, trouble),
        }
        Some(())
    }

    /// Tells everybody whether the still can be trusted from here on. Returns the last question
    /// that the next image will answer, and which parts of the screen are wanted.
    fn listen(&self) -> (u64, Vec<RECT>) {
        let area = self.me.area;
        let panes = self.desk.upgrade().map(|d| d.panes_on(&self.me)).unwrap_or_default();
        let mut want: Vec<RECT> = panes.iter().map(|p| p.seen(area)).collect();
        let mut state = lock(&self.me.state);
        state.current = self.following;
        if self.following && state.answered < state.asked {
            state.answered = state.asked;
            self.me.news.notify_all();
        }
        if state.asked > state.answered {
            want.push(clip(&state.want, area.w, area.h));
        }
        want.retain(|w| !empty(w));
        if !state.watchers.is_empty() || state.still.is_none() || want.is_empty() {
            want = vec![whole(area.w, area.h)];
        }
        (state.asked, want)
    }

    /// Brings the still and the backdrops up to date. Returns the backdrops with new pixels.
    fn use_image(&mut self, desk: &Desk, fresh: Option<Fresh>, want: &[RECT]) -> Result<Vec<Arc<Pane>>, Trouble> {
        let mut panes = desk.panes_on(&self.me);
        match fresh {
            Some(fresh) => self.take_in(desk, &fresh, &panes)?,
            None => self.boring = 0,
        }
        let Some(still) = self.me.still() else { return Ok(Vec::new()) };
        self.following = self.port.copying().is_none();
        panes.retain(|p| p.is_owed());
        if !self.following {
            // Only what was asked for has been copied. A backdrop that came later has to wait.
            panes.retain(|p| {
                let seen = p.seen(self.me.area);
                want.iter().any(|w| overlap(w, &seen) == seen)
            });
        }
        let mut painted = Vec::new();
        for pane in panes {
            if desk.paint(&pane, &still, &self.me, SOON).or_else(|_| desk.renew(&pane).map(|()| false))? {
                painted.push(pane);
            }
        }
        Ok(painted)
    }

    fn take_in(&mut self, desk: &Desk, fresh: &Fresh, panes: &[Arc<Pane>]) -> Result<(), Trouble> {
        let (w, h) = (self.me.area.w, self.me.area.h);
        let card = self.port.card().ok_or(Trouble::Lost)?;
        // Nothing made on another device is of any use here.
        let old = self.me.still().filter(|s| s.card == card.id);
        let seen: Vec<RECT> = panes.iter().map(|p| p.seen(self.me.area)).collect();
        let watched = !lock(&self.me.state).watchers.is_empty();
        // Comparing takes time, so only what somebody wants to know gets compared.
        let exact: Vec<RECT> = match &old {
            None => Vec::new(),
            Some(_) if watched => fresh.parts.clone(),
            Some(_) => fresh.parts.iter().flat_map(|p| seen.iter().map(|s| overlap(p, s))).collect(),
        };
        let still = match &old {
            Some(still) => still.clone(),
            None => Arc::new(Still::new(card, w, h)?),
        };
        let keeper = match self.keeper.take().filter(|k| k.card == card.id) {
            Some(keeper) => keeper,
            None => Keeper::new(card, w, h)?,
        };
        let changed = self.keeper.insert(keeper).take_in(card, &still, fresh, &exact)?;
        let mut needed = watched;
        for (pane, seen) in panes.iter().zip(&seen) {
            if old.is_none() || changed.iter().any(|c| touch(c, seen)) {
                pane.owe();
                needed = true;
            }
        }
        let asked = self.publish(desk, still, changed);
        self.boring = if needed || asked { 0 } else { self.boring + 1 };
        Ok(())
    }

    /// Shows everybody the new still. True if somebody was waiting for it.
    fn publish(&self, desk: &Desk, still: Arc<Still>, mut changed: Vec<RECT>) -> bool {
        let area = self.me.area;
        drop_ignored(&mut changed, &desk.ignored(area));
        let front = || desk.world.front().map(|f| clip(&crate::screens::rect_on(area, f), area.w, area.h));
        let now = Instant::now();
        let mut state = lock(&self.me.state);
        state.still = Some(still);
        state.images += 1;
        if !state.watchers.is_empty() && state.quiet_since.is_some() && state.judge.matters(&changed, now, &front) {
            state.quiet_since = Some(now);
        }
        state.asked > state.answered
    }

    fn answer(&mut self, ticket: u64, known: Instant) {
        self.failures = 0;
        let mut state = lock(&self.me.state);
        state.answered = ticket;
        state.known = known;
        state.trouble = None;
        if !state.watchers.is_empty() && state.quiet_since.is_none() {
            // From here on no change is missed any more.
            state.quiet_since = Some(Instant::now());
        }
        self.me.news.notify_all();
    }

    fn fail(&mut self, desk: &Arc<Desk>, trouble: Trouble) {
        self.shut();
        self.failures += 1;
        self.failed = Instant::now();
        if trouble == Trouble::Device {
            lock(&self.me.state).still = None;
        }
        if trouble == Trouble::Moved {
            // This may well be the end of this very thread's screen.
            desk.refresh();
        }
        let mut state = lock(&self.me.state);
        if !trouble.passes() {
            state.answered = self.tried.max(state.answered);
            state.way = Way::Blind(trouble.to_string());
        }
        state.trouble = Some(trouble);
        self.me.news.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// An open screen that nobody needs right now.
    fn calm() -> Facts {
        Facts {
            quit: false,
            asked: false,
            asked_anew: false,
            live: false,
            linger: 4000 * MS,
            open: true,
            retry: Duration::ZERO,
            opened: 100 * MS,
            copying: false,
            catch_up: 28 * MS,
            following: true,
            bored: false,
            owed: false,
            wish: None,
            since: 20 * MS,
        }
    }

    #[test]
    fn sleeps_as_soon_as_nobody_needs_it() {
        let over = Facts { linger: Duration::ZERO, ..calm() };
        assert_eq!(plan(over), Step::Sleep);
        assert_eq!(plan(Facts { open: false, retry: 100 * MS, ..over }), Step::Sleep, "also when it is broken");
        assert_eq!(plan(Facts { live: true, ..over }), Step::Look(LONG));
        assert_eq!(plan(Facts { asked: true, following: false, ..over }), Step::Look(28 * MS));
        assert_eq!(plan(Facts { quit: true, ..calm() }), Step::Quit);
    }

    #[test]
    fn a_busy_screen_is_looked_at_only_as_often_as_useful() {
        assert_eq!(plan(Facts { since: 5 * MS, ..calm() }), Step::Pause(PACE - 5 * MS));
        assert_eq!(plan(Facts { bored: true, ..calm() }), Step::Pause(4000 * MS), "nobody would see it");
        assert_eq!(plan(Facts { bored: true, live: true, ..calm() }), Step::Pause(NOW_AND_THEN - 20 * MS));
        assert_eq!(plan(Facts { owed: true, ..calm() }), Step::Look(SOON));
    }

    #[test]
    fn who_waits_for_a_still_screen_hears_it_in_time() {
        assert_eq!(plan(Facts { wish: Some(40 * MS), ..calm() }), Step::Look(41 * MS));
        assert_eq!(plan(Facts { wish: Some(900 * MS), ..calm() }), Step::Look(LONG));
    }

    #[test]
    fn broken_screens_are_tried_again_but_not_all_the_time() {
        let broken = Facts { open: false, retry: 300 * MS, live: true, ..calm() };
        assert_eq!(plan(broken), Step::Pause(300 * MS));
        assert_eq!(plan(Facts { asked_anew: true, ..broken }), Step::Open, "somebody new deserves a try");
        assert_eq!(plan(Facts { retry: Duration::ZERO, ..broken }), Step::Open);
        let waits: Vec<u128> = (0..9).map(|n| patience(n).as_millis()).collect();
        assert_eq!(waits, [0, 0, 100, 200, 400, 800, 1000, 1000, 1000]);
    }

    #[test]
    fn screens_that_cannot_tell_are_asked_now_and_then() {
        let copying = Facts { copying: true, following: false, ..calm() };
        assert_eq!(plan(copying), Step::Pause(4000 * MS));
        assert_eq!(plan(Facts { asked: true, ..copying }), Step::Look(Duration::ZERO));
        assert_eq!(plan(Facts { live: true, ..copying }), Step::Pause(POLL - 20 * MS));
        assert_eq!(plan(Facts { live: true, since: POLL, ..copying }), Step::Look(Duration::ZERO));
        assert_eq!(plan(Facts { opened: CONTENT, ..copying }), Step::Open, "maybe the fast way works now");
    }
}
