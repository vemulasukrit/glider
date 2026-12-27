//! The line to the user's own Codex program: a hidden child that speaks lines of JSON. It is started with the
//! first question and not before. Its sign-in is its own business; Glider never sees or stores it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use glider_core::{ChatError, Wire};
use glider_link::child::{Child, Program, Started};
use glider_link::lines::{self, Lines};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

use crate::hold;

const PATIENCE: Duration = Duration::from_secs(20);

type Listener = Arc<dyn Fn(&str, &Value) + Send + Sync>;
type Answer = Result<Value, ChatError>;

/// The user's Codex program. `path` is `codex.exe` or `codex.cmd`.
pub fn codex(path: PathBuf) -> Arc<dyn Wire> {
    Arc::new(Codex { path, line: Default::default(), ears: Default::default(), next: AtomicU64::new(1) })
}

/// Codex works inside a folder and reads what lies there. This one holds nothing.
pub(crate) fn empty_folder() -> std::io::Result<PathBuf> {
    let folder = std::env::temp_dir().join("glider-ear");
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// For a conversation that needs none of the user's apps, plugins and tools. With them it takes 15 to 45 seconds until
/// Codex begins, and without them one to three.
pub fn bare() -> Value {
    json!({"mcp_servers": {}, "web_search": "disabled",
        "features": {"apps": false, "plugins": false, "skills": false, "shell_tool": false, "multi_agent": false, "hooks": false}})
}

struct Codex {
    path: PathBuf,
    line: tokio::sync::Mutex<Option<Arc<Line>>>,
    ears: Arc<Mutex<HashMap<u64, Listener>>>,
    next: AtomicU64,
}

/// One running child.
struct Line {
    /// Finished lines.
    out: mpsc::UnboundedSender<Vec<u8>>,
    waiting: Arc<Mutex<Waiting>>,
}

impl Line {
    /// Never waits. It fails only when the program is gone, and then `over` tells everybody.
    fn say(&self, what: &Value) {
        if let Ok(line) = lines::line(what) {
            _ = self.out.send(line);
        }
    }
}

#[derive(Default)]
struct Waiting {
    answers: HashMap<u64, oneshot::Sender<Answer>>,
    over: bool,
}

/// Stops listening when it is dropped.
struct Ear(Weak<Mutex<HashMap<u64, Listener>>>, u64);

impl Drop for Ear {
    fn drop(&mut self) {
        if let Some(ears) = self.0.upgrade() {
            hold(&ears).remove(&self.1);
        }
    }
}

#[async_trait]
impl Wire for Codex {
    async fn ask(&self, method: &str, params: Value) -> Answer {
        let line = self.line().await?;
        self.send(&line, method, params).await
    }

    fn listen(&self, to: Listener) -> Box<dyn Send + Sync> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        hold(&self.ears).insert(id, to);
        Box::new(Ear(Arc::downgrade(&self.ears), id))
    }
}

impl Codex {
    /// The running child, or a new one if there is none.
    async fn line(&self) -> Result<Arc<Line>, ChatError> {
        let mut now = self.line.lock().await;
        if let Some(l) = now.as_ref().filter(|l| !hold(&l.waiting).over) {
            return Ok(l.clone());
        }
        let line = Arc::new(self.start()?);
        self.greet(&line).await?;
        *now = Some(line.clone());
        Ok(line)
    }

    fn start(&self) -> Result<Line, ChatError> {
        let folder = empty_folder().map_err(|e| ChatError::Other(format!("There is no room for Codex on the disk: {e}.")))?;
        let program = Program { path: self.path.clone(), args: vec!["app-server".into()], folder: Some(folder), ..Program::default() };
        let Started { child, into, out } = program.start().map_err(|e| ChatError::Other(format!("Codex could not be started: {e}.")))?;
        Ok(connect(out, into, self.ears.clone(), Some(child)))
    }

    async fn greet(&self, line: &Line) -> Result<(), ChatError> {
        let me = json!({"name": "glider", "title": "Glider", "version": env!("CARGO_PKG_VERSION")});
        // Voice calls belong to the part of Codex that may still change.
        self.send(line, "initialize", json!({"clientInfo": me, "capabilities": {"experimentalApi": true}})).await?;
        line.say(&json!({"method": "initialized"}));
        Ok(())
    }

    async fn send(&self, line: &Line, method: &str, params: Value) -> Answer {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tell, answer) = oneshot::channel();
        {
            let mut w = hold(&line.waiting);
            if w.over {
                return Err(gone());
            }
            w.answers.insert(id, tell);
        }
        line.say(&json!({"id": id, "method": method, "params": params}));
        match timeout(PATIENCE, answer).await {
            Ok(a) => a.unwrap_or_else(|_| Err(gone())),
            Err(_) => {
                hold(&line.waiting).answers.remove(&id);
                Err(ChatError::Offline("Codex did not answer.".into()))
            }
        }
    }
}

fn gone() -> ChatError {
    ChatError::Offline("Codex has stopped.".into())
}

/// Reads and writes until either side is gone, or until the program has come to a bad end. Then the program
/// and everything it has started ends too.
fn connect(
    from: impl AsyncRead + Unpin + Send + 'static,
    to: impl AsyncWrite + Unpin + Send + 'static,
    ears: Arc<Mutex<HashMap<u64, Listener>>>,
    child: Option<Child>,
) -> Line {
    let (out, queue) = mpsc::unbounded_channel::<Vec<u8>>();
    let waiting = Arc::<Mutex<Waiting>>::default();
    let (w, reply) = (waiting.clone(), out.downgrade());
    tokio::spawn(async move {
        // Reading and writing never wait for each other. Otherwise two sides that both have a lot to say
        // could block each other for ever.
        tokio::select! {
            // Ends when nobody holds this line any more. Its input closes, and it goes.
            _ = lines::write_all(to, queue) => {}
            _ = read_all(from, &w, &ears, &reply) => {}
            // What it has started may hold its output open for ever, so its end alone tells nothing.
            _ = failed(child.as_ref()) => {}
        }
        {
            let mut w = hold(&w);
            w.over = true;
            w.answers.drain().for_each(|(_, a)| _ = a.send(Err(gone())));
        }
        if let Some(child) = child {
            child.farewell().await;
        }
    });
    Line { out, waiting }
}

async fn read_all(
    from: impl AsyncRead + Unpin,
    waiting: &Mutex<Waiting>,
    ears: &Mutex<HashMap<u64, Listener>>,
    reply: &mpsc::WeakUnboundedSender<Vec<u8>>,
) {
    let mut all = Lines::new(from);
    while let Ok(Some(l)) = all.next().await {
        // Anything that is not JSON is a note for people.
        if let lines::Line::Json(said) = l
            && let Some(answer) = heard(said, waiting, ears)
            && let (Some(reply), Ok(line)) = (reply.upgrade(), lines::line(&answer))
        {
            _ = reply.send(line);
        }
    }
}

async fn failed(child: Option<&Child>) {
    match child {
        Some(c) => c.failed().await,
        None => std::future::pending().await,
    }
}

/// One line from Codex. Gives back what must be answered.
fn heard(mut said: Value, waiting: &Mutex<Waiting>, ears: &Mutex<HashMap<u64, Listener>>) -> Option<Value> {
    if let Some(method) = said["method"].as_str() {
        if !said["id"].is_null() {
            // The ear may do nothing, so every question of Codex gets the same answer.
            return Some(json!({"id": said["id"], "error": {"code": -32601, "message": "Glider's ear does nothing but listen."}}));
        }
        let all: Vec<Listener> = hold(ears).values().cloned().collect();
        all.iter().for_each(|to| to(method, &said["params"]));
        return None;
    }
    let tell = hold(waiting).answers.remove(&said["id"].as_u64()?)?;
    _ = tell.send(if said["error"].is_null() { Ok(said["result"].take()) } else { Err(trouble(&said["error"])) });
    None
}

fn trouble(error: &Value) -> ChatError {
    let words = error["message"].as_str().unwrap_or("Codex refused.").to_string();
    let small = words.to_lowercase();
    if small.contains("usage limit") || small.contains("rate limit") {
        ChatError::Money(words)
    } else if small.contains("unauthorized") || small.contains("log in") || small.contains("sign in") {
        ChatError::Key(words)
    } else {
        ChatError::Other(words)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    use super::*;

    fn wire(line: Line, ears: Arc<Mutex<HashMap<u64, Listener>>>) -> Codex {
        Codex { path: "nowhere".into(), line: tokio::sync::Mutex::new(Some(Arc::new(line))), ears, next: AtomicU64::new(1) }
    }

    /// A pretend Codex in memory. No program is started.
    #[tokio::test]
    async fn questions_answers_and_messages_find_their_way() {
        let (near, far) = tokio::io::duplex(4096);
        let (from, to) = tokio::io::split(near);
        let ears = Arc::<Mutex<HashMap<u64, Listener>>>::default();
        let c = wire(connect(from, to, ears.clone(), None), ears);
        let (told, mut messages) = mpsc::unbounded_channel();
        let ear = c.listen(Arc::new(move |m, p| _ = told.send((m.to_string(), p.clone()))));

        let other = tokio::spawn(async move {
            let (from, mut to) = tokio::io::split(far);
            let mut lines = BufReader::new(from).lines();
            let mut next = async || serde_json::from_str::<Value>(&lines.next_line().await.unwrap().unwrap()).unwrap();
            let (a, b) = (next().await, next().await);
            let text = format!(
                "a note\n{}\n{}\n{}\n{}\n",
                json!({"method": "thread/realtime/closed", "params": {"threadId": "t"}}),
                json!({"id": 99, "method": "item/commandExecution/requestApproval", "params": {}}),
                json!({"id": b["id"], "error": {"code": 1, "message": "You've hit your usage limit."}}),
                json!({"id": a["id"], "result": {"you": a["method"]}}),
            );
            to.write_all(text.as_bytes()).await.unwrap();
            next().await
        });
        let (a, b) = tokio::join!(c.ask("one", json!({})), c.ask("two", json!({})));
        assert_eq!(a.unwrap()["you"], "one");
        assert!(matches!(b, Err(ChatError::Money(_))));
        assert_eq!(messages.recv().await.unwrap().0, "thread/realtime/closed");
        let no = other.await.unwrap();
        assert_eq!((no["id"].as_u64(), no["error"]["code"].as_i64()), (Some(99), Some(-32601)));

        drop(ear);
        assert!(hold(&c.ears).is_empty());
        // The other side is gone now: nobody waits for ever.
        assert!(matches!(c.ask("three", json!({})).await, Err(ChatError::Offline(_) | ChatError::Other(_))));
    }

    /// Both sides have more to say than fits into the pipe, and neither listens before it is done.
    #[tokio::test]
    async fn reading_and_writing_do_not_block_each_other() {
        let (near, mut far) = tokio::io::duplex(256);
        let (from, to) = tokio::io::split(near);
        let ears = Arc::<Mutex<HashMap<u64, Listener>>>::default();
        let c = wire(connect(from, to, ears.clone(), None), ears);
        let other = tokio::spawn(async move {
            let note = format!("{}\n", json!({"method": "note", "params": "x".repeat(1_000)}));
            for _ in 0..50 {
                far.write_all(note.as_bytes()).await.unwrap();
            }
            let mut far = BufReader::new(far);
            let mut line = String::new();
            far.read_line(&mut line).await.unwrap();
            let asked: Value = serde_json::from_str(&line).unwrap();
            far.write_all(format!("{}\n", json!({"id": asked["id"], "result": line.len()})).as_bytes()).await.unwrap();
            far
        });
        let answer = timeout(Duration::from_secs(10), c.ask("much", json!({"text": "y".repeat(20_000)}))).await;
        assert!(answer.expect("they wait for each other").unwrap().as_u64().unwrap() > 20_000);
        other.await.unwrap();
    }

    /// A pretend `codex.cmd` starts a helper of its own that would go on for a minute. Like the real one, it is
    /// not one program but several.
    #[tokio::test]
    async fn everything_codex_has_started_ends_with_it() {
        let folder = std::env::temp_dir().join(format!("glider-codex-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (program, sign) = (folder.join("codex.cmd"), folder.join("helper"));
        // The first question has the number 1 and the second one 2. The second is not read, because `set /p` loses
        // lines that come together. The answer comes two seconds later instead.
        let script = "@echo off\r\nset /p a=\r\necho {\"id\":1,\"result\":{}}\r\n\
                      start /b ping -n 60 127.0.0.1 > \"%~dp0helper\"\r\nping -n 3 127.0.0.1 > nul\r\n\
                      echo {\"id\":2,\"result\":\"%1\"}\r\nping -n 60 127.0.0.1 > nul\r\n";
        std::fs::write(&program, script).unwrap();
        // Nobody else can write into the file as long as the helper runs.
        let runs = || std::fs::File::options().append(true).open(&sign).is_err();
        let c = codex(program);
        assert_eq!(c.ask("anything", json!({})).await.unwrap(), "app-server");
        for _ in 0..500 {
            if sign.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(sign.exists() && runs(), "the helper never started, so this proves nothing");
        drop(c);
        let began = std::time::Instant::now();
        while runs() {
            assert!(began.elapsed() < Duration::from_secs(20), "the helper was left behind");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        _ = std::fs::remove_dir_all(folder);
    }

    #[tokio::test]
    async fn a_missing_program_is_one_plain_sentence() {
        let c = codex("C:/nowhere/codex.exe".into());
        let Err(ChatError::Other(e)) = c.ask("thread/start", json!({})).await else { panic!() };
        assert!(e.starts_with("Codex could not be started"), "{e}");
    }
}
