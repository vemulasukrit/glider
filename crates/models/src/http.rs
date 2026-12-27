//! Plain requests to OpenAI and to services that speak its format.

use std::collections::VecDeque;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;

use glider_core::ChatError;
use reqwest::header::{AUTHORIZATION, HeaderValue};
use reqwest::{RequestBuilder, Response};
use serde::Serialize;
use serde_json::Value;
use tokio::time::timeout;
use zeroize::Zeroizing;

use crate::keys::Key;
use crate::sse::Events;
use crate::trouble::{Complaint, Trouble};

/// Small questions, such as whether a key works, are answered at once or not at all.
const SMALL_QUESTION: Duration = Duration::from_secs(20);

/// One place to send requests to, with the key for it.
pub struct Service {
    /// Its name, for messages to the user.
    pub who: String,
    /// The address up to and including the version, without a slash at the end.
    pub base: String,
    pub key: Option<Key>,
    /// The longest silence before the connection counts as dead.
    pub patience: Duration,
    pub client: reqwest::Client,
}

/// One client for the whole program, so that a second conversation finds the connection
/// of the first one still open. Places on this PC or in this home get one of their own.
pub fn shared_client(nearby: bool) -> Result<reqwest::Client, ChatError> {
    static CLIENTS: [OnceLock<reqwest::Client>; 2] = [const { OnceLock::new() }; 2];
    let shared = &CLIENTS[usize::from(nearby)];
    if let Some(client) = shared.get() {
        return Ok(client.clone());
    }
    let client =
        new_client(nearby).map_err(|e| ChatError::Other(format!("The connection could not be set up: {e}.")))?;
    Ok(shared.get_or_init(|| client).clone())
}

fn new_client(nearby: bool) -> reqwest::Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder();
    if nearby {
        // The proxy that Windows may be told to use leads to the internet, not back in here.
        // And most programs only listen on the old kind of address. Windows would try the new
        // kind first, which costs a third of a second or more with every new connection.
        let both = [SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), SocketAddr::from((Ipv6Addr::LOCALHOST, 0))];
        builder = builder.no_proxy().resolve_to_addrs("localhost", &both);
    }
    builder
        .connect_timeout(Duration::from_secs(5))
        .tcp_keepalive(Duration::from_secs(60))
        .pool_idle_timeout(Duration::from_secs(55))
        .http2_keep_alive_interval(Duration::from_secs(30))
        .http2_keep_alive_timeout(Duration::from_secs(15))
        .build()
}

impl Service {
    /// The value of the `Authorization` header. It is made fresh for each request and marked
    /// as secret, so that no log of the HTTP library ever shows it.
    pub fn authorization(&self) -> Result<Option<HeaderValue>, Trouble> {
        let Some(key) = &self.key else { return Ok(None) };
        let line = Zeroizing::new(format!("Bearer {}", key.reveal()));
        let mut value = HeaderValue::from_str(&line)
            .map_err(|_| Trouble::new(ChatError::Key("It contains characters that no key has.".into())))?;
        value.set_sensitive(true);
        Ok(Some(value))
    }

    /// Asks for something small, for example the list of models.
    pub async fn get(&self, path: &str) -> Result<Value, Trouble> {
        let ask = async {
            let response = self.send(self.client.get(self.url(path))).await?;
            response.bytes().await.map_err(|e| self.broken(&e))
        };
        let body = timeout(SMALL_QUESTION, ask).await.map_err(|_| self.too_slow())??;
        serde_json::from_slice(&body)
            .map_err(|_| Trouble::other(format!("{} sent something that is not an answer.", self.who)))
    }

    /// Sends a request whose answer arrives as a stream.
    pub async fn post(&self, path: &str, body: &impl Serialize) -> Result<Answer, Trouble> {
        let response = self.send(self.client.post(self.url(path)).json(body)).await?;
        let kind = response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or_default();
        if !kind.contains("application/json") {
            return Ok(Answer { more: Some(response), events: Events::default(), ready: VecDeque::new() });
        }
        // Some small servers answer in one piece, whatever was asked.
        let text = timeout(self.patience, response.text()).await.map_err(|_| self.too_slow())?;
        let text = text.map_err(|e| self.broken(&e))?;
        Ok(Answer { more: None, events: Events::default(), ready: VecDeque::from([text]) })
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.base)
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response, Trouble> {
        let request = match self.authorization()? {
            Some(value) => request.header(AUTHORIZATION, value),
            None => request,
        };
        let sent = timeout(self.patience, request.send()).await.map_err(|_| self.too_slow())?;
        let response = sent.map_err(|e| self.broken(&e))?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let headers = response.headers().clone();
        // An error page that never ends must not hold up the error itself.
        let body =
            timeout(Duration::from_secs(5), response.text()).await.unwrap_or(Ok(String::new())).unwrap_or_default();
        Err(Complaint::from_answer(status.as_u16(), &headers, &body).sort(&self.who))
    }

    /// The next piece of data of a streamed answer. `None` at the end.
    pub async fn next(&self, answer: &mut Answer) -> Result<Option<String>, Trouble> {
        loop {
            if let Some(event) = answer.ready.pop_front() {
                return Ok(Some(event));
            }
            let Some(response) = &mut answer.more else { return Ok(None) };
            let chunk = timeout(self.patience, response.chunk()).await.map_err(|_| self.too_slow())?;
            match chunk.map_err(|e| self.broken(&e))? {
                Some(bytes) => {
                    if !answer.events.feed(&bytes, &mut answer.ready) {
                        return Err(Trouble::other(format!("{} sent far too much.", self.who)));
                    }
                }
                None => {
                    answer.more = None;
                    answer.events.finish(&mut answer.ready);
                }
            }
        }
    }

    /// The answer is complete. Reading on until the stream ends, which it usually has
    /// already, keeps the connection open for the next request. Nobody waits long for it.
    pub async fn hang_up(&self, mut answer: Answer) {
        let rest = async { while let Ok(Some(_)) = self.next(&mut answer).await {} };
        let _ = timeout(Duration::from_millis(200), rest).await;
    }

    fn too_slow(&self) -> Trouble {
        Trouble { retry: None, ..Trouble::offline(format!("{} did not answer in time", self.who)) }
    }

    fn broken(&self, e: &reqwest::Error) -> Trouble {
        if e.is_connect() {
            return Trouble::offline(format!("{} can't be reached", self.who));
        }
        // The message of the error itself would repeat the address, so only its kind is told.
        let what = if e.is_timeout() { "did not answer in time" } else { "broke off the connection" };
        Trouble::offline(format!("{} {what}", self.who))
    }
}

/// An answer that is still arriving. Dropping it closes the request.
pub struct Answer {
    /// The rest of the stream, until it is over.
    more: Option<Response>,
    events: Events,
    ready: VecDeque<String>,
}
