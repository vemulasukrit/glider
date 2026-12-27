//! The user's own Claude Code as a plain model: no tools, no files, no memory of its own,
//! only our words in and its words out. It is paid with the user's Claude plan.
//!
//! The program stays running between two turns. So a turn costs no start, and what was said
//! before is found again in the plan's cache. The fixed part (our own system prompt) goes
//! first and never changes during a conversation.
//!
//! When the program had to be started again it has forgotten everything. The next turn then
//! ends at once with [`ChatError::Full`], and nothing was sent: whoever leads the
//! conversation begins a new one, instead of talking to somebody who knows nothing.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use async_trait::async_trait;
use glider_core::{AgentNews, Chat, ChatError, Effort, End, Input, News, Picture, Reply, Setup, Stop, Usage};
use serde_json::Value;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use super::ask::{Nobody, Reply as Answer};
use super::claude::{Claude, SIGN_IN};
use super::driver::{Driver, Recipe, Speaker, Step, Tongue};
use super::pulse::Pulse;
use super::{Place, is_claude, locate, work_folder, write};
use crate::child::Program;

const SIGNED_OUT: &str = "Claude is signed out on this PC. Open a terminal, type claude auth login, and sign in there.";

/// Opens a conversation with a Claude model through the user's own Claude Code. Returns at
/// once; the program starts in the background and is usually ready when the first words are.
pub fn chat(setup: Setup) -> Result<Box<dyn Chat>, ChatError> {
    chat_in(setup, Place::default())
}

/// Like [`chat`], for programs in unusual places.
pub fn chat_in(setup: Setup, place: Place) -> Result<Box<dyn Chat>, ChatError> {
    Ok(chat_watched(setup, place)?.0)
}

/// Like [`chat_in`], and shows how long the program has been silent.
///
/// Who only has the [`Chat`] hears of its life too: while it works without a word, an empty
/// [`News::Thinking`] comes at most every few seconds, and only if the program has really said something.
pub fn chat_watched(setup: Setup, place: Place) -> Result<(Box<dyn Chat>, Pulse), ChatError> {
    if !is_claude(&setup.model) {
        return Err(ChatError::Other(format!("{} is not a Claude model. Please choose a model again in the settings.", setup.model)));
    }
    let recipe = Recipe { name: "Claude Code".into(), make: Box::new(move || speaker(&setup, &place)) };
    let driver = Driver::plain(recipe, std::sync::Arc::new(Nobody));
    let pulse = driver.pulse();
    Ok((Box::new(Plain { driver, spent: Usage::default() }), pulse))
}

fn speaker(setup: &Setup, place: &Place) -> Result<Speaker, ChatError> {
    let path = locate(place, "claude", "Claude Code", "claude.com/claude-code")?;
    // Two conversations may have different words, so each text gets a file of its own.
    let mut mark = DefaultHasher::new();
    setup.system.hash(&mut mark);
    let system = write(place, &format!("plain-{:08x}.md", mark.finish() as u32), &setup.system)?;
    let effort = match setup.effort {
        Effort::Quick | Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Extra => "xhigh",
        Effort::Max => "max",
    };
    let args = [
        "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages",
        // Nothing of the user's own set-up may add words or tools: they would cost on every turn.
        "--tools", "", "--strict-mcp-config", "--setting-sources", "", "--disable-slash-commands", "--no-chrome",
        // Pictures of the screen must not stay behind in its history.
        "--no-session-persistence", "--effort", effort, "--model", &setup.model, "--system-prompt-file", &system,
    ];
    // No side trips to the internet, and no update of a few hundred megabytes in the middle of a task.
    let mut env = vec!["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "DISABLE_AUTOUPDATER", "CLAUDE_CODE_DISABLE_AUTO_MEMORY"];
    if setup.effort == Effort::Quick && setup.model.contains("haiku") {
        // The larger models refuse to work without thinking.
        env.push("CLAUDE_CODE_DISABLE_THINKING");
    }
    let program = Program {
        path,
        args: args.map(String::from).to_vec(),
        env: env.into_iter().map(|name| (name.to_string(), "1".to_string())).collect(),
        without: &["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SSE_PORT", "CLAUDE_CODE_EFFORT_LEVEL", "MAX_THINKING_TOKENS"],
        folder: Some(work_folder(place)?),
    };
    Ok((program, Box::new(Quiet::default())))
}

struct Plain {
    driver: Driver,
    spent: Usage,
}

#[async_trait]
impl Chat for Plain {
    async fn turn(&mut self, new: Vec<Input>, news: &mut (dyn FnMut(News) + Send), stop: &Stop) -> Result<Reply, ChatError> {
        let (words, pictures) = together(new);
        let began = Instant::now();
        let since = || began.elapsed().as_millis().min(u32::MAX.into()) as u32;
        let mut reply = Reply { end: End::Finished, ..Reply::default() };
        let mut hear = |n: AgentNews| match n {
            AgentNews::Text(piece) => {
                let piece = piece.replace(HIDDEN, "");
                if reply.first_ms == 0 {
                    reply.first_ms = since().max(1);
                    news(News::Started);
                }
                reply.text.push_str(&piece);
                news(News::Text(piece));
            }
            AgentNews::Doing(what) => news(News::Thinking(what)),
            AgentNews::Spent(used) => reply.usage += used,
        };
        let result = self.driver.show(words, pictures, &mut hear, stop).await;
        // Also a turn that failed has used something.
        self.spent += reply.usage;
        let whole = result.map_err(explain)?.replace(HIDDEN, "");
        if reply.text.is_empty() {
            news(News::Text(whole.clone()));
            reply.text = whole;
        }
        let used = reply.usage;
        reply.context = used.input + used.cache_read + used.cache_write + used.output;
        reply.total_ms = since();
        Ok(reply)
    }

    /// Waits until the program is there. Costs nothing.
    async fn warm(&mut self) -> Result<(), ChatError> {
        self.driver.warm().await.map_err(explain)
    }

    fn spent(&self) -> Usage {
        self.spent
    }
}

/// Every picture that was given goes along, but only the newest of those that steps brought back.
pub(crate) fn together(new: Vec<Input>) -> (String, Vec<Picture>) {
    let (mut words, mut pictures, mut seen) = (Vec::new(), Vec::new(), None);
    for input in new {
        match input {
            Input::Text(text) => words.push(text),
            Input::Picture(p) => pictures.push(p),
            Input::Result(r) => {
                words.push(format!("{}: {}", if r.failed { "FAILED" } else { "RESULT" }, r.text));
                seen = r.picture.or(seen);
            }
        }
    }
    pictures.extend(seen);
    (no_files(&words.join("\n")), pictures)
}

/// Claude Code takes every word that begins with an @ for the name of a file, looks for it on the whole disk and puts
/// what it finds into the message. A screen full of places like "@120,40" cost half a minute that way, and a page that
/// somebody else wrote could have fetched the user's files. A mark that nobody sees before the @ ends both.
fn no_files(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut before = ' ';
    for c in text.chars() {
        if c == '@' && !before.is_alphanumeric() {
            out.push(HIDDEN);
        }
        out.push(c);
        before = c;
    }
    out
}

const HIDDEN: char = '\u{2060}';

/// Says what is wrong in one plain sentence.
fn explain(e: ChatError) -> ChatError {
    match e {
        ChatError::Other(words) if words == SIGN_IN => ChatError::Other(SIGNED_OUT.into()),
        ChatError::Money(words) => ChatError::Money(match plan().back() {
            Some(time) => format!("Your Claude plan's limit is reached. It opens again {time}."),
            None => format!("Your Claude plan's limit is reached. {words}"),
        }),
        other => other,
    }
}

// ---------------------------------------------------------------- the plan's own meter

/// How much of the user's plan is used, as Claude Code last reported it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plan {
    pub five_hours: Option<Window>,
    pub week: Option<Window>,
    /// The last request was refused. The number is when it opens again, in seconds since 1970.
    pub refused_until: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Window {
    /// From 0 to 1.
    pub used: f32,
    /// Seconds since 1970.
    pub resets: i64,
}

static PLAN: Mutex<Plan> = Mutex::new(Plan { five_hours: None, week: None, refused_until: None });

/// The newest state of the plan. Free: it comes along with the answers.
pub fn plan() -> Plan {
    *PLAN.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Plan {
    fn read(&mut self, info: &Value) {
        let window = |w: &Value| {
            let used = w["utilization"].as_f64()? as f32;
            Some(Window { used, resets: w["resetsAt"].as_i64()? })
        };
        self.five_hours = window(&info["unifiedWindows"]["five_hour"]).or(self.five_hours);
        self.week = window(&info["unifiedWindows"]["seven_day"]).or(self.week);
        match info["rateLimitType"].as_str() {
            Some("five_hour") => self.five_hours = window(info).or(self.five_hours),
            Some("seven_day") => self.week = window(info).or(self.week),
            _ => {}
        }
        self.refused_until = (info["status"] == "rejected").then(|| info["resetsAt"].as_i64()).flatten();
    }

    /// "at 15:00", or "on 26 December at 15:00" when it is not today.
    fn back(&self) -> Option<String> {
        const MONTHS: [&str; 12] =
            ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        let then = local(self.refused_until?)?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
        let today = local(now.as_secs() as i64)?;
        let time = format!("at {}:{:02}", then.wHour, then.wMinute);
        if (then.wDay, then.wMonth) == (today.wDay, today.wMonth) {
            return Some(time);
        }
        let month = MONTHS.get(usize::from(then.wMonth).checked_sub(1)?)?;
        Some(format!("on {} {month} {time}", then.wDay))
    }
}

/// A moment on the user's own clock.
fn local(seconds: i64) -> Option<SYSTEMTIME> {
    // Windows counts in tenths of a microsecond since the year 1601.
    let ticks = u64::try_from(seconds.checked_add(11_644_473_600)?).ok()?.checked_mul(10_000_000)?;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: both calls only read and write the values on our own stack.
    unsafe {
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut here).ok()?;
    }
    Some(here)
}

/// Claude Code's own way to speak, and one more thing it says: how full the plan is.
#[derive(Default)]
struct Quiet(Claude);

impl Tongue for Quiet {
    fn hello(&mut self) -> Vec<Step> {
        self.0.hello()
    }
    fn ask(&mut self, text: &str, pictures: &[Picture]) -> Vec<Step> {
        self.0.ask(text, pictures)
    }
    fn hear(&mut self, said: Value) -> Vec<Step> {
        if said["type"] == "rate_limit_event" {
            PLAN.lock().unwrap_or_else(PoisonError::into_inner).read(&said["rate_limit_info"]);
            return Vec::new();
        }
        self.0.hear(said)
    }
    fn answer(&mut self, key: &str, reply: Answer) -> Vec<Step> {
        self.0.answer(key, reply)
    }
    fn steer(&mut self, more: &str) -> Vec<Step> {
        self.0.steer(more)
    }
    fn stop(&mut self) -> Vec<Step> {
        self.0.stop()
    }
    fn sign_in(&self) -> String {
        self.0.sign_in()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn places_and_strangers_words_are_no_files() {
        let (sent, _) = together(vec![Input::Text("press @120,40 \"Save\"\n@C:\\secret.txt (@\"a b\") write to maya@example.com".into())]);
        // Claude Code looks for a file behind every @ at the start or behind a space, a bracket or a quote.
        let begins = |t: &str| t.char_indices().any(|(i, c)| c == '@' && t[..i].chars().last().is_none_or(|b| b != HIDDEN && !b.is_alphanumeric()));
        assert!(!begins(&sent), "{sent}");
        assert!(sent.contains("maya@example.com"));
        assert_eq!(sent.replace(HIDDEN, ""), "press @120,40 \"Save\"\n@C:\\secret.txt (@\"a b\") write to maya@example.com");
    }

    #[test]
    fn the_meter_is_read_in_both_forms() {
        let mut plan = Plan::default();
        plan.read(&json!({"status": "allowed", "resetsAt": 10, "rateLimitType": "five_hour", "utilization": 0.25}));
        assert_eq!((plan.five_hours, plan.week), (Some(Window { used: 0.25, resets: 10 }), None));
        plan.read(&json!({"status": "allowed", "unifiedWindows": {"five_hour": {"utilization": 0.3, "resetsAt": 11}, "seven_day": {"utilization": 0.1, "resetsAt": 12}}}));
        assert_eq!((plan.five_hours, plan.week), (Some(Window { used: 0.3, resets: 11 }), Some(Window { used: 0.1, resets: 12 })));
        assert_eq!((plan.refused_until, plan.back()), (None, None));
        plan.read(&json!({"status": "rejected", "resetsAt": 1_800_000_000, "rateLimitType": "five_hour"}));
        assert_eq!(plan.refused_until, Some(1_800_000_000));
        let back = plan.back().unwrap();
        assert!(back.starts_with("on 1") && back.contains("January at "), "{back}");
    }

    #[test]
    fn all_pictures_and_all_words_go_along() {
        let p = |w| crate::pictures::samples::png(w, 10, 60);
        let (words, pictures) = together(vec![Input::Text("a".into()), Input::Picture(p(1)), Input::Text("b".into()), Input::Picture(p(2))]);
        assert_eq!((words.as_str(), pictures.iter().map(|p| p.w).collect::<Vec<_>>()), ("a\nb", vec![1, 2]));
    }
}
