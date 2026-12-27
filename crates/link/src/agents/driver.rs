//! Runs one agent program and does all the waiting. What the program says, and what
//! must be said to it, is decided in the three small files next to this one, which
//! never wait for anything.

use std::collections::{HashMap, VecDeque};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::FutureExt;
use glider_core::{Agent, AgentNews, ChatError, Picture, Stop};
use serde_json::Value;
use tokio::io::AsyncRead;
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet, spawn_blocking};
use tokio::time::timeout;
use tokio_util::task::AbortOnDropHandle;

use super::ask::{Asker, Counter, Reply, Wish};
use super::pulse::Pulse;
use super::speech;
use crate::child::{Child, Program, Started};
use crate::lines::{self, Line, Lines};
use crate::wording;

/// Agents are big programs. The first start after an update can take long.
const START: Duration = Duration::from_secs(90);
/// How long a stopped agent gets to come to rest before it is ended.
const SETTLE: Duration = Duration::from_secs(3);
/// How much of a lost conversation is told again.
const REMEMBERED: usize = 6;
const REMEMBERED_LETTERS: usize = 1500;
/// A plain model that works without a word for so long is reported as working.
const STILL_THERE: Duration = Duration::from_secs(5);

/// These words are in the [`ChatError::Other`] of an agent whose program ended without being told to. A new
/// conversation starts the program again.
pub const CLOSED_BY_ITSELF: &str = "closed by itself";

/// Whether the program behind an agent has ended without being told to.
pub fn has_closed(e: &ChatError) -> bool {
    matches!(e, ChatError::Other(words) if words.contains(CLOSED_BY_ITSELF))
}

/// Something to do, because of what the program said.
#[derive(Debug, PartialEq)]
pub enum Step {
    Say(Value),
    News(AgentNews),
    /// The user must decide. The answer goes to [`Tongue::answer`] with the same key.
    Ask { key: String, wish: Wish },
    /// The program took the question with this key back.
    Withdraw(String),
    /// The greeting is over.
    Ready,
    /// The request is finished. During the greeting: it can't work.
    Done(Result<String, ChatError>),
}

/// How to talk to one kind of agent.
pub trait Tongue: Send + Sync {
    /// The first thing to say. The program is ready when [`Step::Ready`] comes back.
    fn hello(&mut self) -> Vec<Step>;
    fn ask(&mut self, text: &str, pictures: &[Picture]) -> Vec<Step>;
    fn hear(&mut self, said: Value) -> Vec<Step>;
    fn answer(&mut self, key: &str, reply: Reply) -> Vec<Step>;
    /// More words from the user for the request that is running.
    fn steer(&mut self, more: &str) -> Vec<Step>;
    /// Ends the running request, and says no to everything it was still asking.
    fn stop(&mut self) -> Vec<Step>;
    /// What to tell a user who is signed out.
    fn sign_in(&self) -> String;
}

/// A program, and how to talk to it.
pub type Speaker = (Program, Box<dyn Tongue>);

/// Everything needed to start one agent, as often as necessary.
pub struct Recipe {
    /// "Claude Code"
    pub name: String,
    /// Looks for the program again each time, because updates move programs.
    pub make: Box<dyn Fn() -> Result<Speaker, ChatError> + Send + Sync>,
}

/// Passes more words to a request that is already running, without starting over.
#[derive(Clone, Default)]
pub struct Steer(Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>);

impl Steer {
    /// False if no request is running. The words are then a new request.
    pub fn say(&self, more: impl Into<String>) -> bool {
        self.lock().as_ref().is_some_and(|open| open.send(more.into()).is_ok())
    }

    fn open(&self) -> mpsc::UnboundedReceiver<String> {
        let (tell, more) = mpsc::unbounded_channel();
        *self.lock() = Some(tell);
        more
    }

    /// Words that came at the very last moment, or None, and then no more can come.
    fn close(&self, more: &mut mpsc::UnboundedReceiver<String>) -> Option<String> {
        let mut open = self.lock();
        let last = more.try_recv().ok();
        if last.is_none() {
            *open = None;
        }
        last
    }

    fn lock(&self) -> MutexGuard<'_, Option<mpsc::UnboundedSender<String>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One agent of the user, as Glider sees it.
pub struct Driver {
    recipe: Arc<Recipe>,
    asker: Arc<dyn Asker>,
    steer: Steer,
    pulse: Pulse,
    next: Next,
    past: Past,
    /// The caller keeps the conversation itself. A program that was started again is not told
    /// what went before; the caller hears [`ChatError::Full`] instead.
    plain: bool,
    /// The program knows something of this conversation.
    knows: bool,
}

/// The program for the next request.
enum Next {
    Nothing,
    /// On its way: it is being started, or comes to rest after it was stopped.
    Coming(Task),
    Here(Box<Session>),
}

/// Ends when nobody is interested any more.
type Task = AbortOnDropHandle<Result<Session, ChatError>>;

impl Driver {
    /// Begins to start the program right away, if it can, so that it is ready when the
    /// first request comes.
    pub fn new(recipe: Recipe, asker: Arc<dyn Asker>) -> Driver {
        let recipe = Arc::new(recipe);
        let pulse = Pulse::default();
        let next = if Handle::try_current().is_ok() { Next::Coming(start(&recipe, &pulse)) } else { Next::Nothing };
        Driver { recipe, asker, steer: Steer::default(), pulse, next, past: Past::default(), plain: false, knows: false }
    }

    /// For somebody who leads the conversation and wants to hear when it was lost.
    pub fn plain(recipe: Recipe, asker: Arc<dyn Asker>) -> Driver {
        Driver { plain: true, ..Driver::new(recipe, asker) }
    }

    /// Waits until the program is ready for a request.
    pub async fn warm(&mut self) -> Result<(), ChatError> {
        let session = self.session().await?;
        self.next = Next::Here(Box::new(session));
        Ok(())
    }

    pub fn steer(&self) -> Steer {
        self.steer.clone()
    }

    pub fn pulse(&self) -> Pulse {
        self.pulse.clone()
    }

    /// The running program. One that has ended since the last request is started again.
    async fn session(&mut self) -> Result<Session, ChatError> {
        // A failure from before this request is old news. In the meantime the user may
        // have signed in, or installed what was missing.
        if matches!(&self.next, Next::Coming(task) if task.is_finished())
            && let Ok(session) = self.arrival().await
        {
            self.next = Next::Here(Box::new(session));
        }
        for _ in 0..2 {
            let session = match std::mem::replace(&mut self.next, Next::Nothing) {
                Next::Here(session) => *session,
                Next::Coming(task) => {
                    self.next = Next::Coming(task);
                    self.arrival().await?
                }
                Next::Nothing => {
                    self.next = Next::Coming(start(&self.recipe, &self.pulse));
                    self.arrival().await?
                }
            };
            if session.is_open() {
                return Ok(session);
            }
        }
        Err(ChatError::Other(format!("{} {CLOSED_BY_ITSELF} each time it was started.", self.recipe.name)))
    }

    /// Waits for the program that is on its way. It stays there while we wait, so
    /// nothing is lost if the user stops waiting.
    async fn arrival(&mut self) -> Result<Session, ChatError> {
        let Next::Coming(task) = &mut self.next else { return Err(ChatError::Stopped) };
        let came = task.await;
        self.next = Next::Nothing;
        came.unwrap_or_else(|_| Err(cannot_start(&self.recipe.name, "")))
    }
}

impl Driver {
    /// The same as `ask` with as many pictures as wanted.
    pub async fn show(
        &mut self,
        text: String,
        pictures: Vec<Picture>,
        news: &mut (dyn FnMut(AgentNews) + Send),
        stop: &Stop,
    ) -> Result<String, ChatError> {
        // A turn has no end of its own, because some things take time. This tells how long it has been silent.
        let _working = self.pulse.work();
        let session = tokio::select! {
            biased;
            _ = stop.cancelled() => return Err(ChatError::Stopped),
            session = self.session() => session?,
        };
        if self.plain && session.fresh && std::mem::take(&mut self.knows) {
            self.next = Next::Here(Box::new(session));
            return Err(ChatError::Full);
        }
        let words = if session.fresh && !self.plain { self.past.tell(&text) } else { text.clone() };
        let more = self.steer.open();
        let mut turn = Turn { driver: self, session: Some(session), more, asked: text };
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => return Err(ChatError::Stopped),
            result = turn.run(&words, &pictures, news) => result,
        };
        turn.finish(&result);
        result
    }
}

#[async_trait]
impl Agent for Driver {
    async fn ask(&mut self, text: String, picture: Option<Picture>, news: &mut (dyn FnMut(AgentNews) + Send), stop: &Stop) -> Result<String, ChatError> {
        self.show(text, picture.into_iter().collect(), news, stop).await
    }
}

/// One request. However it ends, also when the caller just walks away, the program is
/// brought to rest in the background and is there for the next request.
struct Turn<'a> {
    driver: &'a mut Driver,
    session: Option<Session>,
    more: mpsc::UnboundedReceiver<String>,
    asked: String,
}

impl Turn<'_> {
    async fn run(&mut self, words: &str, pictures: &[Picture], news: &mut (dyn FnMut(AgentNews) + Send)) -> Result<String, ChatError> {
        let Some(session) = &mut self.session else { return Err(ChatError::Stopped) };
        let counter = Arc::new(Counter::new(self.driver.asker.clone()));
        // Dropped with everything in it when this function ends, which takes the
        // questions off the screen.
        let mut questions: JoinSet<(String, Reply)> = JoinSet::new();
        let mut open: HashMap<String, AbortHandle> = HashMap::new();
        session.fresh = false;
        session.catch_up()?;
        let (pulse, plain) = (self.driver.pulse.clone(), self.driver.plain);
        let mut told = Instant::now();
        let mut steps = session.tongue.ask(words, pictures);
        loop {
            let mut finished = None;
            for step in std::mem::take(&mut steps) {
                match step {
                    Step::Say(what) => session.say(&what),
                    Step::News(what) => {
                        told = Instant::now();
                        news(what);
                    }
                    Step::Ask { key, wish } => {
                        let (counter, same) = (counter.clone(), key.clone());
                        // Whatever goes wrong while asking, the program must get an answer.
                        let asking = async move { AssertUnwindSafe(counter.put(wish)).catch_unwind().await.unwrap_or(Reply::No) };
                        let task = questions.spawn(async move { (same, asking.await) });
                        open.insert(key, task);
                    }
                    Step::Withdraw(key) => {
                        if let Some(task) = open.remove(&key) {
                            task.abort();
                        }
                    }
                    Step::Ready => {}
                    Step::Done(result) => finished = Some(result),
                }
            }
            pulse.questions(open.len());
            if let Some(result) = finished {
                match self.driver.steer.close(&mut self.more) {
                    Some(more) => {
                        note(&mut self.asked, &more);
                        steps = session.tongue.ask(&more, &[]);
                    }
                    None => return result,
                }
                continue;
            }
            steps = tokio::select! {
                Some(more) = self.more.recv() => {
                    note(&mut self.asked, &more);
                    session.tongue.steer(&more)
                }
                Some(answered) = questions.join_next() => match answered {
                    Ok((key, reply)) if open.remove(&key).is_some() => session.tongue.answer(&key, reply),
                    // Taken back in the meantime.
                    _ => Vec::new(),
                },
                said = session.hear() => match said {
                    Some(said) => {
                        let steps = session.tongue.hear(said);
                        // It thinks without telling what. Whoever waits must not take that for silence.
                        if plain && told.elapsed() >= STILL_THERE && !steps.iter().any(|s| matches!(s, Step::News(_))) {
                            told = Instant::now();
                            news(AgentNews::Doing(String::new()));
                        }
                        steps
                    }
                    None => return Err(session.why_closed().await),
                },
            };
        }
    }

    fn finish(&mut self, result: &Result<String, ChatError>) {
        let session = self.session.take().filter(Session::is_open);
        match result {
            Ok(answer) => self.driver.past.add(&self.asked, answer),
            // After signing in, or whatever else it takes, the user may just say "again".
            Err(e) => self.driver.past.add(&self.asked, &format!("(This was not done: {e})")),
        }
        // With these the program is well and only has to wait. After all other troubles
        // a new start helps, for example when the conversation got too long.
        let well = matches!(result, Ok(_) | Err(ChatError::Busy(_) | ChatError::Money(_) | ChatError::Offline(_) | ChatError::Stopped));
        if let Err(ChatError::Full) = result {
            // The caller knows now.
            self.driver.knows = false;
        }
        if let Some(session) = session.filter(|_| well) {
            self.driver.knows = true;
            self.driver.next = Next::Here(Box::new(session));
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.driver.steer.lock() = None;
        // Still here only if nobody waited for the end.
        let Some(session) = self.session.take() else { return };
        self.driver.past.add(&self.asked, "(The user stopped this before it was done.)");
        self.driver.knows = true;
        if session.is_open() && Handle::try_current().is_ok() {
            self.driver.next = Next::Coming(settle(session, self.driver.recipe.clone(), self.driver.pulse.clone()));
        }
    }
}

/// The words the user added belong to what they asked for.
fn note(asked: &mut String, more: &str) {
    asked.push('\n');
    asked.push_str(more);
}

fn start(recipe: &Arc<Recipe>, pulse: &Pulse) -> Task {
    Task::new(tokio::spawn(Session::start(recipe.clone(), pulse.clone())))
}

/// Brings a stopped program to rest. If it does not listen, it is ended, and a new one
/// is started in its place.
fn settle(mut session: Session, recipe: Arc<Recipe>, pulse: Pulse) -> Task {
    Task::new(tokio::spawn(async move {
        if let Ok(true) = timeout(SETTLE, session.rest()).await {
            return Ok(session);
        }
        drop(session);
        Session::start(recipe, pulse).await
    }))
}

/// One running program.
struct Session {
    name: String,
    child: Child,
    tongue: Box<dyn Tongue>,
    heard: mpsc::Receiver<Line>,
    out: mpsc::UnboundedSender<Vec<u8>>,
    /// Nothing was asked yet, so it knows nothing of what was said before.
    fresh: bool,
}

impl Session {
    async fn start(recipe: Arc<Recipe>, pulse: Pulse) -> Result<Session, ChatError> {
        let same = recipe.clone();
        // Looking through all folders and starting a big program can take a while.
        let started = spawn_blocking(move || {
            let (program, tongue) = (same.make)()?;
            Ok((program.start().map_err(|e| cannot_start(&same.name, &e.to_string()))?, tongue))
        });
        let (Started { child, into, out }, tongue) = started.await.unwrap_or_else(|_| Err(cannot_start(&recipe.name, "")))?;
        let (say, queue) = mpsc::unbounded_channel();
        let (tell, heard) = mpsc::channel(256);
        tokio::spawn(lines::write_all(into, queue));
        tokio::spawn(read_all(out, tell, pulse));
        let mut session = Session { name: recipe.name.clone(), child, tongue, heard, out: say, fresh: true };
        match timeout(START, session.greet()).await {
            Ok(Ok(())) => Ok(session),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(ChatError::Other(format!("{} did not answer within {} seconds.", recipe.name, START.as_secs()))),
        }
    }

    async fn greet(&mut self) -> Result<(), ChatError> {
        let mut steps = self.tongue.hello();
        loop {
            match self.alone(steps) {
                Some(Step::Done(Err(e))) => return Err(e),
                Some(Step::Ready) => return Ok(()),
                _ => {}
            }
            steps = match self.hear().await {
                Some(said) => self.tongue.hear(said),
                None => return Err(self.why_closed().await),
            };
        }
    }

    /// Stops what it is doing. True once it has come to rest, false if it closed.
    async fn rest(&mut self) -> bool {
        let mut steps = self.tongue.stop();
        while !matches!(self.alone(steps), Some(Step::Done(_))) {
            steps = match self.hear().await {
                Some(said) => self.tongue.hear(said),
                None => return false,
            };
        }
        true
    }

    /// Takes in what it said while nobody asked it anything. Otherwise something old
    /// could be taken for the answer to the next request. Fails if it had to say that it
    /// can't work, for example because Glider's tools did not start.
    fn catch_up(&mut self) -> Result<(), ChatError> {
        while let Ok(line) = self.heard.try_recv() {
            let Line::Json(said) = line else { continue };
            let steps = self.tongue.hear(said);
            if let Some(Step::Done(Err(e))) = self.alone(steps) {
                return Err(e);
            }
        }
        Ok(())
    }

    /// Does these steps while no request is running. Gives the one that ends the waiting.
    fn alone(&mut self, mut steps: Vec<Step>) -> Option<Step> {
        let mut end = None;
        while !steps.is_empty() {
            for step in std::mem::take(&mut steps) {
                match step {
                    Step::Say(what) => self.say(&what),
                    // Nobody has asked for anything, so there is nothing to agree to.
                    Step::Ask { key, .. } => steps.extend(self.tongue.answer(&key, Reply::No)),
                    Step::Ready | Step::Done(_) => end = end.or(Some(step)),
                    Step::News(_) | Step::Withdraw(_) => {}
                }
            }
        }
        end
    }

    fn is_open(&self) -> bool {
        !self.heard.is_closed() && !self.child.has_failed()
    }

    fn say(&self, what: &Value) {
        if let Ok(line) = lines::line(what) {
            // It fails only when the program is gone, which `hear` notices as well.
            let _ = self.out.send(line);
        }
    }

    /// The next message. None once the program has closed. Lines that are no messages
    /// are skipped: warnings of all sorts end up there.
    async fn hear(&mut self) -> Option<Value> {
        loop {
            let line = tokio::select! {
                biased;
                line = self.heard.recv() => line?,
                _ = self.child.failed() => return None,
            };
            if let Line::Json(said) = line {
                return Some(said);
            }
        }
    }

    async fn why_closed(&self) -> ChatError {
        let (words, sign_in) = (self.child.last_words().await, self.tongue.sign_in());
        match speech::trouble(&words, &sign_in) {
            // Nothing Glider knows. It stopped, and that is all there is to say.
            ChatError::Other(said) if said != sign_in => ChatError::Other(format!("{} {CLOSED_BY_ITSELF}. {words}", self.name)),
            known => known,
        }
    }
}

fn cannot_start(name: &str, why: &str) -> ChatError {
    ChatError::Other(format!("Glider could not start {name}. {why}").trim().to_string())
}

/// Reads whatever the program says, also while nobody asks it anything. Otherwise it
/// would hang as soon as Windows' own buffer is full.
async fn read_all(out: impl AsyncRead + Unpin, tell: mpsc::Sender<Line>, pulse: Pulse) {
    let mut lines = Lines::new(out);
    while let Ok(Some(line)) = lines.next().await {
        pulse.beat();
        if tell.send(line).await.is_err() {
            return;
        }
    }
}

/// The last things that were said, for a program that had to be started again.
#[derive(Default)]
struct Past(VecDeque<(String, String)>);

impl Past {
    fn add(&mut self, asked: &str, answer: &str) {
        let short = |s: &str| wording::cut(s.trim(), REMEMBERED_LETTERS);
        self.0.push_back((short(asked), short(answer)));
        if self.0.len() > REMEMBERED {
            self.0.pop_front();
        }
    }

    /// The new request, with what went before if there was anything.
    fn tell(&self, text: &str) -> String {
        if self.0.is_empty() {
            return text.to_string();
        }
        let before: Vec<String> = self.0.iter().map(|(asked, answer)| format!("User: {asked}\nYou: {answer}")).collect();
        format!(
            "[This conversation began in a session that has ended. The last things that were said:\n\n{}\n\nGo on from there. The user now says:]\n\n{text}",
            before.join("\n\n")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_start_is_told_what_was_said() {
        let mut past = Past::default();
        assert_eq!(past.tell("hi"), "hi");
        for i in 0..10 {
            past.add(&format!("question {i}"), &format!("answer {i} {}", "x".repeat(5000)));
        }
        let told = past.tell("and now?");
        assert!(!told.contains("question 3") && told.contains("question 4") && told.contains("answer 9"));
        assert!(told.ends_with("The user now says:]\n\nand now?") && told.len() < 10_000);
    }

    #[test]
    fn words_reach_a_running_request_or_are_given_back() {
        let steer = Steer::default();
        assert!(!steer.say("nobody listens"));
        let mut more = steer.open();
        assert!(steer.clone().say("the other one"));
        assert_eq!(steer.close(&mut more).as_deref(), Some("the other one"));
        assert!(steer.say("again"));
        assert_eq!(steer.close(&mut more).as_deref(), Some("again"));
        assert_eq!(steer.close(&mut more), None);
        assert!(!steer.say("too late"));
    }
}
