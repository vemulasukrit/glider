//! The exact ear: a voice call of the user's own ChatGPT plan, through their own Codex program. It is only
//! open around speech that is meant for Glider. If anything here fails, this PC's own ear goes on alone.

use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use glider_core::{ChatError, Wire};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior, interval, timeout};
use tokio_util::sync::CancellationToken;

use crate::codex::empty_folder;
use crate::faster::{Faster, PACKET};
use crate::{Exact, Peer, claude, hold};

const PROMPT: &str = "You are a silent transcriber. Stay silent for the whole session: never answer, never speak, never say that you will do something, never delegate, never use tools. The user talks to a computer helper called \
                      Glider, in English, sometimes mixed with Hindi.";
/// The whole way from "open" to the first sound.
const DIAL: Duration = Duration::from_secs(10);
const POLITE: Duration = Duration::from_secs(3);
/// A conversation is used for so many calls, then a new one begins.
const CALLS: u32 = 40;
/// More sound than this never waits: the longest sentence that was said before the call opened, and what comes
/// on top until it does. If there is more, the call does not take any sound.
const MOST: usize = crate::ears::FOR_CALL + 30 * 16_000;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum News {
    Opened,
    /// `reset` = seconds until the plan's allowance comes back, if that is the reason.
    Refused { reset: Option<f64> },
    Lost,
    /// What the user has to know or do, in plain words.
    Trouble(String),
    /// Some more words of the user.
    Piece(String),
    /// The whole text of the part that the last pieces belonged to.
    Done(String),
    /// Everything up to the last `mark` is on its way.
    Sent,
    Used { seconds: f32 },
    Burn { points: f32, seconds: f32 },
}

/// Sound that waits to be sent.
#[derive(Default)]
struct Queue {
    sound: VecDeque<i16>,
    /// So many samples must still go out before the end of the sentence is sent.
    mark: Option<usize>,
    too_long: bool,
}

/// What stays between two calls.
#[derive(Default)]
struct Kept {
    thread: Option<String>,
    calls: u32,
    /// One end that is ready to dial. Making one takes a moment.
    peer: Option<Arc<dyn Peer>>,
}

struct Shared {
    exact: Exact,
    catch_up: f32,
    kept: tokio::sync::Mutex<Kept>,
    tell: Sender<(u64, News)>,
}

/// The listening thread's side. Nothing here waits.
pub(crate) struct Calls {
    shared: Arc<Shared>,
    rt: Handle,
    number: u64,
    now: Option<(Arc<Mutex<Queue>>, CancellationToken)>,
    prepared: bool,
}

impl Calls {
    pub fn new(exact: Exact, catch_up: f32, rt: Handle, tell: Sender<(u64, News)>) -> Calls {
        let shared = Arc::new(Shared { exact, catch_up, kept: Default::default(), tell });
        Calls { shared, rt, number: 0, now: None, prepared: false }
    }

    /// Half of the way can be gone before anybody speaks. It costs nothing, but asleep nobody is asked.
    pub fn prepare(&mut self) {
        if std::mem::replace(&mut self.prepared, true) {
            return;
        }
        let ready = self.shared.clone();
        self.rt.spawn(async move {
            let mut kept = ready.kept.lock().await;
            if kept.peer.is_none() {
                kept.peer = ready.exact.peers.prepare().await.ok();
            }
            if kept.thread.is_none() {
                kept.thread = timeout(DIAL, new_thread(&*ready.exact.wire)).await.ok().and_then(Result::ok);
            }
        });
    }

    pub fn is_on(&self) -> bool {
        self.now.is_some()
    }

    /// News of an older call must not be mixed with this one.
    pub fn number(&self) -> u64 {
        self.number
    }

    pub fn open(&mut self, names: &[String]) {
        self.close();
        self.number += 1;
        let (queue, stop) = (Arc::<Mutex<Queue>>::default(), CancellationToken::new());
        self.now = Some((queue.clone(), stop.clone()));
        let call = Call { shared: self.shared.clone(), number: self.number, queue, stop };
        self.rt.spawn(call.run(names.to_vec()));
    }

    pub fn close(&mut self) {
        if let Some((_, stop)) = self.now.take() {
            stop.cancel();
        }
    }

    pub fn feed(&self, sound: &[i16]) {
        let Some((queue, _)) = &self.now else { return };
        let mut q = hold(queue);
        if q.sound.len() + sound.len() > MOST {
            q.too_long = true;
        } else {
            q.sound.extend(sound);
        }
    }

    /// So many seconds of sound have not been sent yet.
    pub fn unsent(&self) -> f64 {
        self.now.as_ref().map_or(0.0, |(queue, _)| hold(queue).sound.len() as f64 / 16_000.0)
    }

    /// The sentence ends here.
    pub fn mark(&self) {
        if let Some((queue, _)) = &self.now {
            let mut q = hold(queue);
            q.mark = Some(q.sound.len());
        }
    }
}

/// Whoever writes the exact words.
pub(crate) enum Ear {
    Claude(claude::Line),
    ChatGpt(Calls),
}

impl Ear {
    pub fn is_claude(&self) -> bool {
        matches!(self, Ear::Claude(_))
    }
    pub fn prepare(&mut self) {
        match self {
            Ear::Claude(l) => l.prepare(),
            Ear::ChatGpt(c) => c.prepare(),
        }
    }
    /// The PC plays something, so not every word comes from the room.
    pub fn played(&self) {
        if let Ear::Claude(l) = self {
            l.played();
        }
    }
    pub fn is_on(&self) -> bool {
        match self {
            Ear::Claude(l) => l.is_on(),
            Ear::ChatGpt(c) => c.is_on(),
        }
    }
    pub fn number(&self) -> u64 {
        match self {
            Ear::Claude(l) => l.number(),
            Ear::ChatGpt(c) => c.number(),
        }
    }
    pub fn open(&mut self, names: &[String]) {
        match self {
            Ear::Claude(l) => l.open(),
            Ear::ChatGpt(c) => c.open(names),
        }
    }
    pub fn close(&mut self) {
        match self {
            Ear::Claude(l) => l.close(),
            Ear::ChatGpt(c) => c.close(),
        }
    }
    pub fn feed(&self, sound: &[i16]) {
        match self {
            Ear::Claude(l) => l.feed(),
            Ear::ChatGpt(c) => c.feed(sound),
        }
    }
    pub fn unsent(&self) -> f64 {
        match self {
            Ear::Claude(_) => 0.0,
            Ear::ChatGpt(c) => c.unsent(),
        }
    }
    pub fn mark(&self) {
        match self {
            Ear::Claude(l) => l.mark(),
            Ear::ChatGpt(c) => c.mark(),
        }
    }
}

impl Drop for Calls {
    fn drop(&mut self) {
        self.close();
    }
}

/// What Codex says about our conversation.
enum Said {
    Answer(String),
    Piece(String),
    Done(String),
    Turn(String),
    Over(String),
}

struct Call {
    shared: Arc<Shared>,
    number: u64,
    queue: Arc<Mutex<Queue>>,
    stop: CancellationToken,
}

impl Call {
    fn tell(&self, n: News) {
        _ = self.shared.tell.send((self.number, n));
    }

    async fn run(self, names: Vec<String>) {
        // One call after the other: the last one may still be hanging up.
        let mut kept = tokio::select! {
            k = self.shared.kept.lock() => k,
            _ = self.stop.cancelled() => return,
        };
        let before = tokio::spawn(meter(self.shared.exact.wire.clone()));
        let (to, mut from) = mpsc::unbounded_channel();
        let mut asked = false;
        let dialled = tokio::select! {
            d = timeout(DIAL, self.dial(&mut kept, &names, &to, &mut from, &mut asked)) => Some(d.unwrap_or_else(|_| bail!("no answer"))),
            _ = self.stop.cancelled() => None,
        };
        match dialled {
            Some(Ok((peer, _listening))) => {
                let opened = Instant::now();
                self.tell(News::Opened);
                let lost = self.talk(&*peer, &mut from, kept.thread.as_deref().unwrap_or_default()).await;
                peer.close();
                if lost {
                    self.tell(News::Lost);
                }
                let seconds = opened.elapsed().as_secs_f32();
                self.tell(News::Used { seconds });
                self.hang_up(&kept).await;
                if let (Ok(Some(a)), Some(b)) = (before.await, meter(self.shared.exact.wire.clone()).await) {
                    // A new window in between would look like a gift.
                    if a.until == b.until {
                        self.tell(News::Burn { points: b.used - a.used, seconds });
                    }
                }
            }
            Some(Err(_)) => {
                let reset = meter(self.shared.exact.wire.clone()).await.filter(|m| m.used >= 100.0).map(|m| m.left());
                self.tell(News::Refused { reset });
                if asked {
                    self.hang_up(&kept).await;
                }
                // Perhaps it was the conversation.
                kept.thread = None;
            }
            None if asked => self.hang_up(&kept).await,
            None => {}
        }
        if kept.peer.is_none() {
            kept.peer = self.shared.exact.peers.prepare().await.ok();
        }
    }

    /// Gives back the open line, and the ear on the wire that must live as long as the call.
    async fn dial(
        &self,
        kept: &mut Kept,
        names: &[String],
        to: &mpsc::UnboundedSender<Said>,
        from: &mut mpsc::UnboundedReceiver<Said>,
        asked: &mut bool,
    ) -> Result<(Arc<dyn Peer>, Box<dyn Send + Sync>)> {
        let wire = &self.shared.exact.wire;
        if kept.calls >= CALLS {
            kept.thread = None;
        }
        let thread = match kept.thread.clone() {
            Some(t) => t,
            None => new_thread(&**wire).await?,
        };
        kept.calls = if kept.thread.is_some() { kept.calls + 1 } else { 1 };
        kept.thread = Some(thread.clone());
        let peer = match kept.peer.take() {
            Some(p) => p,
            None => self.shared.exact.peers.prepare().await?,
        };
        let (mine, to) = (thread.clone(), to.clone());
        let listening = wire.listen(Arc::new(move |method, params| {
            if params["threadId"] == mine.as_str()
                && let Some(s) = understand(method, params)
            {
                _ = to.send(s);
            }
        }));
        *asked = true;
        wire.ask("thread/realtime/start", start_params(&thread, &peer.offer(), names)).await?;
        loop {
            match from.recv().await.context("the line is gone")? {
                Said::Answer(sdp) => {
                    peer.connect(&sdp).await?;
                    return Ok((peer, listening));
                }
                Said::Over(why) => bail!("{why}"),
                _ => {}
            }
        }
    }

    /// Sends 20 ms every 20 ms and passes the words on. True = the call ended by itself.
    async fn talk(&self, peer: &dyn Peer, from: &mut mpsc::UnboundedReceiver<Said>, thread: &str) -> bool {
        let mut faster = Faster::new(self.shared.catch_up);
        let mut beat = interval(Duration::from_millis(20));
        // After a hiccup the missing packets follow at once: the call counts packets, not time.
        beat.set_missed_tick_behavior(MissedTickBehavior::Burst);
        loop {
            tokio::select! {
                biased;
                _ = self.stop.cancelled() => return false,
                said = from.recv() => match said {
                    Some(Said::Piece(p)) => self.tell(News::Piece(p)),
                    Some(Said::Done(t)) => self.tell(News::Done(t)),
                    // The voice wants to hand work to Codex. Nobody asked for that.
                    Some(Said::Turn(turn)) => self.interrupt(thread, turn),
                    Some(Said::Answer(_)) => {}
                    Some(Said::Over(_)) | None => return true,
                },
                _ = beat.tick() => {
                    let (packet, sent, too_long) = self.next_packet(&mut faster);
                    // Silence is made here. The room is only heard while somebody speaks to Glider.
                    peer.send(&packet.unwrap_or([0; PACKET]));
                    if sent {
                        self.tell(News::Sent);
                    }
                    if too_long || peer.is_over() {
                        return true;
                    }
                }
            }
        }
    }

    fn next_packet(&self, faster: &mut Faster) -> (Option<[i16; PACKET]>, bool, bool) {
        let mut q = hold(&self.queue);
        let before = q.sound.len();
        let whole = q.mark.is_some();
        let packet = faster.next(&mut q.sound, whole);
        let gone = before - q.sound.len();
        q.mark = q.mark.map(|m| m.saturating_sub(gone));
        let sent = q.mark == Some(0);
        if sent {
            q.mark = None;
        }
        (packet, sent, q.too_long)
    }

    fn interrupt(&self, thread: &str, turn: String) {
        let (wire, thread) = (self.shared.exact.wire.clone(), thread.to_string());
        tokio::spawn(async move { _ = timeout(POLITE, wire.ask("turn/interrupt", json!({"threadId": thread, "turnId": turn}))).await });
    }

    async fn hang_up(&self, kept: &Kept) {
        if let Some(thread) = &kept.thread {
            _ = timeout(POLITE, self.shared.exact.wire.ask("thread/realtime/stop", json!({"threadId": thread}))).await;
        }
    }
}

fn understand(method: &str, p: &Value) -> Option<Said> {
    let text = |name: &str| p[name].as_str().unwrap_or_default().to_string();
    let user = p["role"] == "user";
    match method {
        "thread/realtime/sdp" => Some(Said::Answer(text("sdp"))),
        "thread/realtime/transcript/delta" if user => Some(Said::Piece(text("delta"))),
        "thread/realtime/transcript/done" if user => Some(Said::Done(text("text"))),
        "turn/started" => Some(Said::Turn(p["turn"]["id"].as_str()?.to_string())),
        "thread/realtime/error" => Some(Said::Over(text("message"))),
        "thread/realtime/closed" => Some(Said::Over(text("reason"))),
        _ => None,
    }
}

/// The ear's own conversation. It can do nothing and knows nothing.
async fn new_thread(wire: &dyn Wire) -> Result<String> {
    let mut params = json!({
        "model": "gpt-6-luna", "cwd": empty_folder()?, "sandbox": "read-only", "approvalPolicy": "never", "ephemeral": true,
        "environments": [], "dynamicTools": [], "config": crate::bare(), "baseInstructions": "Reply with one dot.",
    });
    let mut answer = wire.ask("thread/start", params.clone()).await;
    if let Err(ChatError::Other(_)) = answer {
        // Not every version takes a conversation that is not kept together with a call.
        params["ephemeral"] = false.into();
        answer = wire.ask("thread/start", params).await;
    }
    Ok(answer?["thread"]["id"].as_str().context("Codex gave no conversation")?.to_string())
}

fn start_params(thread: &str, offer: &str, names: &[String]) -> Value {
    let mut p = json!({
        "threadId": thread, "version": "v3", "outputModality": "audio", "transport": {"type": "webrtc", "sdp": offer},
        "clientManagedHandoffs": true, "includeStartupContext": false, "delegationAckFiller": false,
        "flushTranscriptTailOnSessionEnd": false, "prompt": PROMPT,
    });
    if !names.is_empty() {
        let names = names.iter().take(250).map(String::as_str).collect::<Vec<_>>().join(", ");
        p["initialItems"] = json!([{"role": "user", "text": format!("Words you may hear: {names}")}]);
    }
    p
}

/// The five-hour allowance of the plan.
struct Meter {
    /// 0 to 100.
    used: f32,
    /// Unix time at which it starts anew.
    until: i64,
}

impl Meter {
    fn left(&self) -> f64 {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |t| t.as_secs_f64());
        (self.until as f64 - now).max(60.0)
    }
}

async fn meter(wire: Arc<dyn Wire>) -> Option<Meter> {
    let answer = timeout(POLITE, wire.ask("account/rateLimits/read", json!({}))).await.ok()?.ok()?;
    let window = &answer["rateLimits"]["primary"];
    Some(Meter { used: window["usedPercent"].as_f64()? as f32, until: window["resetsAt"].as_i64()? })
}
