//! Conversations with every service that speaks OpenAI's older chat format: OpenRouter,
//! Groq, Cerebras, Gemini, and programs on this PC such as Ollama and LM Studio.
//!
//! None of them has a computer tool, so the model gets our own.

mod answer;
pub mod host;
mod request;
mod think;

use std::time::{Duration, Instant};

use async_trait::async_trait;
use glider_core::{Chat, ChatError, End, Engine, Input, News, Reply, Service, Setup, Stop, Usage};
use serde_json::{Map, Value, json};

use self::answer::{Answer, Reading};
use self::host::{Host, Kind};
use self::request::{Extras, Request};
use crate::http::{self, shared_client};
use crate::inbox::{Inbox, Waiting};
use crate::keys::{self, Key};
use crate::lessons::Lessons;
use crate::listener::Listener;
use crate::meter::{Meter, tokens_in};
use crate::patience::{self, Online, ask_patiently};
use crate::prices::{self, Prices, sent};
use crate::trouble::{Trouble, sentence};
use crate::view::View;

/// An unused connection is closed after about a minute.
const STAYS_OPEN: Duration = Duration::from_secs(50);

/// Roughly what one picture costs to read, for services that do not count.
const PICTURE_TOKENS: u64 = 1_500;

/// Parts of a request that some services or models did not take.
static LESSONS: Lessons<Extras> = Lessons::new();

/// A service from the user's settings, ready to be used.
pub struct Place {
    http: http::Service,
    host: Host,
    settings: Service,
}

/// Finds a service by its name, with its address checked and its key loaded.
pub fn place(name: &str, services: &[Service]) -> Result<Place, ChatError> {
    let named = |s: &&Service| s.name.trim().eq_ignore_ascii_case(name.trim());
    let settings = services.iter().find(named).cloned();
    let settings =
        settings.ok_or_else(|| ChatError::Other(format!("There is no service called \"{name}\" in the settings.")))?;
    let host = Host::read(&settings.url)?;
    let saved_as = keys::name_of(&Engine::Service(settings.name.clone())).unwrap_or_default();
    let key = if settings.needs_key { keys::saved_or_env(&saved_as, host.variables) } else { keys::load(&saved_as) };
    let client = shared_client(host.is_local())?;
    Place::new(settings, host, key, client)
}

impl Place {
    pub fn new(settings: Service, host: Host, key: Option<Key>, client: reqwest::Client) -> Result<Place, ChatError> {
        let who = settings.name.trim().to_owned();
        if settings.needs_key && key.is_none() {
            return Err(ChatError::Key(format!("There is no key for {who} on this PC yet. Add one in the settings.")));
        }
        if key.is_some() && !host.keeps_secrets {
            return Err(ChatError::Other(format!(
                "The address of {who} starts with http://, so anyone on the way could read your key. Use https://."
            )));
        }
        let http = http::Service { who, base: host.base.clone(), key, patience: host.patience(), client };
        Ok(Place { http, host, settings })
    }

    /// Where a lesson counts: one model at one address.
    fn lesson(&self, setup: &Setup) -> String {
        format!("{} {}", self.host.base, setup.model)
    }

    /// The model to use when the caller names none.
    pub fn usual_model(&self) -> &str {
        self.settings.model.trim()
    }

    /// Finds out for free whether the service can be reached, takes the key, and has the
    /// model.
    pub async fn check(&self) -> Result<(), ChatError> {
        // OpenRouter shows its models to everybody, so only this says something about the key.
        let path = if self.host.kind == Kind::OpenRouter { "key" } else { "models" };
        let answer = self.http.get(path).await.map_err(|trouble| trouble.error)?;
        let model = self.usual_model();
        if !self.host.is_local() || model.is_empty() {
            return Ok(());
        }
        let list = answer["data"].as_array().or(answer["models"].as_array()).map(Vec::as_slice).unwrap_or_default();
        let names: Vec<&str> = list.iter().filter_map(|m| m["id"].as_str().or(m["name"].as_str())).collect();
        // Ollama adds ":latest" to names without a version.
        let is_it = |name: &&str| *name == model || name.strip_suffix(":latest") == Some(model);
        match names.as_slice() {
            // Not every program has a list, and an empty one proves nothing.
            [] => Ok(()),
            _ if names.iter().any(is_it) => Ok(()),
            _ => {
                let some = names.iter().take(5).copied().collect::<Vec<_>>().join(", ");
                Err(ChatError::Other(format!("{} does not have the model \"{model}\". It has: {some}.", self.http.who)))
            }
        }
    }
}

pub struct Compatible {
    place: Place,
    setup: Setup,
    extras: Extras,
    prices: Prices,
    /// The part of every request that never changes.
    head: Map<String, Value>,
    messages: Vec<Value>,
    /// How many of these messages both sides agree on. Any after that belong to a turn
    /// that failed or was dropped, and are taken out before the next one.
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
    contact: Option<Instant>,
}

impl Compatible {
    pub fn new(mut setup: Setup, place: Place) -> Result<Compatible, ChatError> {
        // A model of Claude or OpenAI is left over from an earlier choice in the settings.
        let left_over = prices::find(&setup.model).is_some() && !place.usual_model().is_empty();
        if left_over || setup.model.trim().is_empty() {
            place.usual_model().clone_into(&mut setup.model);
        }
        // Programs on this PC often run just one model and need no name.
        if setup.model.is_empty() && !place.host.is_local() {
            return Err(ChatError::Other(format!("Please choose a model for {} in the settings.", place.http.who)));
        }
        let extras = LESSONS.apply(&place.lesson(&setup), Extras::wanted(&setup, &place.host));
        let messages: Vec<Value> = request::instructions(&setup.system).into_iter().collect();
        Ok(Compatible {
            head: request::head(&setup, &extras, &place.host),
            prices: Prices::flat(place.settings.price_in, place.settings.price_out),
            context: tokens_in(setup.system.len()),
            place,
            setup,
            extras,
            settled: messages.len(),
            messages,
            answered: false,
            waiting: Vec::new(),
            inbox: Inbox::default(),
            view: View::default(),
            meter: Meter::default(),
            added: 0,
            contact: None,
        })
    }

    /// Has a program on this PC load the model and read the beginning, by asking for an
    /// answer of a single token.
    async fn load_model(&self) -> Result<(), Trouble> {
        let mut head = self.head.clone();
        let limit = if head.contains_key("max_tokens") { "max_tokens" } else { "max_completion_tokens" };
        head.insert(limit.into(), 1.into());
        let mut messages = self.messages[..self.settled].to_vec();
        messages.push(json!({ "role": "user", "content": "." }));
        let http = &self.place.http;
        let mut stream = http.post("chat/completions", &Request { head: &head, messages: &messages }).await?;
        while http.next(&mut stream).await?.is_some() {}
        self.learn();
        Ok(())
    }

    /// The service took the request, so the next conversation can start with the same parts.
    fn learn(&self) {
        LESSONS.learn(&self.place.lesson(&self.setup), &Extras::wanted(&self.setup, &self.place.host), &self.extras);
    }

    /// Puts what is new at the end of the conversation.
    fn prepare(&mut self) -> Result<(), ChatError> {
        self.messages.truncate(self.settled);
        let mail = self.inbox.sort(&self.waiting);
        let new = request::messages(&mail, self.place.settings.sees, &mut self.view);
        if new.is_empty() {
            return Err(ChatError::Other("There is nothing to send to the model.".into()));
        }
        self.added = mail.tokens(PICTURE_TOKENS);
        self.messages.extend(new);
        request::forget_old_pictures(&mut self.messages, self.extras.pictures);
        Ok(())
    }

    /// Takes a complete answer into the conversation.
    fn settle(&mut self, mut answer: Answer, reply: &mut Reply) {
        self.learn();
        self.contact = Some(Instant::now());
        self.context = match answer.used {
            Some(used) => {
                self.meter.finish(Usage { cost: answer.cost.unwrap_or_else(|| self.prices.cost(&used)), ..used });
                sent(&used)
            }
            None => sent(&self.meter.give_up()),
        };
        reply.context = self.context;
        reply.end = answer.end;
        if answer.end == End::Refused {
            self.inbox.refused();
            reply.text = format!("{} stopped this answer.", self.place.http.who);
            return;
        }
        self.inbox.clear();
        self.waiting = std::mem::take(&mut answer.waiting);
        self.view = std::mem::take(&mut answer.view);
        self.messages.extend(answer.message());
        self.settled = self.messages.len();
        self.answered = true;
    }
}

impl Online for Compatible {
    type Answer = Answer;

    fn inbox(&mut self) -> &mut Inbox {
        &mut self.inbox
    }

    fn meter(&mut self) -> &mut Meter {
        &mut self.meter
    }

    async fn answer(&mut self, listener: &mut Listener<'_>, reply: &mut Reply) -> Result<(), ChatError> {
        self.prepare()?;
        let answer = ask_patiently(self, listener).await.map_err(|error| in_plain_words(error, &self.setup.model))?;
        self.settle(answer, reply);
        Ok(())
    }

    async fn ask(&mut self, listener: &mut Listener<'_>) -> Result<Answer, Trouble> {
        let http = &self.place.http;
        let mut stream = http.post("chat/completions", &Request { head: &self.head, messages: &self.messages }).await?;
        // Most services only say at the end what they have read, so until then this is a guess.
        self.meter.begin(Usage { input: self.context + self.added, ..Usage::default() }, self.prices);
        let mut answer = Answer::new(self.view.clone());
        let mut reading = Reading { setup: &self.setup, listener, meter: &mut self.meter, place: self.messages.len() };
        while let Some(event) = http.next(&mut stream).await? {
            if answer.take(&event, &http.who, &mut reading)? {
                http.hang_up(stream).await;
                break;
            }
        }
        if answer.finish(&mut reading) {
            Ok(answer)
        } else {
            Err(Trouble::offline(format!("{} broke off the connection", http.who)))
        }
    }

    /// The settings are only changed before the first answer, because later the beginning of
    /// the conversation should stay as it is. Too many pictures can turn up at any time.
    fn do_without(&mut self, trouble: &Trouble) -> bool {
        if !matches!(trouble.error, ChatError::Other(_)) {
            return false;
        }
        if let Some(fewer) = self.extras.with_fewer_pictures(&trouble.words) {
            self.extras = fewer;
            request::forget_old_pictures(&mut self.messages, self.extras.pictures);
            return true;
        }
        let Some(fewer) = self.extras.without(&trouble.words).filter(|_| !self.answered) else { return false };
        self.extras = fewer;
        self.head = request::head(&self.setup, &self.extras, &self.place.host);
        true
    }
}

/// Two complaints that people will meet with small models, said so that they can be fixed.
fn in_plain_words(error: ChatError, model: &str) -> ChatError {
    let ChatError::Other(words) = &error else { return error };
    let lower = words.to_lowercase();
    let cannot = ["support", "not enabled", "unsupported", "no endpoints"].iter().any(|w| lower.contains(w));
    if cannot && (lower.contains("tool") || lower.contains("function call")) {
        let says = sentence(words);
        return ChatError::Other(format!(
            "{model} can't use tools, so it can't do anything on the screen. Please pick another model. ({says})"
        ));
    }
    if cannot && ["image", "vision", "multimodal"].iter().any(|w| lower.contains(w)) {
        let says = sentence(words);
        return ChatError::Other(format!(
            "{model} can't see pictures. Say so in the settings, or pick another model. ({says})"
        ));
    }
    error
}

#[async_trait]
impl Chat for Compatible {
    async fn turn(
        &mut self,
        new: Vec<Input>,
        news: &mut (dyn FnMut(News) + Send),
        stop: &Stop,
    ) -> Result<Reply, ChatError> {
        patience::turn(self, new, news, stop).await
    }

    /// Opens the connection. A program on this PC also loads the model and reads the
    /// beginning, which can take longer than everything after it.
    async fn warm(&mut self) -> Result<(), ChatError> {
        if self.contact.is_some_and(|at| at.elapsed() < STAYS_OPEN) {
            return Ok(());
        }
        if self.place.host.is_local() && !self.answered {
            while let Err(trouble) = self.load_model().await {
                if !self.do_without(&trouble) {
                    return Err(in_plain_words(trouble.error, &self.setup.model));
                }
            }
        } else {
            self.place.check().await?;
        }
        self.contact = Some(Instant::now());
        Ok(())
    }

    fn spent(&self) -> Usage {
        self.meter.spent()
    }

    fn sees(&self) -> bool {
        self.place.settings.sees
    }
}
