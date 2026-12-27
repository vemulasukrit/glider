//! All screens together: who shows what, and everything that needs more than one of them.

use std::io;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use glider_core::{Area, Look, LookAt, Picture, Point, Screen, Stop};
use windows::Win32::Foundation::RECT;

use crate::backdrop::{Changed, Pane};
use crate::card::{Card, LARGEST};
use crate::lab::{Canvas, Lab, Shot};
use crate::crew;
use crate::crop::{Crop, crops, shorten};
use crate::hurry::Hurry;
use crate::lock::{GLANCE, Lock, Patience, lock};
use crate::memory::{Change, Memory, Novelty};
use crate::monitor::{Monitor, Watch};
use crate::picture::{Paper, Share, fit, shares};
use crate::port::{Port, Trouble};
use crate::screens::{Place, rect_on};
use crate::still::{Still, drop_ignored};
use crate::{EyesOptions, LookTime, Sight};

/// Longer than this nobody waits for a picture. Waking up takes about 20 ms, but on a very busy PC
/// the first time can take a second. A graphics driver that hangs is restarted by Windows after two.
const PICTURE: Duration = Duration::from_millis(4000);
/// The interface must not stutter just because a picture is being made.
const TOUCH: Duration = Duration::from_millis(6);
/// It can take this long until something that happened is also visible to us.
const VISIBLE: Duration = Duration::from_millis(20);
/// While screens are plugged in, turned or woken up, Windows sometimes says for a moment that there
/// are none. Only after this long it is believed.
const NO_SCREENS: Duration = Duration::from_secs(5);

/// What the eyes need to know from Windows. Tests bring a world of their own.
pub(crate) trait World: Send + Sync {
    /// All screens, the main one first.
    fn places(&self) -> Vec<Place>;
    fn port(&self, place: &Place) -> Box<dyn Port>;
    /// The visible part of the front window.
    fn front(&self) -> Option<Area>;
    fn pointer(&self) -> Option<Point>;
    /// The graphics card that programs draw on if they don't choose one.
    fn home(&self) -> Result<i64>;
    /// A new device on this graphics card.
    fn card(&self, luid: i64) -> Result<Card>;
    /// Starts the thread of a screen. Fails when the PC is out of memory.
    fn thread(&self, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        thread::Builder::new().name("glider eyes".into()).spawn(work).map(|_| ())
    }
}

pub(crate) type PrivateAreas = Arc<dyn Fn() -> Vec<Area> + Send + Sync>;

/// A lab, and the graphics card it is on.
type Bench = (i64, Arc<Lock<Lab>>);

/// A shot, and the graphics card it is on.
type Frozen = (i64, Shot);

/// Everything a look asked for at one moment.
struct Frame<'a> {
    stop: Option<&'a Stop>,
    covers: Area,
    /// Of a picture of all of it.
    size: (i32, i32),
    parts: Vec<Part>,
}

impl<'a> Frame<'a> {
    /// For everything that this look has to wait for.
    fn patience(&self) -> Patience<'a> {
        Patience { limit: PICTURE, stop: self.stop }
    }
}

/// What one screen adds to a frame.
struct Part {
    /// The part of the desktop.
    area: Area,
    scale: f32,
    /// The graphics card the shot is on.
    luid: i64,
    shot: Shot,
}

pub(crate) struct Desk {
    pub world: Box<dyn World>,
    pub options: EyesOptions,
    monitors: Mutex<Vec<Arc<Monitor>>>,
    /// Since when Windows says that there are no screens, while we still have some.
    dark: Mutex<Option<Instant>>,
    panes: Mutex<Vec<Arc<Pane>>>,
    labs: Mutex<Vec<Bench>>,
    private: Mutex<Option<PrivateAreas>>,
    /// What `private` said the last time, and since when it has been saying that. `None` is for ever.
    known_private: Mutex<(Vec<Area>, Option<Instant>)>,
    ignore: Mutex<Vec<Area>>,
    listeners: Mutex<Vec<Changed>>,
}

impl Desk {
    pub fn start(world: Box<dyn World>, options: EyesOptions) -> Arc<Desk> {
        let desk = Arc::new(Desk {
            world,
            options,
            monitors: Mutex::default(),
            dark: Mutex::default(),
            panes: Mutex::default(),
            labs: Mutex::default(),
            private: Mutex::default(),
            known_private: Mutex::default(),
            ignore: Mutex::default(),
            listeners: Mutex::default(),
        });
        desk.refresh();
        desk
    }

    fn monitors(&self) -> Vec<Arc<Monitor>> {
        lock(&self.monitors).clone()
    }

    pub fn screens(&self) -> Vec<Screen> {
        self.monitors().iter().map(|m| m.place().screen).collect()
    }

    pub fn sights(&self) -> Vec<Sight> {
        self.monitors().iter().map(|m| Sight { screen: m.place().screen, way: m.way() }).collect()
    }

    pub fn on_screens_changed(&self, tell: Changed) {
        lock(&self.listeners).push(tell);
    }

    pub fn set_private(&self, areas: PrivateAreas) {
        *lock(&self.private) = Some(areas);
    }

    pub fn set_ignore(&self, areas: Vec<Area>) {
        *lock(&self.ignore) = areas.into_iter().map(sane).collect();
    }

    /// The areas whose changes don't count, seen from one screen.
    pub fn ignored(&self, screen: Area) -> Vec<RECT> {
        lock(&self.ignore).iter().map(|a| rect_on(screen, *a)).collect()
    }

    /// Looks up which screens there are, and tells everybody if that changed. True if Windows gave
    /// an answer that is not to be believed yet, and has to be asked again soon.
    pub fn refresh(self: &Arc<Desk>) -> bool {
        let mut monitors = lock(&self.monitors);
        let places = self.world.places();
        if self.is_only_a_moment(places.is_empty() && !monitors.is_empty()) {
            return true;
        }
        let known: Vec<Place> = monitors.iter().map(|m| m.place()).collect();
        if places == known {
            return false;
        }
        let old = std::mem::take(&mut *monitors);
        for place in places {
            match old.iter().find(|m| m.place().same_pixels(&place)) {
                Some(same) => {
                    same.update(place);
                    monitors.push(same.clone());
                }
                None => monitors.push(Monitor::start(self, place)),
            }
        }
        old.iter().filter(|o| !monitors.iter().any(|m| Arc::ptr_eq(o, m))).for_each(|gone| gone.quit());
        monitors.iter().for_each(|m| m.wake());
        drop(monitors);
        let listeners = lock(&self.listeners).clone();
        listeners.iter().for_each(|tell| tell());
        false
    }

    /// Whether the screens that have just vanished will probably be back at once.
    fn is_only_a_moment(&self, vanished: bool) -> bool {
        let mut dark = lock(&self.dark);
        if !vanished {
            *dark = None;
            return false;
        }
        if dark.get_or_insert_with(Instant::now).elapsed() < NO_SCREENS {
            return true;
        }
        *dark = None;
        false
    }

    /// Windows says right now that there are no screens. Whatever can be read from one is made up.
    fn is_dark(self: &Arc<Desk>) -> bool {
        let was_dark = lock(&self.dark).is_some();
        was_dark && self.refresh()
    }

    #[cfg(test)]
    pub fn been_dark_for(&self, time: Duration) {
        let mut dark = lock(&self.dark);
        *dark = dark.and_then(|since| since.checked_sub(time));
    }

    /// The screen that shows most of this area, or else the nearest one.
    fn seat<'a>(&self, area: Area, monitors: &'a [Arc<Monitor>]) -> Option<&'a Arc<Monitor>> {
        let screens: Vec<Area> = monitors.iter().map(|m| m.area).collect();
        monitors.get(nearest(area, &screens)?)
    }

    /// The screen the user is working on.
    fn front_monitor(&self) -> Option<Arc<Monitor>> {
        let monitors = self.monitors();
        let front = self.world.front().filter(|f| monitors.iter().any(|m| !m.area.intersect(*f).is_empty()));
        let pointer = || self.world.pointer().map(|p| Area::new(p.x, p.y, 1, 1));
        let at = front.or_else(pointer).unwrap_or_default();
        self.seat(at, &monitors).cloned()
    }

    pub fn get_ready(&self) {
        if let Some(monitor) = self.front_monitor() {
            monitor.need();
        }
    }

    // Backdrops

    pub fn add_pane(self: &Arc<Desk>, area: Area, changed: Changed) -> Result<Arc<Pane>> {
        let area = sane(area);
        let largest = LARGEST as i32;
        ensure!(!area.is_empty() && area.w <= largest && area.h <= largest, "a backdrop cannot be {} by {}", area.w, area.h);
        let canvas = self.canvas(area.w as u32, area.h as u32)?;
        let pane = Arc::new(Pane::new(area, changed, canvas));
        lock(&self.panes).push(pane.clone());
        self.refill(&pane);
        Ok(pane)
    }

    pub fn forget(&self, pane: &Arc<Pane>) {
        lock(&self.panes).retain(|p| !Arc::ptr_eq(p, pane));
    }

    /// The backdrops this screen has to serve.
    pub fn panes_on(&self, monitor: &Arc<Monitor>) -> Vec<Arc<Pane>> {
        let panes: Vec<Arc<Pane>> = lock(&self.panes).iter().filter(|p| !p.is_paused()).cloned().collect();
        if panes.is_empty() {
            return panes;
        }
        let monitors = self.monitors();
        panes
            .into_iter()
            .filter(|p| self.seat(p.area(), &monitors).is_some_and(|seat| Arc::ptr_eq(seat, monitor)))
            .collect()
    }

    /// Paints a backdrop from what we have, right now, and makes sure that newer pixels follow.
    pub fn refill(&self, pane: &Pane) {
        if pane.is_paused() {
            return;
        }
        let monitors = self.monitors();
        let Some(monitor) = self.seat(pane.area(), &monitors) else { return };
        let up_to_date = monitor.image().is_some();
        // On the move, slightly old pixels of the right place are better than any of the wrong one.
        // A backdrop that is not in use yet can wait for new ones.
        if (up_to_date || pane.shows().is_some())
            && let Some(still) = monitor.still()
        {
            // If this fails, the backdrop stays owed and the thread of the screen takes over.
            let _ = self.paint(pane, &still, monitor, TOUCH);
        }
        if pane.is_owed() || !up_to_date {
            monitor.wake();
        }
    }

    /// Where a backdrop is, if this screen is still the one that has to serve it.
    fn area_on(&self, monitor: &Arc<Monitor>, pane: &Pane) -> Option<Area> {
        let area = pane.area();
        self.seat(area, &self.monitors()).is_some_and(|seat| Arc::ptr_eq(seat, monitor)).then_some(area)
    }

    /// Paints a backdrop from what we have of this screen. False if something it needs is busy, or
    /// if it has moved to another screen.
    pub fn paint(&self, pane: &Pane, still: &Arc<Still>, monitor: &Arc<Monitor>, patience: Duration) -> Result<bool> {
        let canvas = pane.canvas();
        if still.luid != canvas.luid {
            return self.paint_across(pane, still, monitor, patience);
        }
        let painted = self.with_lab(still.luid, patience, |lab| {
            // Only read now. Whoever moves the backdrop meanwhile waits for the lab and paints after us,
            // so the last one always paints the newest place.
            let Some(area) = self.area_on(monitor, pane) else { return Ok(false) };
            let done = lab.paint(still, area.x - monitor.area.x, area.y - monitor.area.y, &canvas, patience)?;
            if done {
                pane.painted(area);
            }
            Ok(done)
        })?;
        Ok(painted == Some(true))
    }

    /// The same when the screen is plugged into another graphics card than the interface draws on.
    fn paint_across(&self, pane: &Pane, still: &Arc<Still>, monitor: &Arc<Monitor>, patience: Duration) -> Result<bool> {
        let Some(area) = self.area_on(monitor, pane) else { return Ok(false) };
        let (x, y, size) = (area.x - monitor.area.x, area.y - monitor.area.y, (pane.w, pane.h));
        let tray = self.with_lab(still.luid, patience, |lab| lab.cut(still, x, y, size, patience))?;
        let Some(tray) = tray.flatten() else { return Ok(false) };
        if !tray.wait(PICTURE) {
            return Ok(false);
        }
        let mut pixels = Vec::with_capacity(size.0 as usize * size.1 as usize * 4);
        self.with_lab(still.luid, PICTURE, |lab| {
            lab.read(tray, size.0 as i32, size.1 as i32, |_, row| pixels.extend_from_slice(row))
        })?;
        let canvas = pane.canvas();
        let filled = self.with_lab(canvas.luid, patience, |lab| {
            // It may have been moved and painted meanwhile.
            let done = pane.area() == area && lab.fill(&canvas, &pixels, patience)?;
            if done {
                pane.painted(area);
            }
            Ok(done)
        })?;
        Ok(filled == Some(true))
    }

    /// Gives a backdrop a new texture, after the old one was lost with its device.
    pub fn renew(&self, pane: &Pane) -> Result<()> {
        pane.renew(self.canvas(pane.w, pane.h)?);
        Ok(())
    }

    fn canvas(&self, w: u32, h: u32) -> Result<Canvas> {
        let home = match self.options.draws_on {
            Some(luid) => luid,
            None => self.world.home()?,
        };
        self.with_lab(home, PICTURE, |lab| lab.canvas(w, h))?.context("the graphics card is busy")
    }

    // The devices that make pictures

    /// Does everything slow on a graphics card before somebody waits for it.
    pub fn prepare(&self, luid: i64) {
        // If this fails, whoever needs the lab tries again and gets to know why.
        let _ = self.with_lab(luid, PICTURE, Lab::warm_up);
        crew::get_ready();
    }

    fn lab(&self, luid: i64) -> Result<Arc<Lock<Lab>>> {
        let mut labs = lock(&self.labs);
        if let Some((_, lab)) = labs.iter().find(|(on, _)| *on == luid) {
            return Ok(lab.clone());
        }
        let lab = Arc::new(Lock::new(Lab::new(self.world.card(luid)?)?));
        labs.push((luid, lab.clone()));
        Ok(lab)
    }

    /// Works with the lab on a graphics card. `None` if it was busy for longer than `patience`.
    fn with_lab<'p, R>(&self, luid: i64, patience: impl Into<Patience<'p>>, work: impl FnOnce(&mut Lab) -> Result<R>) -> Result<Option<R>> {
        let lab = self.lab(luid)?;
        let Some(mut held) = lab.get(patience) else { return Ok(None) };
        let result = work(&mut held);
        if result.is_err() && !held.alive() {
            // The driver started over. The next one to need a lab gets a new one.
            lock(&self.labs).retain(|(_, l)| !Arc::ptr_eq(l, &lab));
            return Err(Trouble::Device.into());
        }
        result.map(Some)
    }

    #[cfg(test)]
    pub fn while_the_lab_is_taken(&self, work: impl FnOnce()) {
        let labs: Vec<_> = lock(&self.labs).iter().map(|(_, lab)| lab.clone()).collect();
        let _held: Vec<_> = labs.iter().map(|lab| lab.get(PICTURE).unwrap()).collect();
        work();
    }

    #[cfg(test)]
    pub fn lose_labs(&self) {
        lock(&self.labs).clear();
    }

    /// Frees memory on a graphics card that nobody needs for now.
    pub fn rest(&self, luid: i64) {
        let lab = lock(&self.labs).iter().find(|(on, _)| *on == luid).map(|(_, lab)| lab.clone());
        if let Some(mut held) = lab.as_ref().and_then(|l| l.get(TOUCH)) {
            held.rest();
        }
    }

    // Pictures

    pub fn look(self: &Arc<Desk>, ask: &Look, stop: Option<&Stop>) -> Result<(Picture, LookTime)> {
        let _hurry = Hurry::up();
        twice(stop, |until| {
            let start = Instant::now();
            let frame = self.frame(ask, until, stop)?;
            let wait = start.elapsed();
            let (mut pictures, time) = self.develop(&frame, &[(frame.covers, frame.size)], ask.sharp)?;
            self.put_away(frame);
            Ok((pictures.pop().context("there is no picture")?, LookTime { wait, ..time }))
        })
    }

    /// Shows only what `memory` does not know yet.
    pub fn look_again(self: &Arc<Desk>, ask: &Look, memory: &mut Memory, stop: Option<&Stop>) -> Result<Change> {
        let _hurry = Hurry::up();
        twice(stop, |until| {
            let start = Instant::now();
            let frame = self.frame(ask, until, stop)?;
            let known = memory.knows(frame.covers, frame.parts.iter().map(|p| (p.area, &p.shot)));
            let wait = start.elapsed();
            let change = if known { self.show_news(ask, &frame, memory) } else { self.show_all(ask, &frame, memory) }?;
            self.put_away(frame);
            Ok(Change { time: LookTime { wait, ..change.time }, ..change })
        })
    }

    fn show_all(&self, ask: &Look, frame: &Frame, memory: &mut Memory) -> Result<Change, Trouble> {
        let seen = |p: &Part| self.lab_now(p.luid, frame.patience(), |lab| lab.remember(p.area, &p.shot));
        let seen = frame.parts.iter().map(seen).collect::<Result<Vec<_>, _>>()?;
        let (pictures, time) = self.develop(frame, &[(frame.covers, frame.size)], ask.sharp)?;
        // Only what really gets shown may be remembered, so this comes last.
        memory.begin(frame.covers, seen);
        Ok(Change { areas: vec![frame.covers], pictures, whole: true, time })
    }

    fn show_news(&self, ask: &Look, frame: &Frame, memory: &mut Memory) -> Result<Change, Trouble> {
        let start = Instant::now();
        let (areas, carets) = self.news(frame, memory)?;
        let compared = start.elapsed();
        let small = crops(&areas, frame.covers, frame.size, (ask.max_w.min(LARGEST), ask.max_h.min(LARGEST)));
        let whole = small.is_none();
        let wanted = small.unwrap_or_else(|| vec![(frame.covers, frame.size)]);
        let (pictures, time) = self.develop(frame, &wanted, ask.sharp)?;
        if self.learn(frame, memory, &wanted).is_ok() {
            memory.expect_carets(carets);
        } else {
            // These pictures are fine, but nobody knows any more what was seen. Next time all of it is
            // shown again.
            memory.forget();
        }
        Ok(Change { areas, pictures, whole, time: LookTime { draw: compared + time.draw, ..time } })
    }

    /// Remembers that these parts of a frame were shown.
    fn learn(&self, frame: &Frame, memory: &Memory, shown: &[Crop]) -> Result<(), Trouble> {
        for (part, seen) in frame.parts.iter().zip(memory.screens()) {
            self.lab_now(part.luid, frame.patience(), |lab| {
                lab.same_device(part.shot.card)?;
                shown.iter().for_each(|(area, _)| seen.add(lab.card(), &part.shot, *area));
                Ok(())
            })?;
        }
        Ok(())
    }

    /// The parts of a frame that look different than the memory, and which of them are carets.
    fn news(&self, frame: &Frame, memory: &Memory) -> Result<(Vec<Area>, Vec<Area>), Trouble> {
        let parts = || frame.parts.iter().zip(memory.screens());
        for (part, seen) in parts() {
            self.lab_now(part.luid, frame.patience(), |lab| {
                lab.same_device(part.shot.card)?;
                seen.compare(lab.card(), &part.shot)
            })?;
        }
        let (mut areas, mut carets) = (Vec::new(), Vec::new());
        for (part, seen) in parts() {
            if !frame.patience().wait_until(|limit| seen.wait(limit)) {
                return Err(no_answer());
            }
            let mut different = self.lab_now(part.luid, frame.patience(), |lab| {
                lab.same_device(part.shot.card)?;
                seen.differences(lab.card())
            })?;
            drop_ignored(&mut different, &self.ignored(part.area));
            for area in seen.group(&different) {
                match memory.judge(area, part.scale) {
                    Novelty::Blinking => continue,
                    Novelty::Caret => carets.push(area),
                    Novelty::New => {}
                }
                areas.push(area);
            }
        }
        Ok((shorten(areas, frame.covers), carets))
    }

    /// Freezes everything that a look asks for, already without the private areas.
    fn frame<'a>(self: &Arc<Desk>, ask: &Look, until: Instant, stop: Option<&'a Stop>) -> Result<Frame<'a>, Trouble> {
        // The screens will be back in a moment, or be gone for good.
        while self.is_dark() {
            if Instant::now() >= until || stop.is_some_and(Stop::is_cancelled) {
                return Err(Trouble::Moved);
            }
            thread::sleep(GLANCE);
        }
        let monitors = self.monitors();
        let screens: Vec<Area> = monitors.iter().map(|m| m.area).collect();
        let covers = self.covers(ask.at, &screens)?;
        let size = fit(covers.w, covers.h, ask.max_w.min(LARGEST), ask.max_h.min(LARGEST));
        let shares = shares(covers, size, &screens);
        let (shots, black) = self.freeze(&shares, &monitors, until, stop)?;
        let patience = Patience { limit: PICTURE, stop };
        let mut parts = Vec::new();
        for (share, (luid, shot)) in shares.iter().zip(shots) {
            let screen = screens[share.screen];
            let area = Area::new(screen.x + share.from.left, screen.y + share.from.top, shot.w, shot.h);
            let black: Vec<RECT> = black.iter().map(|b| rect_on(area, *b)).collect();
            self.lab_now(luid, patience, |lab| lab.blacken(&shot, &black))?;
            parts.push(Part { area, scale: monitors[share.screen].place().screen.scale, luid, shot });
        }
        Ok(Frame { stop, covers, size, parts })
    }

    /// Makes pictures of parts of a frame, each at its own size.
    fn develop(&self, frame: &Frame, wanted: &[Crop], sharp: bool) -> Result<(Vec<Picture>, LookTime), Trouble> {
        let patience = frame.patience();
        let start = Instant::now();
        let areas: Vec<Area> = frame.parts.iter().map(|p| p.area).collect();
        let mut trays = Vec::new();
        for (n, (covers, size)) in wanted.iter().enumerate() {
            for share in shares(*covers, *size, &areas) {
                let part = &frame.parts[share.screen];
                let to = share.shrink.moved(share.from.left, share.from.top);
                trays.push((n, share, part.luid, self.lab_now(part.luid, patience, |lab| lab.develop(&part.shot, &to))?));
            }
        }
        if !trays.iter().all(|(.., tray)| patience.wait_until(|limit| tray.wait(limit))) {
            return Err(no_answer());
        }
        let drawn = Instant::now();

        let mut papers: Vec<Paper> = wanted.iter().map(|(_, (w, h))| Paper::new(*w, *h)).collect();
        for (n, share, luid, tray) in trays {
            let put = |y: usize, row: &[u8]| papers[n].put(share.x, share.y + y as i32, row);
            self.lab_now(luid, patience, |lab| lab.read(tray, share.shrink.w, share.shrink.h, put))?;
        }
        let read = Instant::now();
        if patience.is_over() {
            return Err(no_answer());
        }

        let finish = |(paper, (covers, _)): (Paper, &Crop)| paper.finish(*covers, sharp, self.options.quality);
        let pictures = papers.into_iter().zip(wanted).map(finish).collect::<Result<Vec<_>>>()?;
        let time = LookTime { draw: drawn - start, read: read - drawn, pack: read.elapsed(), ..LookTime::default() };
        Ok((pictures, time))
    }

    /// Lets the next look use the memory of this one.
    fn put_away(&self, frame: Frame) {
        for part in frame.parts {
            // If that is not possible right now, the next look gets new memory.
            let _ = self.with_lab(part.luid, Duration::ZERO, |lab| {
                lab.reuse(part.shot);
                Ok(())
            });
        }
    }

    /// Works with a lab, for somebody who cannot go on without.
    fn lab_now<R>(&self, luid: i64, patience: Patience, work: impl FnOnce(&mut Lab) -> Result<R>) -> Result<R, Trouble> {
        Ok(self.with_lab(luid, patience, work)?.context("the graphics card is busy")?)
    }

    /// The part of the desktop to show, without anything that is on no screen.
    fn covers(&self, at: LookAt, screens: &[Area]) -> Result<Area> {
        let front_screen = || self.front_monitor().map(|m| m.area).context("there is no screen");
        let wanted = match at {
            LookAt::Area(area) => sane(area),
            LookAt::Screen => front_screen()?,
            LookAt::Front => match self.world.front() {
                Some(front) if screens.iter().any(|s| !s.intersect(front).is_empty()) => front,
                _ => front_screen()?,
            },
        };
        let covers = screens.iter().fold(Area::default(), |all, s| all.union(s.intersect(wanted)));
        ensure!(!covers.is_empty(), "nothing of that area is on a screen");
        Ok(covers)
    }

    /// Freezes what the shares need, and finds out what has to be blacked out in it.
    ///
    /// Windows can move between asking for the private areas and freezing the picture. So the
    /// answer has to be the same before and after. If it keeps changing, all answers are used.
    fn freeze(&self, shares: &[Share], monitors: &[Arc<Monitor>], until: Instant, stop: Option<&Stop>) -> Result<(Vec<Frozen>, Vec<Area>), Trouble> {
        shares.iter().for_each(|s| monitors[s.screen].need());
        let images = || shares.iter().map(|s| monitors[s.screen].image()).collect::<Option<Vec<_>>>();
        let mut before = images();
        let mut black = self.private_areas().0;
        let mut tries = 0;
        loop {
            // What a new answer is about may not have reached the screen yet.
            let since = lock(&self.known_private).1;
            thread::sleep(since.map_or(Duration::ZERO, |since| VISIBLE.saturating_sub(since.elapsed())));
            let shots = self.shoot(shares, monitors, until, stop)?;
            let after = images();
            if after.is_some() && after == before {
                return Ok((shots, black)); // without a new image nothing can have moved
            }
            let (now, same) = self.private_areas();
            black.extend(now);
            tries += 1;
            if same || tries == 3 {
                return Ok((shots, black));
            }
            before = after;
        }
    }

    fn shoot(&self, shares: &[Share], monitors: &[Arc<Monitor>], until: Instant, stop: Option<&Stop>) -> Result<Vec<Frozen>, Trouble> {
        let patience = Patience { limit: PICTURE, stop };
        let shoot = |share: &Share| {
            let still = monitors[share.screen].current(share.from, until, stop)?;
            let shot = self.with_lab(still.luid, patience, |lab| lab.shoot(&still, share.from, patience))?;
            Ok((still.luid, shot.flatten().context("the graphics card is busy")?))
        };
        shares.iter().map(shoot).collect()
    }

    /// The private areas, and whether they are the same as the last time.
    fn private_areas(&self) -> (Vec<Area>, bool) {
        let ask = lock(&self.private).clone();
        let areas: Vec<Area> = ask.map_or_else(Vec::new, |ask| ask().into_iter().map(sane).collect());
        let mut known = lock(&self.known_private);
        let same = known.0 == areas;
        if !same {
            *known = (areas.clone(), Some(Instant::now()));
        }
        (areas, same)
    }

    // Waiting

    pub fn settle(self: &Arc<Desk>, quiet: Duration, max: Duration, stop: Option<&Stop>) -> bool {
        /// Often enough to notice a stop, or a front window on another screen.
        const GLANCE: Duration = Duration::from_millis(30);
        let end = Instant::now() + max;
        let mut watch: Option<Watch> = None;
        loop {
            if self.is_dark() {
                // The screens are away for a moment. What was seen before says nothing about after.
                watch = None;
                if Instant::now() >= end || stop.is_some_and(Stop::is_cancelled) {
                    return false;
                }
                sleep_or_stop(GLANCE.min(end.saturating_duration_since(Instant::now())), stop);
                continue;
            }
            let Some(monitor) = self.front_monitor() else { return false };
            let watch = match &mut watch {
                Some(watch) if Arc::ptr_eq(&watch.monitor, &monitor) => watch,
                _ => watch.insert(monitor.watch(quiet)),
            };
            let so_far = watch.quiet_for();
            let now = Instant::now();
            match so_far {
                Ok(so_far) if so_far.is_some_and(|so_far| so_far >= quiet) => return true,
                Ok(_) => {}
                // This screen has just been replaced by another one, which is next.
                Err(trouble) if trouble.passes() => {}
                Err(_) => {
                    // Nobody can see this screen. Give it the time it usually takes, and be honest.
                    sleep_or_stop(quiet.min(end.saturating_duration_since(now)), stop);
                    return false;
                }
            }
            if now >= end || stop.is_some_and(Stop::is_cancelled) {
                return false;
            }
            watch.wait(GLANCE.min(end - now));
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // Their threads end by themselves. Waiting for them could take half a second.
        self.monitors().iter().for_each(|m| m.quit());
    }
}

/// Tries once more if the screens or the driver changed right now. The second time everything is
/// in place.
fn twice<R>(stop: Option<&Stop>, mut work: impl FnMut(Instant) -> Result<R, Trouble>) -> Result<R> {
    let is_stopped = || stop.is_some_and(Stop::is_cancelled);
    let until = Instant::now() + PICTURE;
    ensure!(!is_stopped(), STOPPED);
    let done = match work(until) {
        Err(trouble) if trouble.passes() && !is_stopped() => work(until),
        done => done,
    };
    match done {
        // Whatever went wrong then, this is why.
        Err(_) if is_stopped() => bail!(STOPPED),
        done => Ok(done?),
    }
}

const STOPPED: &str = "Stopped.";

fn no_answer() -> Trouble {
    Trouble::Other("the graphics card does not answer".into())
}

fn sleep_or_stop(limit: Duration, stop: Option<&Stop>) {
    let end = Instant::now() + limit;
    while Instant::now() < end && !stop.is_some_and(Stop::is_cancelled) {
        thread::sleep(end.saturating_duration_since(Instant::now()).min(GLANCE));
    }
}

/// Models and programs sometimes say strange numbers. These still fit into every sum we do.
pub(crate) fn sane(a: Area) -> Area {
    const FAR: i32 = 1 << 24;
    Area::new(a.x.clamp(-FAR, FAR), a.y.clamp(-FAR, FAR), a.w.clamp(0, FAR), a.h.clamp(0, FAR))
}

/// Which screen shows most of an area. If none does, the one closest to it.
fn nearest(area: Area, screens: &[Area]) -> Option<usize> {
    let shown = |s: &Area| {
        let part = s.intersect(area);
        part.w as i64 * part.h as i64
    };
    let distance = |s: &Area| {
        let gap = |a: i32, a_end: i32, b: i32, b_end: i32| (b - a_end).max(a - b_end).max(0) as i64;
        let (x, y) = (gap(area.x, area.right(), s.x, s.right()), gap(area.y, area.bottom(), s.y, s.bottom()));
        x * x + y * y
    };
    // The first of several equal ones wins, which is the main screen.
    (0..screens.len()).min_by_key(|n| (-shown(&screens[*n]), distance(&screens[*n])))
}
