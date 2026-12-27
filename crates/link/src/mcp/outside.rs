//! Other people's MCP servers, as tools for Glider.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::future::join_all;
use glider_core::{Approval, CallResult, Deck, Outside, Risk, Stop, Tool};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ClientCapabilities, ClientConfig, Implementation, ProtocolVersion, ToolAnnotations,
};
use rmcp::service::{ClientInitializeError, NotificationContext, RunningService, ServiceError};
use rmcp::{ClientHandler, RoleClient};
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};
use tokio_util::task::AbortOnDropHandle;

use super::hints::{self, Sounds};
use super::{failed, tidy};
use crate::child::{self, Child, Program, Started};
use crate::wording;

/// How long the app waits for servers at its start. Slower ones join in later.
const PATIENCE: Duration = Duration::from_millis(1200);
/// "npx" may have to download a server first.
const START: Duration = Duration::from_secs(90);
/// Right after Windows has started, the network may not be there yet. A server that
/// could not start is tried once more after this.
const SECOND_TRY: Duration = Duration::from_secs(10);
/// The longest one call may take.
const ANSWER: Duration = Duration::from_secs(600);
/// A server that ran this long has earned a new restart.
const HEALTHY: Duration = Duration::from_secs(300);
const DIED_EARLY: &str = "It stopped before it was ready.";

/// Starts the user's MCP servers, hidden, and gives each as a deck. Its tools are
/// called `<server>__<tool>`.
///
/// Returns within about a second. A server that needs longer is there all the same:
/// its tools appear once it has started. They all end when their decks are dropped.
pub async fn outside(list: &[Outside]) -> Vec<Arc<dyn Deck>> {
    let (decks, tried): (Vec<_>, Vec<_>) = names(list).into_iter().map(|(name, how)| Lent::start(name, how)).unzip();
    // Only the waiting ends here. The starting goes on by itself.
    let _ = timeout(PATIENCE, join_all(tried)).await;
    decks.into_iter().map(|deck| Arc::new(deck) as Arc<dyn Deck>).collect()
}

/// Starts one server just to see if it works, for the settings page. Gives its tools,
/// or what is wrong, in words for the user.
pub async fn check(server: &Outside) -> Result<Vec<Tool>, String> {
    let known = Arc::new(Mutex::new(Known::default()));
    Link::open(server, &server.name, known.clone()).await?;
    Ok(lock(&known).offered.clone())
}

/// Every server that is switched on, with a name of its own that every model accepts.
fn names(list: &[Outside]) -> Vec<(String, Outside)> {
    let mut named: Vec<(String, Outside)> = Vec::new();
    for how in list.iter().filter(|o| o.on) {
        let clean = tidy::safe(how.name.trim());
        let clean = if clean.is_empty() { "server".to_string() } else { clean };
        let taken = |n: &str| named.iter().any(|(name, _)| name == n);
        let mut name = clean.clone();
        let mut n = 2;
        while taken(&name) {
            name = format!("{clean}{n}");
            n += 1;
        }
        named.push((name, how.clone()));
    }
    named
}

/// What a server offers, in our words and in its own.
#[derive(Default)]
struct Known {
    offered: Vec<Tool>,
    originals: HashMap<String, Original>,
}

struct Original {
    name: String,
    title: String,
    hints: ToolAnnotations,
}

impl Known {
    fn learn(&mut self, server: &str, tools: Vec<rmcp::model::Tool>) {
        *self = Known::default();
        for tool in tools {
            let name = tidy::tool_name(server, &tool.name);
            if self.originals.contains_key(&name) {
                continue;
            }
            let hints = tool.annotations.unwrap_or_default();
            let title = tool.title.or_else(|| hints.title.clone()).unwrap_or_else(|| wording::title(&tool.name));
            let about = tidy::about(tool.description.as_deref().unwrap_or(&title));
            self.offered.push(Tool { name: name.clone(), about, schema: tidy::schema(&tool.input_schema) });
            self.originals.insert(name, Original { name: tool.name.into_owned(), title: wording::plain(&title), hints });
        }
    }
}

/// One server as a deck. Dropping it ends the server, also while it is still starting.
struct Lent {
    server: Arc<Server>,
    _starting: AbortOnDropHandle<()>,
}

impl Lent {
    /// Starts it in the background. The receiver hears when the first try is over.
    fn start(name: String, how: Outside) -> (Lent, oneshot::Receiver<()>) {
        let server = Arc::new(Server::new(name, how));
        let (tell, tried) = oneshot::channel();
        let same = server.clone();
        let starting = tokio::spawn(async move {
            // Why it failed is told by `check`, where the user can do something about it.
            let works = same.start(&mut *same.life.lock().await).await.is_ok();
            let _ = tell.send(());
            if !works {
                sleep(SECOND_TRY).await;
                let _ = same.wake().await;
            }
        });
        (Lent { server, _starting: AbortOnDropHandle::new(starting) }, tried)
    }
}

struct Server {
    /// What stands before the "__".
    name: String,
    how: Outside,
    known: Arc<Mutex<Known>>,
    life: tokio::sync::Mutex<Life>,
}

struct Life {
    link: Option<Arc<Link>>,
    since: Instant,
    /// It may be started once more.
    spare: bool,
    /// What went wrong the last time.
    why: String,
}

impl Server {
    fn new(name: String, how: Outside) -> Server {
        let life = Life { link: None, since: Instant::now(), spare: true, why: String::new() };
        Server { name, how, known: Arc::default(), life: tokio::sync::Mutex::new(life) }
    }

    /// The name the user has given it.
    fn title(&self) -> &str {
        Some(self.how.name.trim()).filter(|n| !n.is_empty()).unwrap_or(&self.name)
    }

    async fn start(&self, life: &mut Life) -> Result<Arc<Link>, String> {
        life.link = None;
        let opened = Link::open(&self.how, &self.name, self.known.clone()).await;
        life.since = Instant::now();
        match opened {
            Ok(link) => Ok(life.link.insert(Arc::new(link)).clone()),
            Err(why) => {
                life.why.clone_from(&why);
                Err(why)
            }
        }
    }

    /// The running server. If it has died, it is started again, but not for ever.
    async fn wake(&self) -> Result<Arc<Link>, String> {
        let mut life = self.life.lock().await;
        if let Some(link) = life.link.clone() {
            if link.is_open() {
                return Ok(link);
            }
            life.why = link.last_words().await;
        }
        let healthy = life.since.elapsed() > HEALTHY;
        if !(life.spare || healthy) {
            return Err(format!("“{}” keeps stopping. {}", self.title(), life.why));
        }
        let started = self.start(&mut life).await;
        // Only now. If the user stops the call before this, the start did not count.
        life.spare = false;
        started.map_err(|why| format!("“{}” had stopped and could not be started again. {why}", self.title()))
    }

    async fn ask(&self, original: String, input: Value) -> CallResult {
        let link = match self.wake().await {
            Ok(link) => link,
            Err(why) => return failed(why),
        };
        let mut asked = CallToolRequestParams::new(original);
        asked.arguments = match input {
            Value::Object(fields) => Some(fields),
            _ => None,
        };
        let answer = tokio::select! {
            biased;
            answer = link.server.call_tool_once(asked) => answer,
            _ = link.failed() => Err(ServiceError::TransportClosed),
        };
        match answer {
            Ok(CallToolResponse::Complete(got)) => tidy::result(got),
            Ok(CallToolResponse::InputRequired(_)) => failed(format!("“{}” wants to ask something first, which Glider can't pass on.", self.title())),
            Ok(_) => failed(format!("“{}” will do this later and did not say when. Glider can't wait for that.", self.title())),
            Err(ServiceError::McpError(e)) => failed(wording::cut(e.message.trim(), 2000)),
            Err(ServiceError::TransportClosed | ServiceError::TransportSend(_)) => failed(format!(
                "“{}” stopped while it did this. It may be half done, so look before you try again. {}",
                self.title(),
                link.last_words().await
            )),
            Err(ServiceError::ResponseTooLarge { .. }) => failed("The answer was too big. Ask for less at once."),
            Err(e) => failed(format!("“{}” gave an answer Glider doesn't understand: {}", self.title(), wording::cut(&e.to_string(), 300))),
        }
    }
}

#[async_trait]
impl Deck for Lent {
    fn tools(&self) -> Vec<Tool> {
        lock(&self.server.known).offered.clone()
    }

    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult {
        let original = lock(&self.server.known).originals.get(name).map(|o| o.name.clone());
        let Some(original) = original else { return failed(format!("There is no tool called {name}.")) };
        tokio::select! {
            biased;
            done = self.server.ask(original, input) => done,
            // Leaving a call behind also tells the server to stop it.
            _ = stop.cancelled() => failed("Stopped."),
            _ = sleep(ANSWER) => failed(format!("“{}” did not answer within {} minutes.", self.server.title(), ANSWER.as_secs() / 60)),
        }
    }

    fn risk(&self, name: &str, input: &Value) -> Option<Approval> {
        let known = lock(&self.server.known);
        let tool = known.originals.get(name)?;
        let risk = needs_yes(&tool.name, &tool.hints, input)?;
        Some(Approval {
            title: format!("Let “{}” do this: {}?", self.server.title(), tool.title),
            detail: wording::fields(input),
            yes: "Allow".into(),
            risk,
            area: None,
        })
    }
}

/// Whether to ask the user first, and what kind of thing it is.
fn needs_yes(name: &str, hints: &ToolAnnotations, input: &Value) -> Option<Risk> {
    let by_name = match hints::judge(name) {
        Sounds::Risky(risk) => Some(risk),
        _ => None,
    };
    let more_than_a_change = by_name.filter(|risk| *risk != Risk::Command);
    match (hints.read_only_hint, hints.destructive_hint) {
        // It says that it only looks, or only adds. Believed, unless its name plainly says more.
        (Some(true), _) => more_than_a_change,
        (_, Some(false)) => more_than_a_change,
        // It says that it changes things. Not saying how bad means the worst, by the rules of MCP.
        (_, Some(true)) | (Some(false), None) => Some(by_name.unwrap_or(Risk::Command)),
        (None, None) if hints::changes_a_database(input) => Some(by_name.unwrap_or(Risk::Command)),
        (None, None) => by_name,
    }
}

/// One running server.
struct Link {
    server: RunningService<RoleClient, Listener>,
    /// None only while this is being dropped.
    child: Option<Child>,
}

impl Link {
    async fn open(how: &Outside, name: &str, known: Arc<Mutex<Known>>) -> Result<Link, String> {
        let same = how.clone();
        // Looking through all folders and starting a program can take a while.
        let started = spawn_blocking(move || launch(&same)).await;
        let Started { child, into, out } = started.map_err(|_| format!("Glider could not start “{}”.", how.command))??;
        let listener = Listener { name: name.to_string(), known: known.clone() };
        let greeting = async {
            let server = rmcp::serve_client(listener, (out, into)).await.map_err(|e| greeting_failed(&e))?;
            let tools = server.list_all_tools().await.map_err(|e| format!("It did not give its list of tools: {e}"))?;
            Ok::<_, String>((server, tools))
        };
        let greeted = tokio::select! {
            biased;
            greeted = timeout(START, greeting) => greeted,
            _ = child.failed() => Ok(Err(DIED_EARLY.into())),
        };
        match greeted {
            Ok(Ok((server, tools))) => {
                lock(&known).learn(name, tools);
                Ok(Link { server, child: Some(child) })
            }
            Ok(Err(why)) => Err(format!("{why} {}", child.last_words().await)),
            Err(_) => Err(format!("It did not answer within {} seconds. {}", START.as_secs(), child.last_words().await)),
        }
    }

    fn is_open(&self) -> bool {
        !self.server.peer().is_transport_closed() && !self.child.as_ref().is_none_or(Child::has_failed)
    }

    /// Waits until the server has come to a bad end.
    async fn failed(&self) {
        if let Some(child) = &self.child {
            child.failed().await;
        }
    }

    async fn last_words(&self) -> String {
        match &self.child {
            Some(child) => child.last_words().await,
            None => String::new(),
        }
    }
}

impl Drop for Link {
    /// The server notices that it is no longer needed, because its input closes. It may
    /// still have something to write down.
    fn drop(&mut self) {
        if let (Some(child), Ok(tokio)) = (self.child.take(), Handle::try_current()) {
            tokio.spawn(child.farewell());
        }
    }
}

fn greeting_failed(e: &ClientInitializeError) -> String {
    match e {
        ClientInitializeError::ConnectionClosed(_) => DIED_EARLY.into(),
        ClientInitializeError::JsonRpcError(e) => format!("It refused to start: {}", wording::cut(e.message.trim(), 300)),
        _ => "It did not answer like an MCP server.".into(),
    }
}

fn launch(how: &Outside) -> Result<Started, String> {
    let command = how.command.trim().trim_matches('"');
    if command.is_empty() {
        return Err("It has no command yet.".into());
    }
    let path = child::find(command).ok_or_else(|| format!("“{command}” was not found on this PC. Is it installed?"))?;
    let env = how.env.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
    // Glider may have been started from anywhere. At home a server can at least write.
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).filter(|h| h.is_dir());
    let program = Program { path, args: how.args.clone(), env, without: &[], folder: home };
    program.start().map_err(|e| format!("“{command}” can't be started. {e}"))
}

/// Our side of the conversation with a server.
struct Listener {
    name: String,
    known: Arc<Mutex<Known>>,
}

impl ClientHandler for Listener {
    fn get_info(&self) -> ClientConfig {
        let me = Implementation::new("glider", env!("CARGO_PKG_VERSION")).with_title("Glider");
        ClientConfig::new(ClientCapabilities::default(), me).with_protocol_version(ProtocolVersion::LATEST_WITH_INITIALIZE)
    }

    async fn on_tool_list_changed(&self, context: NotificationContext<RoleClient>) {
        if let Ok(tools) = context.peer.list_all_tools().await {
            lock(&self.known).learn(&self.name, tools);
        }
    }
}

fn lock(known: &Mutex<Known>) -> MutexGuard<'_, Known> {
    known.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::toy::quickest;

    fn server(name: &str) -> Outside {
        Outside { name: name.into(), command: "x".into(), on: true, ..Outside::default() }
    }

    #[test]
    fn every_server_gets_a_name_of_its_own() {
        let off = Outside { on: false, ..server("off") };
        let list = [server("git hub"), off, server("git_hub"), server(" "), server("git/hub"), server("")];
        let got: Vec<String> = names(&list).into_iter().map(|(n, _)| n).collect();
        assert_eq!(got, ["git_hub", "git_hub2", "server", "git_hub3", "server2"]);
    }

    #[test]
    fn the_user_is_asked_when_it_matters() {
        let hints = |read: Option<bool>, destroy: Option<bool>| {
            let mut h = ToolAnnotations::new();
            (h.read_only_hint, h.destructive_hint) = (read, destroy);
            h
        };
        let (none, yes, no) = (None, Some(true), Some(false));
        let nothing = json!({});
        let cases = [
            // No hints: the name decides.
            ("read_file", none, none, None),
            ("write_file", none, none, Some(Risk::Command)),
            ("send_email", none, none, Some(Risk::Send)),
            ("sequentialthinking", none, none, None),
            // Hints count more, but a name that plainly says "send" counts most.
            ("write_file", yes, none, None),
            ("send_email", yes, none, Some(Risk::Send)),
            ("add_note", no, no, None),
            ("create_payment", no, no, Some(Risk::Pay)),
            ("browser_click", no, yes, Some(Risk::Command)),
            ("delete_note", no, yes, Some(Risk::Delete)),
            ("do_magic", no, none, Some(Risk::Command)),
        ];
        for (name, read, destroy, expected) in cases {
            assert_eq!(needs_yes(name, &hints(read, destroy), &nothing), expected, "{name} {read:?} {destroy:?}");
        }
        let drop = json!({"sql":"DROP TABLE users"});
        assert_eq!(needs_yes("query", &hints(none, none), &drop), Some(Risk::Command));
        // This server promises to look only, and the database holds it to that.
        assert_eq!(needs_yes("query", &hints(yes, none), &drop), None);
    }

    #[tokio::test]
    async fn a_missing_program_is_said_plainly() {
        let missing = Outside { command: "glider-no-such-program".into(), ..server("lost") };
        assert_eq!(check(&missing).await.unwrap_err(), "“glider-no-such-program” was not found on this PC. Is it installed?");
        assert_eq!(check(&Outside { command: "  ".into(), ..server("empty") }).await.unwrap_err(), "It has no command yet.");
        // The app gets a deck without tools and does not wait.
        let took = quickest(async || {
            let began = Instant::now();
            let decks = outside(std::slice::from_ref(&missing)).await;
            let took = began.elapsed();
            assert!(decks[0].tools().is_empty() && decks[0].call("lost__x", json!({}), &Stop::new()).await.failed);
            took
        });
        assert!(took.await < PATIENCE);
    }
}
