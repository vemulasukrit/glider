//! The other end: a deck whose tools live in the running app.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use glider_core::{CallResult, Deck, Stop, Tool};
use serde_json::Value;
use tokio::io::{AsyncRead, ReadHalf};
use tokio::net::windows::named_pipe::NamedPipeClient;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{sleep, timeout};
use tokio_util::sync::DropGuard;
use windows::Win32::Foundation::ERROR_PIPE_BUSY;

use super::door::{self, User};
use super::{FromGuest, FromHost, VERSION, failed};
use crate::lines::{self, Line, Lines};
use crate::pictures::Sent;

/// Joining must never make the user wait: without the app there is another way.
const PATIENCE: Duration = Duration::from_millis(300);
/// All seats taken lasts only until the app has opened the next one.
const KNOCK_AGAIN: Duration = Duration::from_millis(5);
/// The app is asked for a new list of tools at most this often.
const NEWS_EVERY: Duration = Duration::from_secs(2);

pub struct Guest {
    pipe: String,
    me: User,
    tools: Arc<Mutex<Vec<Tool>>>,
    link: tokio::sync::Mutex<Arc<Link>>,
    asked_for_news: Mutex<Instant>,
}

impl Guest {
    pub async fn join(pipe: String, me: User) -> Option<Guest> {
        let tools = Arc::new(Mutex::new(Vec::new()));
        let link = Link::open(&pipe, &me, tools.clone()).await?;
        Some(Guest { pipe, me, tools, link: tokio::sync::Mutex::new(Arc::new(link)), asked_for_news: Mutex::new(Instant::now()) })
    }

    /// The open connection. If the app was closed and opened again, a new one.
    async fn link(&self) -> Option<Arc<Link>> {
        let mut link = self.link.lock().await;
        if link.gone.is_cancelled() {
            *link = Arc::new(Link::open(&self.pipe, &self.me, self.tools.clone()).await?);
        }
        Some(link.clone())
    }

    /// `tools` cannot wait, so it answers with what is known and asks the app if
    /// that is still right. The answer is there the next time.
    fn ask_for_news(&self) {
        let mut last = lock(&self.asked_for_news);
        if last.elapsed() >= NEWS_EVERY
            && let Ok(link) = self.link.try_lock()
        {
            *last = Instant::now();
            link.say(&FromGuest::News {});
        }
    }
}

#[async_trait]
impl Deck for Guest {
    fn tools(&self) -> Vec<Tool> {
        self.ask_for_news();
        lock(&self.tools).clone()
    }

    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult {
        let link = tokio::select! {
            link = self.link() => link,
            _ = stop.cancelled() => return failed("Stopped."),
        };
        match link {
            Some(link) => link.call(name, input, stop).await,
            None => failed("Glider is not running. Ask the user to open Glider, then try again."),
        }
    }
}

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<CallResult>>>>;

/// One connection to the app.
struct Link {
    out: mpsc::UnboundedSender<Vec<u8>>,
    waiting: Waiting,
    next: AtomicU64,
    /// Cancelled when the app has closed the pipe.
    gone: Stop,
    /// Ends the work in the background when nobody holds this link any more.
    _end: DropGuard,
}

impl Link {
    async fn open(pipe: &str, me: &User, tools: Arc<Mutex<Vec<Tool>>>) -> Option<Link> {
        let (from, to, first) = timeout(PATIENCE, greet(pipe, me)).await.ok()??;
        *lock(&tools) = first;

        let (out, queue) = mpsc::unbounded_channel();
        let (waiting, gone) = (Waiting::default(), Stop::new());
        let link = Link { out, waiting: waiting.clone(), next: AtomicU64::new(1), gone: gone.clone(), _end: gone.clone().drop_guard() };
        tokio::spawn(async move {
            tokio::select! {
                _ = lines::write_all(to, queue) => {}
                _ = listen(from, &waiting, &tools) => {}
                _ = gone.cancelled() => {}
            }
            // In this order: a call that comes too late for the second line sees the first.
            gone.cancel();
            lock(&waiting).clear();
        });
        Some(link)
    }

    /// False if the message is too long for the other side to read.
    fn say(&self, message: &FromGuest) -> bool {
        let line = lines::line(message).unwrap_or_default();
        let fits = !line.is_empty() && line.len() <= lines::LONGEST;
        if fits {
            // It fails only when the app is gone, and `gone` tells everybody.
            let _ = self.out.send(line);
        }
        fits
    }

    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tell, answer) = oneshot::channel();
        lock(&self.waiting).insert(id, tell);
        let _taken_back = Asked { link: self, id };
        if !self.say(&FromGuest::Call { id, name: name.into(), input }) {
            return failed("That is too much to pass on at once.");
        }
        let lost = || failed("Glider was closed while it did this. It may be half done, so look before you try again.");
        tokio::select! {
            biased;
            done = answer => done.unwrap_or_else(|_| lost()),
            _ = stop.cancelled() => failed("Stopped."),
            _ = self.gone.cancelled() => lost(),
        }
    }
}

/// Tells the app to stop if the caller lost interest, for whatever reason.
struct Asked<'a> {
    link: &'a Link,
    id: u64,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        if lock(&self.link.waiting).remove(&self.id).is_some() {
            self.link.say(&FromGuest::Stop(self.id));
        }
    }
}

type Reader = Lines<ReadHalf<NamedPipeClient>>;

/// Connects and reads the greeting. None if the app is not there, or speaks a
/// different version.
async fn greet(pipe: &str, me: &User) -> Option<(Reader, tokio::io::WriteHalf<NamedPipeClient>, Vec<Tool>)> {
    let open = loop {
        match door::knock(pipe, me) {
            Ok(open) => break open,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => sleep(KNOCK_AGAIN).await,
            Err(_) => return None,
        }
    };
    let (from, to) = tokio::io::split(open);
    let mut from = Lines::new(from);
    let Ok(Some(Line::Json(hello))) = from.next().await else { return None };
    match serde_json::from_value(hello) {
        Ok(FromHost::Hello { glider: VERSION, tools }) => Some((from, to, tools)),
        _ => None,
    }
}

async fn listen(mut from: Lines<impl AsyncRead + Unpin>, waiting: &Waiting, tools: &Mutex<Vec<Tool>>) {
    while let Ok(Some(line)) = from.next().await {
        let Line::Json(said) = line else { continue };
        match serde_json::from_value(said) {
            Ok(FromHost::Tools(now)) => *lock(tools) = now,
            Ok(FromHost::Done { id, text, failed, picture }) => {
                // Not there any more if the caller lost interest.
                if let Some(tell) = lock(waiting).remove(&id) {
                    let _ = tell.send(CallResult { id: String::new(), text, picture: picture.and_then(Sent::unpack), failed });
                }
            }
            Ok(FromHost::Hello { .. }) | Err(_) => {}
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
