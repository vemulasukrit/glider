//! The door for the rest of Glider: calls from any thread become news for the screen.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use glider_core::{Approval, Area, Decision, Drawing, Face, Picture, Placed, Point, Question, Spend, Status, trail};
use glider_core::face::Whereabouts;
use glider_screens::window::Facts;
use glider_shell::Waker;
use tokio::sync::oneshot;

use crate::pixels;

pub enum News {
    /// The painting as a file.
    Keep { from: Picture, size: (u32, u32), to: PathBuf },
    /// Files for the next message, or a folder to work in.
    Files { paths: Vec<String>, folder: bool },
    Status(Status),
    Heard { words: String, finished: bool },
    Saying(String),
    Show(Placed),
    /// What the list of controls says about the target of a note.
    Whereabouts(u32, Whereabouts),
    /// Things in the front window that nothing may cover.
    Controls(Vec<Area>),
    Spend(Spend),
    Fly { to: Point, press: bool },
    /// The caret that Glider types at, or none.
    Beam(Option<Area>),
    Ask(Question, oneshot::Sender<String>),
    Approve(Approval),
    /// The question or the approval is over, whoever answered it.
    Answered,
    Draw(Drawing, std::sync::mpsc::SyncSender<f32>),
    Paint { from: Picture, to: Area, seconds: std::sync::mpsc::SyncSender<f32> },
    /// First colours for a picture that is still being thought up. None: there will be none.
    Dream(Option<(String, Area)>),
    Hurry(f32),
    UndoDrawing,
    /// Loudness of the user and of Glider's own voice.
    Level(f32),
    Dozing(bool),
    /// Escape was pressed twice, in whatever program.
    Escape,
    Voice(f32),
    /// Whether the microphone is really on.
    Mic(bool),
    /// What came out of the step that just ended.
    Result { text: String, ok: bool },
    /// Why it does the current step, and where its facts come from.
    Because { note: String, from: Vec<String> },
    Tokens(u32),
    /// A quiet line in the chat: "Saved to memory".
    Note(String),
    /// Anything else in the window: accounts, limits, tools, memory, jobs, the goal.
    Window(Box<dyn FnOnce(&mut Facts) + Send>),
    /// Rows for the settings page that this crate knows nothing about: accounts, plans.
    Rows(Vec<glider_screens::window::Setting>),
    /// A painting whose pixels are ready: RGBA, width, height, and where it goes.
    Canvas(Vec<u8>, u32, u32, Area),
    /// Words that count as typed into the message box.
    Typed(String),
    /// For the browser, or from it.
    Web(crate::web::Order),
    /// Opens the main window.
    Open,
    /// The orb comes out, if it is not there already.
    Shown,
    /// The orb goes to sleep.
    Rest,
    Quit,
}

/// Clones all lead to the same screen.
#[derive(Clone)]
pub struct Link {
    to: Sender<News>,
    waker: Arc<Mutex<Option<Waker>>>,
    /// Where the pointer is or is going, as two halves: x << 16 | y, both from a corner that is
    /// left of and above every screen.
    nose: Arc<AtomicU32>,
}

const CORNER: i32 = 16_384;

impl Link {
    pub fn new() -> (Link, Receiver<News>) {
        let (to, from) = channel();
        (Link { to, waker: Arc::default(), nose: Arc::new(AtomicU32::new(u32::MAX)) }, from)
    }

    /// News from before this wait until the screen is ready.
    pub(crate) fn wake_with(&self, w: Waker) {
        w.wake();
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(w);
    }

    pub fn tell(&self, n: News) {
        match &n {
            News::Status(Status::Thinking) => trail::note("thinking"),
            News::Status(Status::Working { label }) => trail::note(label),
            News::Status(Status::Done { text, .. }) => trail::note(&format!("DONE {text}")),
            News::Status(Status::Trouble { what, .. }) => trail::note(&format!("TROUBLE {what}")),
            News::Saying(words) if !words.is_empty() => trail::note(&format!("SAYS {words}")),
            News::Dream(Some((wish, _))) => trail::note(&format!("begins a picture: {wish}")),
            News::Dream(None) => trail::note("no picture came"),
            News::Paint { .. } => trail::note("the picture is here"),
            News::Draw(..) => trail::note("draws"),
            News::Show(p) if p.show == glider_core::Show::Clear => trail::note("clears its drawings"),
            News::UndoDrawing => trail::note("takes the last drawing back"),
            News::Result { text, ok } => trail::note(&format!("  {} {text}", if *ok { "ok" } else { "FAILED" })),
            _ => {}
        }
        let _ = self.to.send(n);
        if let Some(w) = &*self.waker.lock().unwrap_or_else(|e| e.into_inner()) {
            w.wake();
        }
    }

    pub fn window(&self, f: impl FnOnce(&mut Facts) + Send + 'static) {
        self.tell(News::Window(Box::new(f)));
    }

    /// The pointer went home, so the next flight starts at the orb.
    pub(crate) fn went_home(&self) {
        self.nose.store(u32::MAX, Ordering::Relaxed);
    }
}

/// Tells the screen that a question is over, also when whoever asked gave up waiting.
struct Over<'a>(&'a Link);
impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.tell(News::Answered);
    }
}

#[async_trait]
impl Face for Link {
    fn status(&self, s: Status) {
        self.tell(News::Status(s));
    }
    fn heard(&self, words: &str, finished: bool) {
        self.tell(News::Heard { words: words.to_owned(), finished });
    }
    fn saying(&self, words: &str) {
        self.tell(News::Saying(words.to_owned()));
    }
    fn dozing(&self, is_it: bool) {
        self.tell(News::Dozing(is_it));
    }
    fn show(&self, what: Placed) {
        self.tell(News::Show(what));
    }
    fn whereabouts(&self, key: u32, now: Whereabouts) {
        self.tell(News::Whereabouts(key, now));
    }
    fn controls(&self, all: Vec<Area>) {
        self.tell(News::Controls(all));
    }
    fn spend(&self, s: Spend) {
        self.tell(News::Spend(s));
    }

    /// Answers at once from the known way and speed, so no action waits for a frame.
    fn fly(&self, to: Point, press: bool) -> u32 {
        self.tell(News::Fly { to, press });
        let pack = |p: Point| ((p.x + CORNER).clamp(0, 0xffff) as u32) << 16 | (p.y + CORNER).clamp(0, 0xfffe) as u32;
        let was = self.nose.swap(pack(to), Ordering::Relaxed);
        let far = if was == u32::MAX { 900.0 } else { ((to.x + CORNER - (was >> 16) as i32) as f32).hypot((to.y + CORNER - (was & 0xffff) as i32) as f32) };
        // The same rule as the glider's own, for a screen at 125%.
        ((0.10 + 0.22 * (far / 1250.0).powf(0.6)) * 1000.0) as u32
    }

    async fn ask(&self, q: Question) -> Option<String> {
        let _over = Over(self);
        let (say, answer) = oneshot::channel();
        self.tell(News::Ask(q, say));
        answer.await.ok()
    }

    /// There is nothing to press: the brain hears the yes or no and stops waiting here.
    async fn approve(&self, a: Approval) -> Decision {
        let _over = Over(self);
        self.tell(News::Approve(a));
        std::future::pending().await
    }

    fn draw(&self, d: Drawing) -> f32 {
        let (say, seconds) = sync_channel(1);
        self.tell(News::Draw(d, say));
        seconds.recv_timeout(Duration::from_millis(400)).unwrap_or(0.0)
    }
    fn keep_painting(&self, from: &Picture, size: Area, name: &str) -> Option<PathBuf> {
        let to = pixels::place_for(name)?;
        self.tell(News::Keep { from: from.clone(), size: (size.w.max(8) as u32, size.h.max(8) as u32), to: to.clone() });
        Some(to)
    }
    fn copy(&self, from: Picture, to: Area) -> f32 {
        let (seconds, answer) = sync_channel(1);
        self.tell(News::Paint { from, to, seconds });
        answer.recv_timeout(Duration::from_millis(400)).unwrap_or(0.0)
    }
    fn dream(&self, wish: &str, at: Area) {
        self.tell(News::Dream(Some((wish.to_string(), at))));
    }
    fn dream_over(&self) {
        self.tell(News::Dream(None));
    }
    fn keep(&self, picture: &Picture, name: &str) -> Option<PathBuf> {
        let to = pixels::place_for(name)?;
        std::fs::write(&to, &picture.bytes).ok()?;
        Some(to)
    }
    fn hurry(&self, times: f32) {
        self.tell(News::Hurry(times));
    }
    fn undo_drawing(&self) {
        self.tell(News::UndoDrawing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_that_nobody_waits_for_goes_away() {
        let (link, news) = Link::new();
        {
            let mut ask = Box::pin(link.ask(Question { text: "Which one?".into(), choices: vec!["A".into()] }));
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(ask.as_mut().poll(&mut cx).is_pending());
        }
        assert!(matches!(news.try_recv(), Ok(News::Ask(..))));
        assert!(matches!(news.try_recv(), Ok(News::Answered)));
    }

    #[test]
    fn a_short_way_takes_less_time() {
        let (link, _news) = Link::new();
        link.fly(Point::new(-500, 300), false);
        let near = link.fly(Point::new(-480, 310), true);
        let far = link.fly(Point::new(1700, 1300), true);
        assert!(near < 160 && far > 300, "{near} {far}");
    }
}
