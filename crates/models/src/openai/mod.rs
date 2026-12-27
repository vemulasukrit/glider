//! Conversations with OpenAI's models, through its Responses API.

mod answer;
mod request;
mod screen;
mod socket;

use std::time::{Duration, Instant};

use async_trait::async_trait;
use glider_core::{Chat, ChatError, Engine, Input, News, Reply, Setup, Stop, Usage};
use serde_json::{Map, Value};

use self::answer::Answer;
use self::request::{Extras, Request};
use self::socket::{Broken, Memory, Socket};
use crate::http::{Service, shared_client};
use crate::inbox::{Inbox, Waiting};
use crate::keys;
use crate::lessons::Lessons;
use crate::listener::Listener;
use crate::meter::{Meter, tokens_in};
use crate::patience::{self, Online, ask_patiently};
use crate::prices::{self, Prices, sent};
use crate::trouble::Trouble;
use crate::view::View;

pub use self::request::data_url;

const ADDRESS: &str = "https://api.openai.com/v1";

/// A model may think for a long time without a word. A dead connection is noticed much
/// sooner, because the connection itself is asked for signs of life.
const PATIENCE: Duration = Duration::from_secs(180);

/// An unused connection is closed after about a minute.
const STAYS_OPEN: Duration = Duration::from_secs(50);

/// Roughly what one picture costs to read, to count answers that were never finished.
const PICTURE_TOKENS: u64 = 1_800;

/// Parts of a request that some models did not take.
static LESSONS: Lessons<Extras> = Lessons::new();

pub struct OpenAi {
    service: Service,
    setup: Setup,
    extras: Extras,
    most_output: u32,
    prices: Prices,
    /// The part of every request that never changes.
    head: Map<String, Value>,
    /// The whole conversation so far, in OpenAI's own words.
    items: Vec<Value>,
    /// How many of these items both sides agree on. Any after that belong to a turn that
    /// failed or was dropped, and are taken out before the next one.
    settled: usize,
    /// Whether the model has answered at all yet.
    answered: bool,
    waiting: Vec<Waiting>,
    inbox: Inbox,
    view: View,
    meter: Meter,
    /// How many tokens the last request had, and what the next one adds, roughly.
    context: u64,
    added: u64,
    /// Taken out while a turn runs, and put back only when it went well. So a turn that is
    /// stopped or dropped closes the socket, and OpenAI stops writing.
    socket: Option<Socket>,
    contact: Option<Instant>,
}

/// Why nothing came over the socket.
enum Fault {
    /// The socket broke, or the other side has forgotten the conversation.
    Line,
    /// OpenAI did not like the request.
    Request(Trouble),
}

impl From<Broken> for Fault {
    fn from(_: Broken) -> Fault {
        Fault::Line
    }
}

/// How to reach OpenAI, with the saved key or the one from the environment.
pub fn service() -> Result<Service, ChatError> {
    let name = keys::name_of(&Engine::OpenAi).unwrap_or_default();
    let key = keys::saved_or_env(&name, &["OPENAI_API_KEY"]);
    if key.is_none() {
        return Err(ChatError::Key("There is no OpenAI key on this PC yet. Add one in the settings.".into()));
    }
    Ok(Service { who: "OpenAI".into(), base: ADDRESS.into(), key, patience: PATIENCE, client: shared_client(false)? })
}

impl OpenAi {
    pub fn new(setup: Setup, service: Service) -> OpenAi {
        let extras = LESSONS.apply(&place(&service, &setup), Extras::wanted(&setup));
        let most_output = prices::find(&setup.model).map_or(128_000, |m| m.max_output);
        let items: Vec<Value> = request::instructions(&setup.system).into_iter().collect();
        OpenAi {
            service,
            head: request::head(&setup, &extras, most_output),
            prices: prices::or_dearest(&setup.model, &Engine::OpenAi),
            context: tokens_in(setup.system.len()),
            setup,
            extras,
            most_output,
            settled: items.len(),
            items,
            answered: false,
            waiting: Vec::new(),
            inbox: Inbox::default(),
            view: View::default(),
            meter: Meter::default(),
            added: 0,
            socket: None,
            contact: None,
        }
    }

    /// Puts what is new at the end of the conversation.
    fn prepare(&mut self) -> Result<(), ChatError> {
        self.items.truncate(self.settled);
        let mail = self.inbox.sort(&self.waiting);
        let new = request::items(&mail, &self.items, &mut self.view);
        if new.is_empty() {
            return Err(ChatError::Other("There is nothing to send to the model.".into()));
        }
        self.added = mail.tokens(PICTURE_TOKENS);
        self.items.extend(new);
        Ok(())
    }

    /// The open socket, or a new one if that is possible here.
    async fn take_socket(&mut self) -> Option<Socket> {
        if let Some(mut old) = self.socket.take()
            && old.is_usable().await
        {
            return Some(old);
        }
        let authorization = self.service.authorization().ok()?;
        Socket::open(&self.service.base, authorization).await
    }

    /// Some networks let a socket open and then swallow everything. One that never said a
    /// word is not tried again for a while.
    fn avoid_if_dumb(&self, socket: &Socket) {
        if !socket.has_spoken() {
            socket::give_up_on(&self.service.base);
        }
    }

    /// Asks over a socket, and sends only what the other side does not know yet.
    async fn ask_over(
        &mut self,
        socket: &mut Socket,
        answer: &mut Answer,
        listener: &mut Listener<'_>,
    ) -> Result<(), Fault> {
        let memory = socket.remembers.take().filter(|m| m.items <= self.items.len());
        let request = Request {
            kind: Some("response.create"),
            head: &self.head,
            stream: None,
            previous_response_id: memory.as_ref().map(|m| m.answer.as_str()),
            generate: None,
            input: &self.items[memory.as_ref().map_or(0, |m| m.items)..],
        };
        socket.send(serde_json::to_string(&request).map_err(|_| Fault::Line)?).await?;
        loop {
            let event = socket.next(PATIENCE).await?;
            if self.take(&event, answer, listener).map_err(sort_fault)? {
                return Ok(());
            }
        }
    }

    /// Asks over HTTPS, with the whole conversation. This works everywhere.
    async fn ask_over_https(&mut self, answer: &mut Answer, listener: &mut Listener<'_>) -> Result<(), Trouble> {
        let request = Request {
            kind: None,
            head: &self.head,
            stream: Some(true),
            previous_response_id: None,
            generate: None,
            input: &self.items,
        };
        let mut stream = self.service.post("responses", &request).await?;
        while let Some(event) = self.service.next(&mut stream).await? {
            if self.take(&event, answer, listener)? {
                self.service.hang_up(stream).await;
                return Ok(());
            }
        }
        Err(Trouble::offline("OpenAI broke off the connection"))
    }

    fn take(&mut self, event: &str, answer: &mut Answer, listener: &mut Listener<'_>) -> Result<bool, Trouble> {
        let Ok(event) = serde_json::from_str::<Value>(event) else { return Ok(false) };
        if event["type"] == "response.created" {
            listener.started();
            // OpenAI only says at the end what it has read, so until then this is a guess.
            let read = Usage { cache_read: self.context, cache_write: self.added, ..Usage::default() };
            self.meter.begin(read, self.prices);
        }
        answer.take(&event, &self.setup, listener, &mut self.meter)
    }

    /// Takes a complete answer into the conversation.
    fn settle(&mut self, answer: Answer, reply: &mut Reply) {
        self.learn();
        self.contact = Some(Instant::now());
        self.context = match answer.used {
            Some(used) => {
                self.meter.finish(Usage { cost: used.cost + self.prices.cost(&used), ..used });
                sent(&used)
            }
            None => sent(&self.meter.give_up()),
        };
        reply.context = self.context;
        reply.end = answer.end;
        if answer.blocked {
            self.inbox.refused();
            reply.text = "OpenAI's safety filter stopped this answer.".into();
            self.socket = None;
            return;
        }
        self.inbox.clear();
        self.waiting = answer.waiting;
        self.view = answer.view;
        self.items.extend(answer.items);
        self.settled = self.items.len();
        self.answered = true;
        if let Some(socket) = &mut self.socket {
            let whole = !answer.cut_off && !answer.id.is_empty();
            socket.remembers = whole.then_some(Memory { answer: answer.id, items: self.settled });
        }
    }

    /// OpenAI took the request, so the next conversation can start with the same parts.
    fn learn(&self) {
        LESSONS.learn(&place(&self.service, &self.setup), &Extras::wanted(&self.setup), &self.extras);
    }

    /// Has OpenAI read and store the beginning of the conversation, without an answer. The
    /// first real request then only adds the question.
    async fn fill_cache(&mut self, socket: &mut Socket) -> Result<(), Fault> {
        let request = Request {
            kind: Some("response.create"),
            head: &self.head,
            stream: None,
            previous_response_id: None,
            generate: Some(false),
            input: &self.items[..self.settled],
        };
        socket.send(serde_json::to_string(&request).map_err(|_| Fault::Line)?).await?;
        let mut answer = Answer::default();
        let mut quiet = |_: News| {};
        let mut listener = Listener::new(&mut quiet);
        loop {
            let event = socket.next(Duration::from_secs(20)).await?;
            let Ok(event) = serde_json::from_str::<Value>(&event) else { continue };
            if answer.take(&event, &self.setup, &mut listener, &mut self.meter).map_err(Fault::Request)? {
                break;
            }
        }
        self.learn();
        if let Some(used) = answer.used {
            self.meter.finish(Usage { cost: self.prices.cost(&used), ..used });
        }
        socket.remembers = Some(Memory { answer: answer.id, items: self.settled }).filter(|m| !m.answer.is_empty());
        Ok(())
    }
}

/// Where a lesson counts: one model at one address.
fn place(service: &Service, setup: &Setup) -> String {
    format!("{} {}", service.base, setup.model)
}

/// Some complaints are about the socket and not about the request.
fn sort_fault(trouble: Trouble) -> Fault {
    let words = trouble.words.to_lowercase();
    let forgotten = words.contains("previous response") || words.contains("previous_response");
    let too_old = words.contains("connection limit") || words.contains("websocket");
    if forgotten || too_old { Fault::Line } else { Fault::Request(trouble) }
}

impl Online for OpenAi {
    type Answer = Answer;

    fn inbox(&mut self) -> &mut Inbox {
        &mut self.inbox
    }

    fn meter(&mut self) -> &mut Meter {
        &mut self.meter
    }

    async fn answer(&mut self, listener: &mut Listener<'_>, reply: &mut Reply) -> Result<(), ChatError> {
        self.prepare()?;
        let answer = ask_patiently(self, listener).await?;
        self.settle(answer, reply);
        Ok(())
    }

    async fn ask(&mut self, listener: &mut Listener<'_>) -> Result<Answer, Trouble> {
        let before = listener.mark();
        if let Some(mut socket) = self.take_socket().await {
            let mut answer = Answer::new(self.view.clone());
            match self.ask_over(&mut socket, &mut answer, listener).await {
                Ok(()) => {
                    self.socket = Some(socket);
                    return Ok(answer);
                }
                Err(Fault::Request(trouble)) => return Err(trouble),
                Err(Fault::Line) if listener.mark() != before => {
                    return Err(Trouble::offline("The connection to OpenAI broke off"));
                }
                Err(Fault::Line) => {
                    self.meter.give_up();
                    self.avoid_if_dumb(&socket);
                }
            }
        }
        let mut answer = Answer::new(self.view.clone());
        self.ask_over_https(&mut answer, listener).await?;
        Ok(answer)
    }

    /// Only possible before the first answer, because later the beginning of the
    /// conversation must not change.
    fn do_without(&mut self, trouble: &Trouble) -> bool {
        if self.answered || !matches!(trouble.error, ChatError::Other(_)) {
            return false;
        }
        let Some(fewer) = self.extras.without(&trouble.words) else { return false };
        self.extras = fewer;
        self.head = request::head(&self.setup, &self.extras, self.most_output);
        true
    }
}

#[async_trait]
impl Chat for OpenAi {
    async fn turn(
        &mut self,
        new: Vec<Input>,
        news: &mut (dyn FnMut(News) + Send),
        stop: &Stop,
    ) -> Result<Reply, ChatError> {
        patience::turn(self, new, news, stop).await
    }

    /// Opens the connection, and has the beginning of a new conversation stored.
    async fn warm(&mut self) -> Result<(), ChatError> {
        if let Some(socket) = &mut self.socket {
            if socket.is_usable().await {
                return Ok(());
            }
            self.socket = None;
        }
        while let Some(mut socket) = self.take_socket().await {
            if self.answered || self.items.is_empty() {
                self.socket = Some(socket);
                return Ok(());
            }
            match self.fill_cache(&mut socket).await {
                Ok(()) => {
                    self.socket = Some(socket);
                    return Ok(());
                }
                Err(Fault::Line) => {
                    self.avoid_if_dumb(&socket);
                    break;
                }
                Err(Fault::Request(trouble)) if !self.do_without(&trouble) => return Err(trouble.error),
                Err(Fault::Request(_)) => {}
            }
        }
        if self.contact.is_none_or(|at| at.elapsed() >= STAYS_OPEN) {
            check(&self.service, &self.setup.model).await?;
            self.contact = Some(Instant::now());
        }
        Ok(())
    }

    fn spent(&self) -> Usage {
        self.meter.spent()
    }

    fn picture_box(&self) -> (u32, u32) {
        prices::find(&self.setup.model).map_or((1504, 1003), |m| m.picture_box)
    }
}

/// Finds out for free whether the key works, and the model exists if one is named.
pub async fn check(service: &Service, model: &str) -> Result<(), ChatError> {
    let path = if model.is_empty() { "models".into() } else { format!("models/{model}") };
    service.get(&path).await.map(|_| ()).map_err(|trouble| trouble.error)
}
