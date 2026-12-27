//! A WebSocket to OpenAI.
//!
//! Over an open socket each turn sends only what is new, because the other side still
//! remembers the answer before it. Plain HTTPS has to send the whole conversation every
//! time. A socket can fail in many networks, so it is only ever a faster way, never the
//! only one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures_util::{FutureExt, SinkExt, StreamExt};
use reqwest::header::{AUTHORIZATION, HeaderValue};
use rustls_platform_verifier::BuilderVerifierExt;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config};

/// OpenAI closes a socket after an hour. A new one is opened a little earlier.
const LONGEST_LIFE: Duration = Duration::from_secs(55 * 60);

const CONNECT_TIME: Duration = Duration::from_secs(3);

/// After this much silence the other side is asked whether it is still there, and if it
/// stays silent just as long again, it is not.
const ASK_AFTER: Duration = if cfg!(test) { Duration::from_millis(150) } else { Duration::from_secs(20) };

/// How long a living connection may take to say that it is still there.
const ANSWERS_WITHIN: Duration = Duration::from_secs(1);

/// A network that lets no socket through is not asked again for this long.
const GIVE_UP_FOR: Duration = Duration::from_secs(10 * 60);

/// The connection broke. The request itself may be fine.
#[derive(Debug)]
pub struct Broken;

/// What the other side remembers.
#[derive(Clone, Debug, PartialEq)]
pub struct Memory {
    /// The id of its last answer.
    pub answer: String,
    /// How many items of the conversation that answer covers, itself included.
    pub items: usize,
}

pub struct Socket {
    stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
    opened: Instant,
    /// When something last came through.
    heard: Instant,
    spoken: bool,
    pub remembers: Option<Memory>,
}

impl Socket {
    /// Opens a socket, or gives up quickly and quietly.
    pub async fn open(base: &str, authorization: Option<HeaderValue>) -> Option<Socket> {
        if gave_up_on(base) {
            return None;
        }
        let address = format!("{}/responses", base.replacen("http", "ws", 1));
        let mut request = address.into_client_request().ok()?;
        if let Some(value) = authorization {
            request.headers_mut().insert(AUTHORIZATION, value);
        }
        let connecting = connect_async_tls_with_config(request, None, true, Some(Connector::Rustls(encryption()?)));
        match timeout(CONNECT_TIME, connecting).await {
            Ok(Ok((stream, _))) => {
                let now = Instant::now();
                Some(Socket { stream, opened: now, heard: now, spoken: false, remembers: None })
            }
            // No internet, a refused key or a busy server says nothing about sockets.
            Ok(Err(Error::Io(_))) => None,
            Ok(Err(Error::Http(answer))) if matches!(answer.status().as_u16(), 401 | 403 | 429 | 500..) => None,
            _ => {
                give_up_on(base);
                None
            }
        }
    }

    /// False if the socket is too old, or was closed or lost while nobody was looking. After
    /// a quiet time the other side is asked, because a PC that slept for a while wakes up
    /// with sockets that only look open.
    pub async fn is_usable(&mut self) -> bool {
        if self.opened.elapsed() > LONGEST_LIFE {
            return false;
        }
        while let Some(message) = self.stream.next().now_or_never() {
            if !is_sign_of_life(message) {
                return false;
            }
        }
        if self.heard.elapsed() < ASK_AFTER {
            return true;
        }
        let ask = async {
            self.stream.send(Message::Ping(Default::default())).await.is_ok()
                && is_sign_of_life(self.stream.next().await)
        };
        let alive = timeout(ANSWERS_WITHIN, ask).await.unwrap_or(false);
        if alive {
            self.heard = Instant::now();
        }
        alive
    }

    /// True once a message has come through.
    pub fn has_spoken(&self) -> bool {
        self.spoken
    }

    pub async fn send(&mut self, message: String) -> Result<(), Broken> {
        match timeout(Duration::from_secs(60), self.stream.send(Message::text(message))).await {
            Ok(Ok(())) => Ok(()),
            _ => Err(Broken),
        }
    }

    /// The next message. `patience` is how long a living connection may stay silent.
    pub async fn next(&mut self, patience: Duration) -> Result<String, Broken> {
        let began = Instant::now();
        let mut asked = false;
        loop {
            match timeout(ASK_AFTER, self.stream.next()).await {
                Ok(Some(Ok(Message::Text(text)))) => {
                    self.heard = Instant::now();
                    self.spoken = true;
                    return Ok(text.to_string());
                }
                Ok(Some(Ok(Message::Close(_)) | Err(_)) | None) => return Err(Broken),
                Ok(Some(Ok(_))) => asked = false,
                Err(_) if asked => return Err(Broken),
                Err(_) => {
                    asked = true;
                    self.stream.send(Message::Ping(Default::default())).await.map_err(|_| Broken)?;
                }
            }
            if began.elapsed() > patience {
                return Err(Broken);
            }
        }
    }
}

/// Anything but a goodbye, an answer nobody asked for, or the end.
fn is_sign_of_life(message: Option<Result<Message, Error>>) -> bool {
    matches!(message, Some(Ok(Message::Ping(_) | Message::Pong(_))))
}

/// Networks that let no socket through, by address.
static CLOSED_ROADS: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

fn gave_up_on(base: &str) -> bool {
    let roads = CLOSED_ROADS.lock().unwrap_or_else(|e| e.into_inner());
    roads.as_ref().and_then(|r| r.get(base)).is_some_and(|at| at.elapsed() < GIVE_UP_FOR)
}

/// Remembers that sockets to this address do not work here.
pub fn give_up_on(base: &str) {
    let mut roads = CLOSED_ROADS.lock().unwrap_or_else(|e| e.into_inner());
    roads.get_or_insert_default().insert(base.to_owned(), Instant::now());
}

/// The encryption settings, made once. Keeping them also keeps the sessions of earlier
/// connections, which makes the next one start faster.
fn encryption() -> Option<Arc<rustls::ClientConfig>> {
    static SETTINGS: OnceLock<Option<Arc<rustls::ClientConfig>>> = OnceLock::new();
    let make = || {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let settings =
            rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().ok()?;
        Some(Arc::new(settings.with_platform_verifier().ok()?.with_no_client_auth()))
    };
    SETTINGS.get_or_init(make).clone()
}
