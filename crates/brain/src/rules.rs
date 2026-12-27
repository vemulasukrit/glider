//! Waiting and watching in code. `expect`, `until` and `when` look at the list of controls, at
//! a part of the picture, at the clock and at sounds. No model is asked, so waiting is free.

use std::sync::Arc;
use std::time::Duration;

use glider_core::{Area, Item, Look, LookAt, Picture, Scene, Sound, Stop, Target, WindowInfo};
use tokio::sync::broadcast::{Receiver, error::RecvError};
use tokio::time::Instant;

use crate::Body;
use crate::lines::{Cond, On, State, Where};
use crate::look::{Found, View, area_of, blocking, by_name, read, same_value, to_desktop};
use crate::senses::Senses;
use crate::times::{self, Days, Moment, Plan};
use crate::words::{cut, plain};

/// What rules wait for, as one would say it: "the window \"Render\" and 18:30".
pub fn in_words<'a>(all: impl ExactSizeIterator<Item = &'a Cond>) -> String {
    const MOST: usize = 3;
    let more = all.len().saturating_sub(MOST);
    let mut names: Vec<String> = all.take(MOST).map(one_in_words).collect();
    if more > 0 {
        names.push(format!("{more} more"));
    }
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

fn one_in_words(cond: &Cond) -> String {
    let on = |on: &On| if let On::Name { name, .. } = on { format!("\"{}\"", cut(name, 40)) } else { "one control".into() };
    match cond {
        Cond::Window(title) => format!("the window \"{}\"", cut(title, 40)),
        Cond::Text(words) => format!("\"{}\"", cut(words, 40)),
        Cond::Value(what, want) => format!("{} to be \"{}\"", on(what), cut(want, 40)),
        Cond::State(what, _) | Cond::Changed(Where::On(what)) => on(what),
        Cond::Changed(Where::Part(_)) => "a change on the screen".into(),
        Cond::Still => "the screen to hold still".into(),
        Cond::Color { .. } => "a colour on the screen".into(),
        Cond::After(_) => "a timer".into(),
        Cond::At { hour, minute } => format!("{hour}:{minute:02}"),
        Cond::Time(words) => format!("the time \"{}\"", cut(words, 40)),
        Cond::Sound(what) => format!("a {}", format!("{what:?}").to_lowercase()),
        Cond::User(what) => format!("your press on {}", on(what)),
    }
}

/// Looks at one condition again and again.
pub struct Watch {
    pub cond: Cond,
    pub view: View,
    pub body: Arc<Body>,
    pub senses: Senses,
    pub sounds: Receiver<Sound>,
    /// Only for `time`.
    pub timer: Option<Timer>,
    /// The list in which it was found.
    pub scene: Option<Arc<Scene>>,
}

/// A time that the user has said, and how far it has come.
#[derive(Clone)]
pub struct Timer {
    plan: Plan,
    /// The clock and the moment when the words were said. The model's thinking takes nothing away from a length.
    said: Moment,
    said_at: Instant,
    last: Option<Moment>,
    rounds: u32,
}

impl Timer {
    pub fn new(plan: Plan, said: Moment, ago: Duration) -> Timer {
        let now = Instant::now();
        Timer { plan, said, said_at: now.checked_sub(ago).unwrap_or(now), last: None, rounds: 0 }
    }

    /// "Always at nine" without "every day" in it.
    pub fn daily(self) -> Timer {
        let plan = if let Plan::At(at) = self.plan { Plan::Days(Days::Step(1, at.day), vec![at.minute]) } else { self.plan };
        Timer { plan, ..self }
    }

    pub fn is_again(&self) -> bool {
        matches!(self.plan, Plan::Each(..) | Plan::Days(..))
    }

    /// For the model, so that it can tell the user.
    pub fn in_words(&self) -> String {
        match &self.plan {
            Plan::After(seconds) => format!("{seconds} s after the words"),
            Plan::At(at) => times::in_words(*at),
            Plan::Each(seconds, _) => format!("every {seconds} s"),
            Plan::Days(days, minutes) => times::next(days, minutes, self.said).map(|at| format!("next: {}", times::in_words(at))).unwrap_or_default(),
        }
    }

    /// Waits for the next time. False = there is none any more.
    async fn comes(&mut self, senses: &Senses) -> bool {
        self.rounds += 1;
        let at = match &self.plan {
            Plan::After(seconds) => {
                tokio::time::sleep_until(self.said_at + Duration::from_secs_f64(*seconds)).await;
                return self.rounds == 1;
            }
            Plan::Each(seconds, until) => {
                tokio::time::sleep_until(self.said_at + Duration::from_secs_f64(seconds * f64::from(self.rounds))).await;
                return until.is_none_or(|end| end.seconds_from(&(senses.local)()) >= 0);
            }
            Plan::At(at) if self.rounds == 1 => *at,
            Plan::At(_) => return false,
            Plan::Days(days, minutes) => match times::next(days, minutes, self.last.unwrap_or(self.said)) {
                Some(at) => at,
                None => return false,
            },
        };
        self.last = Some(at);
        // In short parts, because the PC may sleep too and the clock may be changed.
        loop {
            let left = at.seconds_from(&(senses.local)());
            if left <= 0 {
                return true;
            }
            tokio::time::sleep(Duration::from_secs(left.min(60) as u64)).await;
        }
    }
}

/// How something looked at the start, for `changed` and `user`.
#[derive(Clone, PartialEq)]
enum Look0 {
    Line(Option<String>),
    Pixels(u64),
}

/// The part that changes from one look to the next.
#[derive(Clone, Default)]
struct Memory {
    first: Option<Look0>,
    area: Option<Area>,
    looks: u32,
    /// A colour of this kind was there from the beginning, so only the very shade counts.
    is_exact: Option<bool>,
    /// The list that was read last.
    scene: Option<Arc<Scene>>,
}

/// What came of waiting.
pub enum Waited {
    Yes(Option<Found>),
    TooLong,
    Stopped,
}

impl Watch {
    /// Waits until the condition holds. Without a limit it waits as long as it takes.
    pub async fn wait(&mut self, limit: Option<Duration>, stop: &Stop) -> Waited {
        let far = Duration::from_secs(100 * 365 * 24 * 3600);
        tokio::select! {
            biased;
            () = stop.cancelled() => Waited::Stopped,
            found = self.holds() => found.map_or(Waited::TooLong, Waited::Yes),
            () = tokio::time::sleep(limit.unwrap_or(far)) => Waited::TooLong,
        }
    }

    /// It is about something that comes to the screen, so a screen that keeps still says that it does not come.
    pub fn is_on_screen(&self) -> bool {
        matches!(self.cond, Cond::Window(_) | Cond::Text(_) | Cond::Value(..) | Cond::State(..) | Cond::Changed(_) | Cond::Color { .. })
    }

    /// Looks once. Time and sounds never hold here: somebody else waits for them.
    pub async fn once(&self) -> Option<Option<Found>> {
        self.look(&mut Memory::default()).await
    }

    /// Waits until the condition does not hold any more, so that a rule fires once per change.
    pub async fn wait_for_end(&mut self) {
        if let Cond::At { hour, minute } = self.cond {
            // Half past six lasts a whole minute. "Always when at 18:30" is once a day.
            loop {
                let now = (self.senses.local)();
                if (now.hour, now.minute) != (hour.into(), minute.into()) {
                    return;
                }
                tokio::time::sleep(Duration::from_secs(u64::from(60 - now.second.min(59)))).await;
            }
        }
        // Moments and changes are over as soon as they were noticed.
        if matches!(self.cond, Cond::After(_) | Cond::Time(_) | Cond::Sound(_) | Cond::Changed(_)) {
            return;
        }
        let (began, mut memory) = (Instant::now(), Memory::default());
        while self.look(&mut memory).await.is_some() {
            tokio::time::sleep(self.pause(began.elapsed()).max(Duration::from_millis(60))).await;
        }
    }

    /// None = it cannot come any more.
    async fn holds(&mut self) -> Option<Option<Found>> {
        match self.cond {
            Cond::After(seconds) => {
                tokio::time::sleep(Duration::from_secs_f32(seconds.max(0.0))).await;
                Some(None)
            }
            Cond::At { hour, minute } => {
                self.clock_shows(hour, minute).await;
                Some(None)
            }
            Cond::Time(_) => self.timer.as_mut()?.comes(&self.senses).await.then_some(None),
            Cond::Sound(what) => {
                self.sounds = self.sounds.resubscribe();
                loop {
                    match self.sounds.recv().await {
                        Ok(heard) if heard == what => return Some(None),
                        Err(RecvError::Closed) => std::future::pending().await,
                        _ => {}
                    }
                }
            }
            _ => {
                let (began, mut memory) = (Instant::now(), Memory::default());
                loop {
                    if let Some(found) = self.look(&mut memory).await {
                        self.scene = memory.scene;
                        return Some(found);
                    }
                    tokio::time::sleep(self.pause(began.elapsed())).await;
                }
            }
        }
    }

    /// Sleeps in short parts, because the PC may sleep too and the clock may be changed.
    async fn clock_shows(&self, hour: u8, minute: u8) {
        loop {
            let left = (self.senses.local)().until(hour, minute);
            if left == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_secs(left.min(60))).await;
            let now = (self.senses.local)();
            if (now.hour, now.minute) == (hour.into(), minute.into()) {
                return;
            }
        }
    }

    /// The first minute is watched closely. A rule that waits for hours must not keep the PC busy.
    fn pause(&self, since: Duration) -> Duration {
        let age = usize::from(since.as_secs() >= 60) + usize::from(since.as_secs() >= 600);
        let steps = match self.cond {
            Cond::Color { .. } | Cond::Changed(Where::Part(_)) => [30, 60, 200],
            Cond::User(_) => [15, 15, 30],
            _ => [90, 300, 1000],
        };
        Duration::from_millis(steps[age])
    }

    async fn look(&self, memory: &mut Memory) -> Option<Option<Found>> {
        let (cond, view, body, senses, mut now) = (self.cond.clone(), self.view.clone(), self.body.clone(), self.senses.clone(), std::mem::take(memory));
        now.looks += 1;
        let (found, now) = blocking(move || (check(&cond, view, &body, &senses, &mut now), now)).await?;
        *memory = now;
        found
    }
}

/// `Some` if it holds. Inside is the control it is about.
fn check(cond: &Cond, mut view: View, body: &Body, senses: &Senses, memory: &mut Memory) -> Option<Option<Found>> {
    let yes = |holds: bool| holds.then_some(None);
    match cond {
        Cond::Window(name) => yes(window_named(&body.hands.windows(), name).is_some()),
        Cond::Text(words) => {
            let (scene, want) = (Arc::new(read(body)), plain(words));
            memory.scene = Some(scene.clone());
            let has = |i: &&Item| plain(&i.name).contains(&want) || i.value.as_deref().is_some_and(|v| plain(v).contains(&want));
            let item = scene.items.iter().find(has)?.clone();
            Some(Some(Found { target: Target::Id(item.id), item: Some(item) }))
        }
        Cond::Value(on, want) => {
            view.scene = read(body).into();
            memory.scene = Some(view.scene.clone());
            let found = first(&view, body, on)?;
            found.item.as_ref()?.value.as_deref().is_some_and(|v| says(v, want)).then_some(Some(found))
        }
        Cond::State(on, state) => {
            view.scene = read(body).into();
            memory.scene = Some(view.scene.clone());
            let found = first(&view, body, on);
            if *state == State::Gone {
                return yes(found.is_none());
            }
            let found = found?;
            let holds = *state == State::There || in_state(found.item.as_ref()?, *state);
            holds.then_some(Some(found))
        }
        Cond::Changed(what) => {
            let look = match what {
                Where::On(on) => {
                    view.scene = read(body).into();
                    Look0::Line(first(&view, body, on).and_then(|f| f.item).map(|i| i.line(None)))
                }
                Where::Part(part) => Look0::Pixels(picture_of(body, to_desktop(view.picture.as_deref(), *part)?, false)?.print),
            };
            yes(*memory.first.get_or_insert(look.clone()) != look)
        }
        Cond::Still => yes(body.eyes.settle(Duration::from_millis(400), Duration::from_millis(900))),
        Cond::Color { rgb, part } => {
            let area = to_desktop(view.picture.as_deref(), *part)?;
            let picture = picture_of(body, area, true)?;
            // "When the light turns green": nobody knows the shade before it is there.
            let is_exact = match memory.is_exact {
                Some(known) => known,
                None => *memory.is_exact.insert(share_of(&picture, |p| is_like(p, *rgb))? >= 0.01),
            };
            yes(share_of(&picture, |p| is_shade(p, *rgb) || !is_exact && is_like(p, *rgb))? >= 0.04)
        }
        Cond::User(on) => yes(user_pressed(&view, body, on, senses, memory)),
        // These wait on the clock and on the microphone.
        Cond::After(_) | Cond::At { .. } | Cond::Time(_) | Cond::Sound(_) => None,
    }
}

/// Was this already true in an older list? Answers only what a list can tell.
pub fn was_true(cond: &Cond, scene: &Scene, it: Option<&Found>) -> bool {
    let one = |on: &On| match on {
        On::Row(id) => scene.item(*id),
        On::Name { name, kind, .. } => by_name(scene, name, *kind).first().copied(),
        On::It | On::Spot(..) => it.and_then(|f| f.item.as_ref()),
    };
    match cond {
        Cond::Window(name) => scene.window.as_ref().is_some_and(|w| plain(&w.title).contains(&plain(name))),
        Cond::Text(words) => {
            let want = plain(words);
            scene.items.iter().any(|i| plain(&i.name).contains(&want) || i.value.as_deref().is_some_and(|v| plain(v).contains(&want)))
        }
        Cond::Value(on, want) => one(on).and_then(|i| i.value.as_deref()).is_some_and(|v| says(v, want)),
        Cond::State(on, State::Gone) => one(on).is_none(),
        Cond::State(on, state) => one(on).is_some_and(|i| in_state(i, *state)),
        _ => false,
    }
}

/// Whether a field has this value. Of a long text it is enough to name a part: `"Body" = "ten minutes late"`. With one
/// or two words it has to be all of it, or somebody more in "To" would not be noticed.
fn says(value: &str, want: &str) -> bool {
    let part = plain(want);
    same_value(value, want) || part.split(' ').count() > 2 && format!(" {} ", plain(value)).contains(&format!(" {part} "))
}

fn in_state(item: &Item, state: State) -> bool {
    match state {
        State::There => true,
        State::On => item.on == Some(true),
        State::Off => item.on == Some(false),
        State::Open => item.open == Some(true),
        State::Closed => item.open == Some(false),
        State::Enabled => item.enabled,
        State::Gone => false,
    }
}

/// A window whose title has this in it.
pub fn window_named<'a>(windows: &'a [WindowInfo], name: &str) -> Option<&'a WindowInfo> {
    let want = plain(name);
    windows.iter().find(|w| !want.is_empty() && !w.minimized && (plain(&w.title).contains(&want) || w.app == want))
}

/// A condition may fit several controls. One of them is enough.
fn first(view: &View, body: &Body, on: &On) -> Option<Found> {
    match on {
        On::Name { name, kind, nth: None } => {
            let item = by_name(&view.scene, name, *kind).first().copied()?.clone();
            Some(Found { target: Target::Id(item.id), item: Some(item) })
        }
        On::Row(id) => {
            // A long window lists only a part of its controls.
            let item = view.scene.item(*id).cloned();
            let there = item.is_some() || body.hands.locate(Target::Id(*id)).is_some();
            there.then_some(Found { target: Target::Id(*id), item })
        }
        on => view.find(body, on).ok(),
    }
}

/// True only for the user's own hand: the mouse button is down on the control, or it changed
/// right after the user touched the keyboard. Glider itself does nothing meanwhile.
fn user_pressed(view: &View, body: &Body, on: &On, senses: &Senses, memory: &mut Memory) -> bool {
    let often = memory.looks % 12 == 1;
    if often {
        let now = View { scene: read(body).into(), ..view.clone() };
        let found = first(&now, body, on);
        let line = Look0::Line(found.as_ref().and_then(|f| f.item.clone()).map(|i| i.line(None)));
        let is_new = *memory.first.get_or_insert(line.clone()) != line;
        if is_new && (senses.quiet_ms)() < 1500 {
            return true;
        }
        memory.area = found.and_then(|f| area_of(body, &f)).or(memory.area);
    }
    (senses.pressed)().is_some_and(|at| memory.area.is_some_and(|a| a.grow(2).contains(at)))
}

fn picture_of(body: &Body, area: Area, sharp: bool) -> Option<Picture> {
    let look = Look { at: LookAt::Area(area), max_w: 400, max_h: 400, sharp };
    body.eyes.look(&look).ok()
}

/// Almost exactly this colour.
fn is_shade(p: [u8; 3], c: [u8; 3]) -> bool {
    p.iter().zip(c).all(|(p, c)| p.abs_diff(c) <= 28)
}

/// A colour that people call by the same name, and that is about as bright. Greys have no such name.
fn is_like(p: [u8; 3], c: [u8; 3]) -> bool {
    /// Where red ends, orange, yellow, green, cyan, blue, purple and pink, in degrees.
    const ENDS: [f32; 8] = [15.0, 45.0, 70.0, 165.0, 195.0, 255.0, 290.0, 345.0];
    let named = |[r, g, b]: [u8; 3]| {
        let (r, g, b) = (f32::from(r), f32::from(g), f32::from(b));
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let wide = most - least;
        if most < 60.0 || wide < most * 0.35 {
            return None;
        }
        let hue = if most == r { (g - b) / wide } else if most == g { 2.0 + (b - r) / wide } else { 4.0 + (r - g) / wide };
        let hue = (hue * 60.0).rem_euclid(360.0);
        Some((ENDS.iter().position(|end| hue < *end).unwrap_or(0), most))
    };
    matches!((named(p), named(c)), (Some((a, x)), Some((b, y))) if a == b && (x - y).abs() <= 100.0)
}

/// How much of a picture has nearly this colour, from 0 to 1.
fn share_of(picture: &Picture, is_it: impl Fn([u8; 3]) -> bool) -> Option<f32> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(&picture.bytes[..]));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    let each = info.color_type.samples();
    if each < 3 {
        return None;
    }
    let all = pixels[..info.buffer_size()].chunks_exact(each);
    let count = all.len().max(1);
    Some(all.filter(|p| is_it([p[0], p[1], p[2]])).count() as f32 / count as f32)
}

#[cfg(test)]
mod colour_tests {
    use super::*;

    #[test]
    fn a_colour_is_known_by_its_name_and_not_by_its_shade() {
        let green = [0, 0xc0, 0];
        for like in [[0x22, 0xc5, 0x5e], [0, 0xff, 0], [0x2e, 0x9e, 0x4f]] {
            assert!(is_like(like, green), "{like:?}");
        }
        for other in [[0xd6, 0x3a, 0x3a], [0xe9, 0xa1, 0x3a], [0x26, 0x30, 0x3a], [0x4a, 0x8f, 0xc0], [0xff; 3], [0; 3], [0x80, 0x88, 0x80]] {
            assert!(!is_like(other, green), "{other:?}");
        }
        assert!(!is_like([0x80; 3], [0x80; 3]), "a grey has no name");
        assert!(is_shade([0x80; 3], [0x88; 3]) && !is_shade([0x80; 3], [0xa0; 3]));
    }
}
