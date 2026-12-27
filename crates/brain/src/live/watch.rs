//! Looks at the screen all the time while Glider is awake, on this PC and for nothing: no model is asked. So the
//! list of controls is fresh when the user begins to speak, and "this", "here" and "that window" mean something:
//! the next message tells where the mouse is and what the user did by hand just before.

use std::sync::Arc;

use glider_core::{Kind, Point, Scene};
use tokio::sync::mpsc::WeakUnboundedSender;
use tokio::sync::watch::Receiver;
use tokio::time::{Duration, Instant};

use super::{Live, Msg};
use crate::look::{SMALL, blocking, read};
use crate::run::Runner;
use crate::words::cut;

const BEAT: Duration = Duration::from_millis(200);
/// The hand has to rest so long, in milliseconds, before the screen is read. Reading in the middle of typing is wasted.
const HAND_RESTS: u32 = 250;
/// Who types on and on is read now and then all the same.
const AT_LEAST: Duration = Duration::from_millis(1500);
/// Things also change by themselves: a page is there, a message comes. A tiny picture tells that at once, and then the
/// list is read again, but not more often than this: a film changes all the time.
const CHANGED: Duration = Duration::from_millis(800);
/// What the tiny picture does not show.
const BY_ITSELF: Duration = Duration::from_secs(3);
/// Nobody has touched anything for a minute.
const ALONE: Duration = Duration::from_secs(15);
/// What the user did longer ago than this, in seconds, explains nothing any more.
const LATELY: f64 = 60.0;
const MOST: usize = 5;

/// Runs until the brain is gone. While Glider sleeps it does nothing at all.
pub(super) async fn watch(runner: Arc<Runner>, mut awake: Receiver<bool>, me: WeakUnboundedSender<Msg>) {
    let (mut touched, mut last, mut print) = (false, Instant::now(), None);
    loop {
        if !*awake.borrow_and_update() {
            if awake.changed().await.is_err() {
                return;
            }
            (touched, last) = (false, Instant::now());
            continue;
        }
        tokio::time::sleep(BEAT).await;
        if me.strong_count() == 0 {
            return;
        }
        let quiet = (runner.senses.quiet_ms)();
        touched |= quiet < HAND_RESTS + BEAT.as_millis() as u32;
        let is_away = quiet >= 60_000;
        let mut is_due = if touched { quiet >= HAND_RESTS || last.elapsed() >= AT_LEAST } else { last.elapsed() >= if is_away { ALONE } else { BY_ITSELF } };
        if !is_due && !touched && !is_away && last.elapsed() >= CHANGED {
            let body = runner.body.clone();
            let new = blocking(move || body.eyes.look(&SMALL).ok().map(|p| p.print)).await.flatten();
            is_due = new.is_some() && new != std::mem::replace(&mut print, new);
        }
        if !is_due {
            continue;
        }
        let by_hand = std::mem::take(&mut touched);
        let body = runner.body.clone();
        let scene = blocking(move || read(&body)).await;
        last = Instant::now();
        let (Some(scene), Some(queue)) = (scene, me.upgrade()) else { continue };
        if queue.send(Msg::Watched { scene, by_hand }).is_err() {
            return;
        }
    }
}

impl Live {
    pub(super) fn watched(&mut self, scene: Scene, by_hand: bool) {
        // While Glider itself does something the screen is read by the steps, and what changes is its own work.
        if self.glancing || self.step.is_some() || !self.jobs.is_empty() || self.taking_back {
            return;
        }
        let now = self.now();
        // A window that cannot be read tells nothing new.
        if scene.window.is_none() && scene.items.is_empty() {
            return;
        }
        if by_hand && self.scene.window.is_some() {
            for what in by_the_user(&self.scene, &scene) {
                self.lately.retain(|(_, old)| *old != what);
                self.lately.push((now, what));
            }
            let many = self.lately.len().saturating_sub(MOST);
            self.lately.drain(..many);
        }
        let before = self.scene.clone();
        self.see(scene);
        // Nobody is disturbed while he speaks or while Glider works.
        if self.task.is_none() && self.speech.is_none() && !self.dozing && !self.paused
            && let Some(offer) = self.notice.look(&before, &self.scene, now)
        {
            glider_core::trail::note("offers help with something that went wrong on the screen");
            self.body().face.saying(&offer);
        }
    }

    /// For the first message of a task: what the user did by hand, and where the mouse is.
    pub(super) fn around_the_user(&mut self, spot: Option<&dyn Fn(Point) -> (i32, i32)>) -> String {
        let now = self.now();
        let mut out = String::new();
        let did: Vec<String> = std::mem::take(&mut self.lately).into_iter().filter(|(at, _)| now - at <= LATELY).map(|(_, what)| what).collect();
        if !did.is_empty() {
            out += &format!("the user just did by hand: {}. ", did.join(", "));
        }
        if let Some(at) = (self.runner.senses.mouse)() {
            let there = crate::place::under(&self.scene, at).map(|i| format!("on {}", i.line(None)));
            let place = spot.map(|f| f(at)).filter(|(x, y)| *x >= 0 && *y >= 0).map(|(x, y)| format!("at @{x},{y}"));
            let words: Vec<String> = there.into_iter().chain(place).collect();
            if !words.is_empty() {
                out += &format!("the mouse is {} (\"this\", \"here\")", words.join(", "));
            }
        }
        out.trim_end().to_string()
    }
}

/// What the user's own hand changed between two looks, in a few words each.
fn by_the_user(before: &Scene, now: &Scene) -> Vec<String> {
    let (Some(old), Some(new)) = (&before.window, &now.window) else { return Vec::new() };
    if old.hwnd != new.hwnd {
        return vec![format!("went to \"{}\"", cut(&new.title, 50))];
    }
    let mut out = Vec::new();
    if old.title != new.title {
        out.push(format!("opened \"{}\"", cut(&new.title, 50)));
    }
    for item in &now.items {
        let Some(was) = before.items.iter().find(|i| i.id == item.id) else { continue };
        let name = cut(&item.name, 40);
        if item.on != was.on && item.on == Some(true) {
            out.push(format!("chose {} \"{name}\"", item.kind.word()));
        } else if item.value != was.value && item.can.fill && !item.password && item.kind != Kind::Document {
            out.push(format!("wrote in \"{name}\""));
        } else if item.focused && !was.focused && !item.can.fill {
            out.push(format!("pressed {} \"{name}\"", item.kind.word()));
        }
    }
    out.truncate(3);
    out
}

#[cfg(test)]
mod tests {
    use glider_core::WindowInfo;

    use super::*;

    #[test]
    fn it_tells_what_the_hand_did_and_no_secrets() {
        let item = |id: u32, name: &str, value: &str| {
            let mut i = glider_core::Item { id, name: name.into(), value: Some(value.into()), kind: Kind::Edit, ..Default::default() };
            i.can.fill = true;
            i
        };
        let scene = |hwnd, title: &str, items| Scene { window: Some(WindowInfo { hwnd, title: title.into(), ..WindowInfo::default() }), items, ..Scene::default() };
        let before = scene(1, "Inbox", vec![item(1, "Search", ""), item(2, "Password", "")]);
        let mut after = scene(1, "Promotions", vec![item(1, "Search", "tickets"), item(2, "Password", "hunter")]);
        after.items[1].password = true;
        assert_eq!(by_the_user(&before, &after), ["opened \"Promotions\"", "wrote in \"Search\""]);
        assert_eq!(by_the_user(&before, &scene(2, "Excalidraw", vec![])), ["went to \"Excalidraw\""]);
        assert!(by_the_user(&before, &before).is_empty());
    }
}
