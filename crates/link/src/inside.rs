//! Claude's own desktop app as the one that thinks, from the inside.
//!
//! The add-on in the app starts Glider and holds both its pipes. Glider asks over stdout, one JSON
//! value per line, and the add-on answers over stdin with the words as the model writes them. The
//! request itself is the app's own: Glider never sees an account, a key or a sign-in.
//!
//! What goes out: `open` a conversation, `ask` something new in it, `stop` that answer, `close` the
//! conversation, `do` a job with the app's own tools, `halt` that job.
//! What comes in: `text` and `doing` with the `id` of what was asked, then `end`. And `order`, what
//! the user typed after "/glider".

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use async_trait::async_trait;
use glider_core::{Agent, AgentNews, Chat, ChatError, Effort, Input, News, Picture, Reply, Setup, Stop, Usage};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::lines::{Line, Lines};
use crate::pictures;

/// The program was started by the add-on.
pub const WORD: &str = "--inside";
const GONE: &str = "The Claude app was closed.";
/// More than any answer needs. The app's own limit for one answer is higher.
const ROOM: u32 = 32_000;

/// Clones share the same line to the app.
#[derive(Clone)]
pub struct Inside(Arc<Shared>);

struct Shared {
    out: UnboundedSender<Vec<u8>>,
    /// Who waits for which answer. None = the app is gone.
    waiting: Mutex<Option<HashMap<u64, UnboundedSender<Value>>>>,
    next: AtomicU64,
}

impl Inside {
    /// Starts to talk. `order` hears what the user wants from Glider itself, and an empty word when the app is gone.
    pub fn start(from: impl AsyncRead + Send + Unpin + 'static, mut to: impl AsyncWrite + Send + Unpin + 'static, order: impl Fn(&str) + Send + 'static) -> Inside {
        let (out, mut lines) = unbounded_channel::<Vec<u8>>();
        tokio::spawn(async move {
            while let Some(line) = lines.recv().await {
                if to.write_all(&line).await.is_err() || to.flush().await.is_err() {
                    return;
                }
            }
        });
        let shared = Arc::new(Shared { out, waiting: Mutex::new(Some(HashMap::new())), next: AtomicU64::new(1) });
        let here = Arc::downgrade(&shared);
        tokio::spawn(async move {
            let mut lines = Lines::new(from);
            while let Ok(Some(line)) = lines.next().await {
                let (Line::Json(said), Some(shared)) = (line, here.upgrade()) else { continue };
                if let Some(word) = said["order"].as_str() {
                    order(word);
                } else {
                    shared.pass(said);
                }
            }
            if let Some(shared) = here.upgrade() {
                // Everybody who waits hears that nothing will come.
                *shared.waiting() = None;
            }
            order("");
        });
        Inside(shared)
    }

    /// Tells the add-on something that needs no answer.
    pub fn tell(&self, what: Value) {
        let _ = self.0.out.send(line(&what));
    }

    pub fn chat(&self, setup: Setup) -> Box<dyn Chat> {
        let talk = self.0.next.fetch_add(1, Ordering::Relaxed);
        self.tell(json!({"open": talk, "model": setup.model, "effort": effort(setup.effort), "max": setup.max_output.max(ROOM), "system": setup.system}));
        Box::new(Talk { inside: self.clone(), talk, spent: Usage::default() })
    }

    /// The app's own tools and helpers, for work that is not on the screen.
    pub fn agent(&self, model: String) -> Box<dyn Agent> {
        Box::new(Helper { inside: self.clone(), model })
    }

    /// Sends one request. Dropping what comes back takes it out of the list, and `stop_word` ends it in the app too.
    fn ask(&self, stop_word: &'static str, what: impl FnOnce(u64) -> Value) -> Result<Answer, ChatError> {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        let (to, news) = unbounded_channel();
        match self.0.waiting().as_mut() {
            Some(all) => all.insert(id, to),
            None => return Err(ChatError::Other(GONE.into())),
        };
        self.tell(what(id));
        Ok(Answer { inside: self.clone(), id, news, stop_word, is_over: false })
    }
}

impl Shared {
    fn waiting(&self) -> MutexGuard<'_, Option<HashMap<u64, UnboundedSender<Value>>>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn pass(&self, said: Value) {
        let Some(id) = said["id"].as_u64() else { return };
        if let Some(to) = self.waiting().as_ref().and_then(|all| all.get(&id)) {
            let _ = to.send(said);
        }
    }
}

struct Answer {
    inside: Inside,
    id: u64,
    news: UnboundedReceiver<Value>,
    stop_word: &'static str,
    is_over: bool,
}

impl Answer {
    /// The next piece. The one with `end` is the last.
    async fn next(&mut self, stop: &Stop) -> Result<Value, ChatError> {
        tokio::select! {
            biased;
            () = stop.cancelled() => Err(ChatError::Stopped),
            said = self.news.recv() => {
                let said = said.ok_or_else(|| ChatError::Other(GONE.into()))?;
                self.is_over = !said["end"].is_null();
                Ok(said)
            }
        }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        if let Some(all) = self.inside.0.waiting().as_mut() {
            all.remove(&self.id);
        }
        if !self.is_over {
            self.inside.tell(json!({ self.stop_word: self.id }));
        }
    }
}

/// One conversation. The add-on keeps what was said, so only what is new goes through the pipe.
struct Talk {
    inside: Inside,
    talk: u64,
    spent: Usage,
}

impl Drop for Talk {
    fn drop(&mut self) {
        self.inside.tell(json!({"close": self.talk}));
    }
}

#[async_trait]
impl Chat for Talk {
    async fn turn(&mut self, new: Vec<Input>, news: &mut (dyn FnMut(News) + Send), stop: &Stop) -> Result<Reply, ChatError> {
        let began = Instant::now();
        let since = || began.elapsed().as_millis().clamp(1, u32::MAX.into()) as u32;
        let content = content(new);
        let mut answer = self.inside.ask("stop", |id| json!({"ask": id, "talk": self.talk, "content": content}))?;
        let mut reply = Reply::default();
        loop {
            let said = answer.next(stop).await?;
            if let Some(piece) = said["text"].as_str() {
                if reply.first_ms == 0 {
                    reply.first_ms = since();
                    news(News::Started);
                }
                reply.text.push_str(piece);
                news(News::Text(piece.into()));
                continue;
            }
            let end = &said["end"];
            if end.is_null() {
                continue;
            }
            // Also an answer that failed has used something.
            reply.usage = usage(&end["usage"]);
            self.spent += reply.usage;
            if end["isAnswered"] != true {
                return Err(trouble(end));
            }
            if reply.text.is_empty()
                && let Some(whole) = end["text"].as_str().filter(|t| !t.is_empty())
            {
                reply.text = whole.into();
                news(News::Text(whole.into()));
            }
            let used = reply.usage;
            reply.context = used.input + used.cache_read + used.cache_write + used.output;
            reply.total_ms = since();
            return Ok(reply);
        }
    }

    fn spent(&self) -> Usage {
        self.spent
    }
}

struct Helper {
    inside: Inside,
    model: String,
}

#[async_trait]
impl Agent for Helper {
    async fn ask(&mut self, text: String, _: Option<Picture>, news: &mut (dyn FnMut(AgentNews) + Send), stop: &Stop) -> Result<String, ChatError> {
        let mut answer = self.inside.ask("halt", |id| json!({"do": id, "model": self.model, "task": text}))?;
        loop {
            let said = answer.next(stop).await?;
            if let Some(what) = said["doing"].as_str() {
                news(AgentNews::Doing(what.into()));
            }
            let end = &said["end"];
            if let Some(done) = end["done"].as_str() {
                return Ok(done.into());
            }
            if !end.is_null() {
                return Err(ChatError::Other(end["failed"].as_str().unwrap_or("It ended without an answer.").into()));
            }
        }
    }
}

/// Pictures first, then the words. Of the pictures that steps brought back only the newest counts.
fn content(new: Vec<Input>) -> Vec<Value> {
    let (mut words, mut shown, mut seen) = (Vec::new(), Vec::new(), None);
    for input in new {
        match input {
            Input::Text(text) => words.push(text),
            Input::Picture(p) => shown.push(p),
            Input::Result(r) => {
                words.push(format!("{}: {}", if r.failed { "FAILED" } else { "RESULT" }, r.text));
                seen = r.picture.or(seen);
            }
        }
    }
    let image = |p: Picture| json!({"type": "image", "source": {"type": "base64", "media_type": p.mime, "data": pictures::to_text(&p)}});
    let mut out: Vec<Value> = shown.into_iter().chain(seen).map(image).collect();
    out.push(json!({"type": "text", "text": words.join("\n")}));
    out
}

fn effort(e: Effort) -> &'static str {
    match e {
        Effort::Quick | Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Extra => "xhigh",
        Effort::Max => "max",
    }
}

fn usage(u: &Value) -> Usage {
    let n = |name: &str| u[name].as_u64().unwrap_or(0);
    Usage { input: n("input_tokens"), cache_read: n("cache_read_input_tokens"), cache_write: n("cache_creation_input_tokens"), output: n("output_tokens"), cost: 0.0 }
}

/// What went wrong, in one plain sentence.
fn trouble(end: &Value) -> ChatError {
    let kind = end["error"].as_str().unwrap_or_default();
    match (end["reason"].as_str().unwrap_or_default(), kind, end["status"].as_u64()) {
        ("aborted", ..) => ChatError::Stopped,
        ("full", ..) | (_, _, Some(413)) => ChatError::Full,
        ("empty-reply", ..) => ChatError::Other("Claude gave no answer.".into()),
        (_, "rate_limit", _) | (_, _, Some(429)) => ChatError::Money("Your Claude plan's limit is reached. Claude shows when it opens again.".into()),
        (_, "overloaded", _) | (_, _, Some(529)) => ChatError::Busy(5),
        (_, "authentication_failed", _) | (_, _, Some(401 | 403)) => ChatError::Other("Claude is signed out. Sign in in the Claude app.".into()),
        (_, _, Some(status)) => ChatError::Other(format!("Claude answered with an error ({status} {kind}).")),
        ("api-error", ..) => ChatError::Offline("Please check the internet.".into()),
        (reason, ..) => ChatError::Other(format!("Claude did not answer. {reason}")),
    }
}

/// One line of plain ASCII, so that no letter can be cut in two on its way.
fn line(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    let mut units = [0u16; 2];
    for c in v.to_string().chars() {
        if c.is_ascii() {
            out.push(c as u8);
        } else {
            for unit in c.encode_utf16(&mut units) {
                out.extend_from_slice(format!("\\u{unit:04x}").as_bytes());
            }
        }
    }
    out.push(b'\n');
    out
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::{DuplexStream, duplex};

    use super::*;

    /// The add-on's side of the pipes.
    struct App(Lines<DuplexStream>, DuplexStream);

    impl App {
        async fn hears(&mut self) -> Value {
            match self.0.next().await {
                Ok(Some(Line::Json(v))) => v,
                other => panic!("{other:?}"),
            }
        }
        async fn says(&mut self, v: Value) {
            self.1.write_all(format!("{v}\n").as_bytes()).await.unwrap();
        }
    }

    fn pair() -> (Inside, App, UnboundedReceiver<String>) {
        let ((a, b), (c, d)) = (duplex(1 << 16), duplex(1 << 16));
        let (to, orders) = unbounded_channel();
        (Inside::start(a, c, move |w| to.send(w.into()).unwrap_or(())), App(Lines::new(d), b), orders)
    }

    fn setup() -> Setup {
        Setup { model: "claude-sonnet-5-6".into(), system: "Rules é 😀".into(), ..Setup::default() }
    }

    #[tokio::test]
    async fn words_come_while_they_are_written() {
        let (inside, mut app, _orders) = pair();
        let mut chat = inside.chat(setup());
        let open = app.hears().await;
        assert_eq!((open["system"].as_str(), open["effort"].as_str()), (Some("Rules é 😀"), Some("low")));
        let work = tokio::spawn(async move {
            let mut pieces = Vec::new();
            let mut news = |n| if let News::Text(t) = n { pieces.push(t) };
            let reply = chat.turn(vec![Input::Text("hi".into())], &mut news, &Stop::new()).await.unwrap();
            (reply, pieces, chat)
        });
        let ask = app.hears().await;
        assert_eq!((&ask["talk"], &ask["content"][0]["text"]), (&open["open"], &json!("hi")));
        for t in ["press ", "14"] {
            app.says(json!({"id": ask["ask"], "text": t})).await;
        }
        app.says(json!({"id": ask["ask"], "end": {"isAnswered": true, "text": "press 14", "usage": {"input_tokens": 4, "output_tokens": 3, "cache_read_input_tokens": 2242}}})).await;
        let (reply, pieces, chat) = work.await.unwrap();
        assert_eq!((reply.text.as_str(), pieces.len(), reply.context, chat.spent().cache_read), ("press 14", 2, 2249, 2242));
        drop(chat);
        assert_eq!(app.hears().await["close"], open["open"]);
    }

    #[tokio::test]
    async fn stop_ends_the_answer_in_the_app_too() {
        let (inside, mut app, _orders) = pair();
        let mut chat = inside.chat(setup());
        app.hears().await;
        let stop = Stop::new();
        let mut quiet = |_| {};
        let (work, now) = (chat.turn(vec![Input::Text("hi".into())], &mut quiet, &stop), async {
            let ask = app.hears().await;
            stop.cancel();
            assert_eq!(app.hears().await["stop"], ask["ask"]);
        });
        assert_eq!(tokio::join!(work, now).0.unwrap_err(), ChatError::Stopped);
    }

    #[tokio::test]
    async fn a_closed_app_leaves_nobody_waiting() {
        let (inside, mut app, mut orders) = pair();
        app.says(json!({"order": "show"})).await;
        assert_eq!(orders.recv().await.unwrap(), "show");
        let mut chat = inside.chat(setup());
        app.hears().await;
        let stop = Stop::new();
        let mut quiet = |_| {};
        let work = chat.turn(vec![Input::Text("hi".into())], &mut quiet, &stop);
        let gone = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(work, async { app.hears().await; drop(app) }).0 }).await.unwrap();
        assert_eq!(gone.unwrap_err(), ChatError::Other(GONE.into()));
        assert_eq!(orders.recv().await.unwrap(), "");
        assert!(inside.chat(setup()).turn(Vec::new(), &mut |_| {}, &stop).await.is_err());
    }

    #[tokio::test]
    async fn a_job_reports_what_it_does_and_how_it_ended() {
        let (inside, mut app, _orders) = pair();
        for (end, good) in [(json!({"done": "Three files"}), true), (json!({"failed": "No such folder"}), false)] {
            let mut agent = inside.agent("claude-sonnet-5-6".into());
            let mut doing = Vec::new();
            let stop = Stop::new();
            let mut news = |n| doing.push(n);
            let (work, side) = (agent.ask("count".into(), None, &mut news, &stop), async {
                let ask = app.hears().await;
                assert_eq!(ask["task"], "count");
                app.says(json!({"id": ask["do"], "doing": "Reading"})).await;
                app.says(json!({"id": ask["do"], "end": end})).await;
            });
            assert_eq!(tokio::join!(work, side).0.is_ok(), good);
            assert_eq!(doing, [AgentNews::Doing("Reading".into())]);
        }
    }

    #[test]
    fn every_failure_has_plain_words() {
        let of = |v: Value| trouble(&v);
        assert!(matches!(of(json!({"reason": "api-error", "status": 429, "error": "rate_limit"})), ChatError::Money(_)));
        assert!(matches!(of(json!({"reason": "api-error", "status": null, "error": "unknown"})), ChatError::Offline(_)));
        assert_eq!(of(json!({"reason": "api-error", "status": 529, "error": "overloaded"})), ChatError::Busy(5));
        assert_eq!(of(json!({"reason": "full"})), ChatError::Full);
    }
}
