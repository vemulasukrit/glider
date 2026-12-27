//! Conversations with Claude, through Anthropic's own library.

mod cost;
mod kinds;
mod request;
mod screen;
mod trouble;

use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anthropic::transport::SharedHttpClient;
use anthropic::types::beta::messages::{
    BetaContentBlock, BetaContentBlockDelta, BetaContentBlockStartEventContentBlock as Start, BetaMessage,
    BetaMessageParam, BetaMessageStreamEvent as Event, BetaStopDetails, BetaStopReason, BetaToolUseBlock,
    MessageCreateParams,
};
use anthropic::types::models::ModelListParams;
use anthropic::{Client, ClientBuilder};
use async_trait::async_trait;
use glider_core::{Call, Chat, ChatError, End, Engine, Input, News, Reply, Setup, Stop, Usage, Want};

use self::cost::bill;
use self::kinds::Kind;
use self::request::Extras;
use crate::calls::{self, COMPUTER};
use crate::inbox::{Inbox, Waiting};
use crate::keys;
use crate::lessons::Lessons;
use crate::listener::Listener;
use crate::meter::Meter;
use crate::patience::{self, Online, ask_patiently};
use crate::prices::{self, Prices};
use crate::trouble::{Trouble, sentence};
use crate::view::View;

/// How long the first sign of an answer may take, and the longest silence after that. The
/// API sends a sign of life at least twice a minute, also while the model thinks.
const FIRST_SIGN: Duration = Duration::from_secs(60);
const SILENCE: Duration = Duration::from_secs(90);

/// Small requests that need no answer from the model are done at once or not at all.
const SMALL_QUESTION: Duration = Duration::from_secs(20);

/// The cache forgets after five minutes without use, and an unused connection is closed
/// after one.
const STAYS_FILLED: Duration = Duration::from_secs(4 * 60);
const STAYS_OPEN: Duration = Duration::from_secs(50);

/// The model may pause in the middle of long web research. It is told to go on this often.
const MOST_PAUSES: u32 = 5;

/// Parts of a request that accounts were not allowed to use.
static LESSONS: Lessons<Extras> = Lessons::new();

/// What the history ends with, as far as it limits what may be sent next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ends {
    Openly,
    /// The model paused. It goes on when the same conversation is sent again, or listens
    /// to something new.
    Paused,
    /// One of the API's own tools is still at work. Nothing but results may be sent, and
    /// if there are none, the same conversation again.
    WithToolAtWork,
}

pub struct Claude {
    client: Client,
    setup: Setup,
    kind: Kind,
    extras: Extras,
    most_output: u32,
    prices: Prices,
    /// The next request, with the whole conversation so far.
    params: MessageCreateParams,
    /// How many of its messages both sides agree on. Any after that belong to a turn that
    /// failed or was dropped, and are taken out before the next one.
    settled: usize,
    ends: Ends,
    waiting: Vec<Waiting>,
    inbox: Inbox,
    view: View,
    meter: Meter,
    /// When the cache was filled, and when Claude was last heard from.
    filled: Option<Instant>,
    contact: Option<Instant>,
}

/// One complete answer.
pub struct Answer {
    /// Without calls that were cut off in the middle and without empty text, because the
    /// API does not take those back.
    message: BetaMessage,
    waiting: Vec<Waiting>,
    view: View,
}

/// What a request carried.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sent {
    Everything,
    OnlyResults,
    /// The same conversation again, so that a paused model goes on.
    Nothing,
}

/// Connects with the saved key, or else with the sign-in that Anthropic's library finds.
///
/// All conversations share one HTTP connection, so a new one does not have to set up its
/// own. Each client holds its key only as long as it is used.
pub fn client() -> Result<Client, ChatError> {
    static WIRE: OnceLock<SharedHttpClient> = OnceLock::new();
    let saved = keys::name_of(&Engine::Claude).and_then(|name| keys::load(&name));
    let mut builder = match &saved {
        Some(key) => Client::builder().api_key(key.reveal()),
        None => ClientBuilder::from_env(),
    };
    if let Some(wire) = WIRE.get() {
        builder = builder.http_client(wire.clone());
    }
    let client = builder.build().map_err(|e| ChatError::Other(sentence(&e.to_string())))?;
    WIRE.get_or_init(|| client.http_client());
    Ok(client)
}

/// Finds out for free whether the key works.
pub async fn check(client: &Client) -> Result<(), ChatError> {
    let ask = client.models().list(ModelListParams::new().limit(1)).max_retries(1).total_timeout(SMALL_QUESTION);
    ask.await.map(|_| ()).map_err(|e| trouble::of_call(&e).error)
}

impl Claude {
    pub fn new(setup: Setup, client: Client) -> Claude {
        let kind = kinds::kind(&setup.model);
        let extras = LESSONS.apply(&place(&client, &setup), Extras::wanted(&setup, &kind));
        let most_output = prices::find(&setup.model).map_or(64_000, |m| m.max_output);
        Claude {
            client,
            params: request::first(&setup, &kind, &extras, most_output),
            prices: prices::or_dearest(&setup.model, &Engine::Claude),
            setup,
            kind,
            extras,
            most_output,
            settled: 0,
            ends: Ends::Openly,
            waiting: Vec::new(),
            inbox: Inbox::default(),
            view: View::default(),
            meter: Meter::default(),
            filled: None,
            contact: None,
        }
    }

    /// Puts what is new at the end of the request.
    fn prepare(&mut self) -> Result<Sent, ChatError> {
        self.params.messages.truncate(self.settled);
        let only_results = self.ends == Ends::WithToolAtWork;
        let mail = self.inbox.sort(&self.waiting);
        let sent = match request::message(&mail, only_results, &mut self.view) {
            Some(message) => {
                self.params.messages.push(message);
                if only_results { Sent::OnlyResults } else { Sent::Everything }
            }
            None if self.ends == Ends::Openly => {
                return Err(ChatError::Other("There is nothing to send to the model.".into()));
            }
            None => Sent::Nothing,
        };
        request::mark(&mut self.params.messages);
        Ok(sent)
    }

    /// Has the provider read and store tools and system prompt, without asking for an
    /// answer. That costs a fraction of a cent, and the first real request, which would
    /// have to pay it anyway, starts much sooner.
    async fn fill_cache(&mut self) -> Result<(), ChatError> {
        loop {
            // Titles only exist in streams, and this answer is empty anyway.
            let extras = Extras { titles: false, ..self.extras.clone() };
            let mut params = request::first(&self.setup, &self.kind, &extras, self.most_output);
            params.max_tokens = 0;
            params.messages = vec![BetaMessageParam::user(".")];
            let request = self.client.beta().messages().create(params).max_retries(0).total_timeout(SMALL_QUESTION);
            match request.await {
                Ok(message) => {
                    self.learn();
                    self.meter.finish(bill(&message.usage, &self.prices).used);
                    (self.filled, self.contact) = (Some(Instant::now()), Some(Instant::now()));
                    return Ok(());
                }
                Err(e) => {
                    let trouble = trouble::of_call(&e);
                    if !self.do_without(&trouble) {
                        return Err(trouble.error);
                    }
                }
            }
        }
    }

    /// Takes a complete answer into the conversation.
    fn settle(&mut self, answer: Answer, sent: Sent, reply: &mut Reply) -> Result<(), ChatError> {
        self.learn();
        let Answer { mut message, waiting, view } = answer;
        let bill = bill(&message.usage, &self.prices);
        self.meter.finish(bill.used);
        self.contact = Some(Instant::now());
        reply.context = bill.context;

        let reason = message.stop_reason.take();
        if matches!(reason, Some(BetaStopReason::ModelContextWindowExceeded)) {
            return Err(ChatError::Full);
        }
        if matches!(reason, Some(BetaStopReason::Refusal)) {
            self.inbox.refused();
            reply.end = End::Refused;
            reply.text = refusal(message.stop_details.as_ref());
            return Ok(());
        }
        match sent {
            Sent::Everything => self.inbox.clear(),
            Sent::OnlyResults => self.inbox.results_delivered(),
            Sent::Nothing => {}
        }
        let at_work = tools_at_work(&message);
        let paused = matches!(reason, Some(BetaStopReason::PauseTurn | BetaStopReason::ServerTimeout));
        self.ends = if !at_work.is_empty() && (paused || matches!(reason, Some(BetaStopReason::ToolUse))) {
            Ends::WithToolAtWork
        } else if paused {
            Ends::Paused
        } else {
            Ends::Openly
        };
        if self.ends == Ends::Openly {
            // The answer was cut off before these tools ran, and now they never will.
            message.content.retain(|block| block.id().is_none_or(|id| !at_work.iter().any(|w| w == id)));
        }
        reply.end = match reason {
            Some(BetaStopReason::MaxTokens) => End::TooLong,
            _ if !waiting.is_empty() => End::Calls,
            _ => End::Finished,
        };
        self.waiting = waiting;
        self.view = view;
        self.keep(message);
        Ok(())
    }

    /// The API took the request, so the next conversation can start with the same parts.
    fn learn(&self) {
        LESSONS.learn(&place(&self.client, &self.setup), &Extras::wanted(&self.setup, &self.kind), &self.extras);
    }

    /// Adds the answer to the history exactly as it came.
    fn keep(&mut self, message: BetaMessage) {
        if !message.content.is_empty() {
            self.params.messages.push(BetaMessageParam::from(message));
        }
        self.settled = self.params.messages.len();
    }
}

impl Online for Claude {
    type Answer = Answer;

    fn inbox(&mut self) -> &mut Inbox {
        &mut self.inbox
    }

    fn meter(&mut self) -> &mut Meter {
        &mut self.meter
    }

    /// Usually this is one request. It takes more when the model pauses.
    async fn answer(&mut self, listener: &mut Listener<'_>, reply: &mut Reply) -> Result<(), ChatError> {
        let mut pauses = 0;
        loop {
            listener.paragraph();
            let sent = self.prepare()?;
            let answer = ask_patiently(self, listener).await?;
            self.settle(answer, sent, reply)?;
            if reply.end != End::Finished {
                return Ok(());
            }
            if self.ends == Ends::Openly {
                // Words that had to wait for a tool of the API are delivered now.
                if self.inbox.sort(&[]).extras.is_empty() {
                    return Ok(());
                }
            } else {
                pauses += 1;
                if pauses > MOST_PAUSES {
                    reply.end = End::TooLong;
                    return Ok(());
                }
            }
        }
    }

    async fn ask(&mut self, listener: &mut Listener<'_>) -> Result<Answer, Trouble> {
        let request = self.client.beta().messages().create_stream(&self.params).accumulate();
        let request = request.max_retries(0).timeout(FIRST_SIGN).read_timeout(SILENCE);
        let mut stream = request.await.map_err(|e| trouble::of_call(&e))?;
        let mut view = self.view.clone();
        let mut whole = HashSet::new();
        let mut waiting = Vec::new();
        while let Some(event) = stream.try_next().await.map_err(|e| trouble::of_stream(&e))? {
            match event {
                Event::MessageStart(e) => {
                    listener.started();
                    self.meter.begin(bill(&e.message.usage, &self.prices).used, self.prices);
                }
                Event::ContentBlockStart(e) => announce(&e.content_block, listener),
                Event::ContentBlockDelta(e) => match e.delta {
                    BetaContentBlockDelta::Text(d) => {
                        self.meter.wrote(d.text.len());
                        listener.text(&d.text);
                    }
                    BetaContentBlockDelta::InputJson(d) => self.meter.wrote(d.partial_json.len()),
                    BetaContentBlockDelta::Thinking(d) => listener.thinking(&d.thinking),
                    _ => {}
                },
                Event::ContentBlockStop(e) => {
                    let Ok(index) = usize::try_from(e.index) else { continue };
                    whole.insert(index);
                    match stream.message_so_far().and_then(|m| m.content.get(index)) {
                        Some(BetaContentBlock::ToolUse(block)) => {
                            let call = Call { id: block.id.clone(), what: understand(&self.setup, block, &mut view) };
                            waiting.push(Waiting::new(&call, is_built_in(block)));
                            listener.call(call);
                        }
                        Some(BetaContentBlock::Thinking(_)) => listener.finish_note(),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        let mut message = stream.final_message().await.map_err(|e| trouble::of_stream(&e))?;
        let mut index = 0;
        message.content.retain(|block| {
            let is_whole = whole.contains(&index);
            index += 1;
            match block {
                BetaContentBlock::ToolUse(_) | BetaContentBlock::ServerToolUse(_) => is_whole,
                BetaContentBlock::Text(t) => !t.text.is_empty(),
                _ => true,
            }
        });
        Ok(Answer { message, waiting, view })
    }

    /// Leaves out an optional part that this account may not use. Only possible before the
    /// first answer, because later the beginning of the conversation must not change.
    fn do_without(&mut self, trouble: &Trouble) -> bool {
        if self.settled > 0 || !matches!(trouble.error, ChatError::Other(_)) {
            return false;
        }
        let Some(fewer) = self.extras.without(&trouble.words, &self.setup.model) else { return false };
        let messages = std::mem::take(&mut self.params.messages);
        self.extras = fewer;
        self.params = request::first(&self.setup, &self.kind, &self.extras, self.most_output);
        self.params.messages = messages;
        true
    }
}

#[async_trait]
impl Chat for Claude {
    async fn turn(
        &mut self,
        new: Vec<Input>,
        news: &mut (dyn FnMut(News) + Send),
        stop: &Stop,
    ) -> Result<Reply, ChatError> {
        patience::turn(self, new, news, stop).await
    }

    /// Before the first question the cache is filled. Later an open connection is all that
    /// can be prepared, and that is free.
    async fn warm(&mut self) -> Result<(), ChatError> {
        let old = |at: Option<Instant>, limit: Duration| at.is_none_or(|at| at.elapsed() >= limit);
        if self.settled == 0 && self.params.system.is_some() && old(self.filled, STAYS_FILLED) {
            return self.fill_cache().await;
        }
        if old(self.contact, STAYS_OPEN) {
            check(&self.client).await?;
            self.contact = Some(Instant::now());
        }
        Ok(())
    }

    fn spent(&self) -> Usage {
        self.meter.spent()
    }

    fn picture_box(&self) -> (u32, u32) {
        prices::find(&self.setup.model).map_or((1176, 784), |m| m.picture_box)
    }
}

/// Where a lesson counts: one model at one address.
fn place(client: &Client, setup: &Setup) -> String {
    format!("{} {}", client.base_url(), setup.model)
}

/// Tells the listener what kind of block begins.
fn announce(block: &Start, listener: &mut Listener<'_>) {
    match block {
        Start::Text(t) => listener.text(&t.text),
        Start::ToolUse(b) => {
            listener.paragraph();
            listener.call_started(if is_built_in(b) { COMPUTER } else { &b.name });
        }
        Start::ServerToolUse(b) => {
            listener.paragraph();
            listener.call_started(b.name.as_str());
        }
        _ => listener.paragraph(),
    }
}

fn is_built_in(block: &BetaToolUseBlock) -> bool {
    block.toolset_name.as_deref() == Some(request::TOOLSET)
}

/// Works out what a call wants. Whatever is wrong with it is said in words for the model.
fn understand(setup: &Setup, block: &BetaToolUseBlock, view: &mut View) -> Want {
    // The library puts text that is not JSON under this name.
    if block.input.get("INVALID_JSON").is_some() {
        return Want::Broken(format!("The input of {} was not valid JSON.", block.name));
    }
    if is_built_in(block) {
        return screen::read(&block.name, &block.input, view);
    }
    calls::own_tool(setup, &block.name, block.input.clone(), view)
}

/// The API's own tools that were started and have no result yet, by their id.
fn tools_at_work(message: &BetaMessage) -> Vec<String> {
    let done: HashSet<&str> = message.content.iter().filter_map(BetaContentBlock::tool_use_id).collect();
    let started = message.content.iter().filter_map(|block| match block {
        BetaContentBlock::ServerToolUse(b) => Some(b.id.as_str()),
        _ => None,
    });
    started.filter(|id| !done.contains(id)).map(str::to_owned).collect()
}

fn refusal(details: Option<&BetaStopDetails>) -> String {
    let why = match details {
        Some(BetaStopDetails::Refusal(r)) => r.explanation.as_deref().unwrap_or_default(),
        _ => "",
    };
    if why.is_empty() { "Claude declined this request.".into() } else { sentence(why) }
}
