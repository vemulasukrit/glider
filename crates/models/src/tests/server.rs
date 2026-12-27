//! A tiny web server on this PC that plays the part of a model provider.
//!
//! It gives prepared answers in order and keeps every request, so that tests can look at
//! exactly what was sent.

use std::collections::VecDeque;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role;

/// One prepared answer.
pub enum Say {
    /// An event stream. Each piece is sent alone, after a pause in milliseconds.
    Stream(Vec<(u64, String)>),
    /// The same, but the connection breaks after the last piece.
    Break(Vec<String>),
    /// A complete answer with a status and extra headers.
    Json(u16, &'static [(&'static str, &'static str)], Value),
    /// Takes the request and never answers.
    Silence,
    /// Accepts a WebSocket. Each message from the client gets the next list of events.
    /// When the lists are used up, the server closes the connection.
    Socket(Vec<Vec<Value>>),
    /// The same, but the server goes silent after the last list instead of closing.
    OpenSocket(Vec<Vec<Value>>),
    /// The same, but the connection is lost after the last list: nothing goes through any
    /// more, and nobody says so.
    LostSocket(Vec<Vec<Value>>),
    /// Accepts a WebSocket and then swallows everything, like some networks do.
    DeadSocket,
}

/// One request that came in. Messages on a WebSocket have the method "SOCKET".
#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub headers: String,
    pub body: Value,
    /// When the last byte of it arrived.
    pub arrived: Instant,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut lines = self.headers.lines().filter_map(|l| l.split_once(':'));
        lines.find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim())
    }
}

#[derive(Default)]
struct Shared {
    answers: Mutex<VecDeque<Say>>,
    seen: Mutex<Vec<Seen>>,
    /// Connections that the client closed while an answer was still running.
    hung_up: Mutex<usize>,
    /// All connections that were ever opened.
    connections: Mutex<usize>,
}

pub struct Server {
    pub url: String,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    /// Every server gets an address of its own on this PC. The code under test remembers some
    /// things by address, and Windows gives away the same port again soon.
    pub async fn start(answers: Vec<Say>) -> Server {
        static STARTED: AtomicU16 = AtomicU16::new(0);
        let [high, low] = STARTED.fetch_add(1, Ordering::Relaxed).to_be_bytes();
        Server::start_at(Ipv4Addr::new(127, 1, high, low), answers).await
    }

    /// The server that can be reached as "localhost".
    pub async fn start_at_localhost(answers: Vec<Say>) -> Server {
        let mut server = Server::start_at(Ipv4Addr::LOCALHOST, answers).await;
        server.url = server.url.replace("127.0.0.1", "localhost");
        server
    }

    async fn start_at(address: Ipv4Addr, answers: Vec<Say>) -> Server {
        let listener = TcpListener::bind((address, 0)).await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let shared = Arc::new(Shared { answers: Mutex::new(answers.into()), ..Shared::default() });
        let for_task = shared.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let shared = for_task.clone();
                *shared.connections.lock().unwrap() += 1;
                tokio::spawn(async move { serve(stream, &shared).await });
            }
        });
        Server { url, shared, task }
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.shared.seen.lock().unwrap().clone()
    }

    /// How many connections the client has opened so far.
    pub fn connections(&self) -> usize {
        *self.shared.connections.lock().unwrap()
    }

    /// The bodies of all requests, in order.
    pub fn bodies(&self) -> Vec<Value> {
        self.seen().into_iter().map(|s| s.body).collect()
    }

    /// Waits until this many requests have arrived.
    pub async fn wait_for_requests(&self, count: usize) {
        wait_until(|| self.shared.seen.lock().unwrap().len() >= count, "the request did not come").await;
    }

    /// Waits until the client has closed a connection in the middle of an answer.
    pub async fn wait_for_hang_up(&self) {
        wait_until(|| *self.shared.hung_up.lock().unwrap() > 0, "the client kept the connection open").await;
    }
}

/// Looks again and again, for five seconds at most: this PC may be busy with other things.
async fn wait_until(done: impl Fn() -> bool, or_else: &str) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(5), "{or_else}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn serve(mut stream: TcpStream, shared: &Shared) {
    stream.set_nodelay(true).unwrap();
    let mut buffer = Vec::new();
    while let Some(seen) = read_request(&mut stream, &mut buffer).await {
        let wants_socket = seen.header("upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
        let key = seen.header("sec-websocket-key").map(|k| derive_accept_key(k.as_bytes()));
        shared.seen.lock().unwrap().push(seen.clone());
        let next = shared.answers.lock().unwrap().pop_front();
        let answer =
            next.unwrap_or(Say::Json(418, &[], json!({ "error": { "message": "the test has no more answers" } })));
        let goes_on = match answer {
            Say::Socket(lists) if wants_socket => {
                return serve_socket(stream, key, lists, After::Close, seen, shared).await;
            }
            Say::OpenSocket(lists) if wants_socket => {
                return serve_socket(stream, key, lists, After::Listen, seen, shared).await;
            }
            Say::LostSocket(lists) if wants_socket => {
                return serve_socket(stream, key, lists, After::Vanish, seen, shared).await;
            }
            Say::DeadSocket if wants_socket => {
                let _ = accept_socket(&mut stream, key).await;
                return std::future::pending().await;
            }
            Say::Socket(_) | Say::OpenSocket(_) | Say::LostSocket(_) | Say::DeadSocket => {
                panic!("a plain request came where a WebSocket was expected")
            }
            Say::Stream(pieces) => send_stream(&mut stream, pieces, true, shared).await,
            Say::Break(pieces) => {
                send_stream(&mut stream, pieces.into_iter().map(|p| (0, p)).collect(), false, shared).await;
                false
            }
            Say::Json(status, headers, body) => send_json(&mut stream, status, headers, &body).await,
            Say::Silence => {
                wait_for_close(&mut stream, shared).await;
                false
            }
        };
        if !goes_on {
            return;
        }
    }
}

async fn read_request(stream: &mut TcpStream, buffer: &mut Vec<u8>) -> Option<Seen> {
    let head_end = loop {
        if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        if stream.read_buf(buffer).await.ok()? == 0 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).into_owned();
    let mut first = head.lines().next()?.split(' ');
    let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
    let headers = head.lines().skip(1).collect::<Vec<_>>().join("\n");
    let mut seen = Seen { method, path, headers, body: Value::Null, arrived: Instant::now() };
    let length: usize = seen.header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    while buffer.len() < head_end + length {
        if stream.read_buf(buffer).await.ok()? == 0 {
            return None;
        }
    }
    seen.arrived = Instant::now();
    seen.body = serde_json::from_slice(&buffer[head_end..head_end + length]).unwrap_or(Value::Null);
    buffer.drain(..head_end + length);
    Some(seen)
}

/// True if the connection can be used again.
async fn send_stream(stream: &mut TcpStream, pieces: Vec<(u64, String)>, whole: bool, shared: &Shared) -> bool {
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";
    let mut alive = stream.write_all(head.as_bytes()).await.is_ok();
    for (pause, piece) in pieces {
        if pause > 0 && alive {
            // A client that hangs up during the pause is noticed at once.
            let mut nothing = [0u8; 1];
            let closed = tokio::time::timeout(Duration::from_millis(pause), stream.read(&mut nothing)).await;
            alive = closed.is_err();
        }
        if !alive {
            *shared.hung_up.lock().unwrap() += 1;
            return false;
        }
        let chunk = format!("{:x}\r\n{piece}\r\n", piece.len());
        alive = stream.write_all(chunk.as_bytes()).await.is_ok();
    }
    whole && alive && stream.write_all(b"0\r\n\r\n").await.is_ok()
}

async fn send_json(stream: &mut TcpStream, status: u16, headers: &[(&str, &str)], body: &Value) -> bool {
    let body = body.to_string();
    let extra: String = headers.iter().map(|(n, v)| format!("{n}: {v}\r\n")).collect();
    let head = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n{extra}content-length: {}\r\n\r\n",
        body.len()
    );
    stream.write_all(format!("{head}{body}").as_bytes()).await.is_ok()
}

async fn wait_for_close(stream: &mut TcpStream, shared: &Shared) {
    let mut nothing = [0u8; 64];
    while matches!(stream.read(&mut nothing).await, Ok(n) if n > 0) {}
    *shared.hung_up.lock().unwrap() += 1;
}

async fn accept_socket(stream: &mut TcpStream, key: Option<String>) -> bool {
    let head = format!(
        "HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: {}\r\n\r\n",
        key.unwrap_or_default()
    );
    stream.write_all(head.as_bytes()).await.is_ok()
}

/// What a WebSocket does when its lists are used up.
enum After {
    Close,
    Listen,
    Vanish,
}

async fn serve_socket(
    mut stream: TcpStream,
    key: Option<String>,
    lists: Vec<Vec<Value>>,
    after: After,
    opening: Seen,
    shared: &Shared,
) {
    if !accept_socket(&mut stream, key).await {
        return;
    }
    let mut socket = WebSocketStream::from_raw_socket(stream, Role::Server, None).await;
    for events in lists {
        let (arrived, body) = loop {
            match socket.next().await {
                Some(Ok(Message::Text(text))) => break (Instant::now(), serde_json::from_str(&text).unwrap()),
                Some(Ok(_)) => {}
                _ => {
                    *shared.hung_up.lock().unwrap() += 1;
                    return;
                }
            }
        };
        shared.seen.lock().unwrap().push(Seen { method: "SOCKET".into(), body, arrived, ..opening.clone() });
        for event in events {
            if socket.send(Message::text(event.to_string())).await.is_err() {
                return;
            }
        }
    }
    match after {
        After::Close => drop(socket.close(None).await),
        After::Listen => {}
        After::Vanish => std::future::pending().await,
    }
    while matches!(socket.next().await, Some(Ok(_))) {}
    *shared.hung_up.lock().unwrap() += 1;
}

/// Events in the form Anthropic and OpenAI send them.
pub fn events(list: &[Value]) -> String {
    let one = |e: &Value| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap_or("message"));
    list.iter().map(one).collect()
}
