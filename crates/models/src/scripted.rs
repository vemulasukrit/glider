//! A pretend model that follows a script. It costs nothing and needs no internet, so it is
//! made for tests and for showing Glider to somebody.
//!
//! A script is a list of turns, written in Rust or as JSON:
//!
//! ```json
//! [
//!   { "wait_ms": 300, "thinking": "Looking for Paint", "text": "Opening Paint.",
//!     "calls": [ { "tool": "open", "input": { "what": "Paint" } } ] },
//!   { "calls": [ { "screen": [ { "do": "press", "on": { "at": { "x": 40, "y": 60 } } } ] } ] },
//!   { "calls": [ { "look": [0, 0, 400, 300] }, { "where": true } ] },
//!   { "error": "offline" },
//!   { "word_ms": 40, "text": "There you go.", "usage": { "input": 900, "output": 12, "cost": 0.0001 } }
//! ]
//! ```

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use glider_core::{Act, Call, Chat, ChatError, End, Input, News, Reply, Stop, Usage, Want};
use serde::Deserialize;
use serde_json::Value;

use crate::calls::COMPUTER;
use crate::listener::Listener;
use crate::prices::sent;

/// What the pretend model does in one turn.
#[derive(Clone, Debug, Default)]
pub struct Turn {
    /// Time to "think" before anything comes.
    pub wait_ms: u64,
    /// Pause between two words, to look like a real answer.
    pub word_ms: u64,
    pub thinking: String,
    pub text: String,
    pub calls: Vec<Want>,
    /// Usually worked out from the calls. Set it to pretend a refusal or a lack of room.
    pub end: Option<End>,
    pub usage: Usage,
    /// Fail with this after everything else was said.
    pub error: Option<ChatError>,
}

impl Turn {
    pub fn says(text: impl Into<String>) -> Turn {
        Turn { text: text.into(), ..Turn::default() }
    }

    pub fn wants(calls: impl Into<Vec<Want>>) -> Turn {
        Turn { calls: calls.into(), ..Turn::default() }
    }

    pub fn fails(error: ChatError) -> Turn {
        Turn { error: Some(error), ..Turn::default() }
    }
}

/// The pretend model. Clones follow the same script together, so a conversation that is
/// started afresh in the middle goes on where the one before it stopped.
#[derive(Clone, Debug, Default)]
pub struct Scripted {
    script: Arc<Mutex<Script>>,
    spent: Usage,
}

#[derive(Debug, Default)]
struct Script {
    turns: VecDeque<Turn>,
    heard: Vec<Vec<Input>>,
    warmed: usize,
    calls: usize,
}

impl Scripted {
    pub fn new(turns: impl IntoIterator<Item = Turn>) -> Scripted {
        let script = Script { turns: turns.into_iter().collect(), ..Script::default() };
        Scripted { script: Arc::new(Mutex::new(script)), spent: Usage::default() }
    }

    /// Reads a script written as JSON. The form is shown at the top of this module.
    pub fn from_json(text: &str) -> Result<Scripted, String> {
        let turns: Vec<Written> = serde_json::from_str(text).map_err(|e| format!("The script can't be read: {e}"))?;
        let turns: Result<Vec<Turn>, String> = turns.into_iter().map(Turn::try_from).collect();
        Ok(Scripted::new(turns?))
    }

    /// Everything it was told so far, turn by turn. Works on any clone, so a test can keep
    /// one and look at it while the other is being used.
    pub fn heard(&self) -> Vec<Vec<Input>> {
        self.lock().heard.clone()
    }

    /// How often it was asked to get ready.
    pub fn warmed(&self) -> usize {
        self.lock().warmed
    }

    /// How many turns of the script are left.
    pub fn left(&self) -> usize {
        self.lock().turns.len()
    }

    fn lock(&self) -> MutexGuard<'_, Script> {
        self.script.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes the next turn out of the script, with a number for each of its calls.
    fn next(&self, new: Vec<Input>) -> Option<(Turn, Vec<Call>)> {
        let mut script = self.lock();
        script.heard.push(new);
        let mut turn = script.turns.pop_front()?;
        let calls = std::mem::take(&mut turn.calls).into_iter().map(|what| {
            script.calls += 1;
            Call { id: format!("call_{}", script.calls), what }
        });
        let calls = calls.collect();
        Some((turn, calls))
    }
}

/// Plays one turn at the speed the script asks for.
async fn play(turn: Turn, calls: Vec<Call>, listener: &mut Listener<'_>) -> Result<End, ChatError> {
    let pause = |ms| tokio::time::sleep(Duration::from_millis(ms));
    pause(turn.wait_ms).await;
    listener.started();
    listener.thinking(&turn.thinking);
    listener.finish_note();
    for (n, word) in turn.text.split_inclusive(' ').enumerate() {
        if n > 0 && turn.word_ms > 0 {
            pause(turn.word_ms).await;
        }
        listener.text(word);
    }
    let usual_end = if calls.is_empty() { End::Finished } else { End::Calls };
    for call in calls {
        let name = if let Want::Tool { name, .. } = &call.what { name } else { COMPUTER };
        listener.call_started(name);
        listener.call(call);
    }
    match turn.error {
        Some(error) => Err(error),
        None => Ok(turn.end.unwrap_or(usual_end)),
    }
}

#[async_trait]
impl Chat for Scripted {
    async fn turn(
        &mut self,
        new: Vec<Input>,
        news: &mut (dyn FnMut(News) + Send),
        stop: &Stop,
    ) -> Result<Reply, ChatError> {
        let next = self.next(new);
        let (turn, calls) = next.ok_or_else(|| ChatError::Other("The script is over.".into()))?;
        self.spent += turn.usage;
        let mut reply = Reply { usage: turn.usage, context: sent(&turn.usage), ..Reply::default() };
        let mut listener = Listener::new(news);
        reply.end = tokio::select! {
            biased;
            () = stop.cancelled() => Err(ChatError::Stopped),
            end = play(turn, calls, &mut listener) => end,
        }?;
        listener.finish(&mut reply);
        Ok(reply)
    }

    async fn warm(&mut self) -> Result<(), ChatError> {
        self.lock().warmed += 1;
        Ok(())
    }

    fn spent(&self) -> Usage {
        self.spent
    }
}

/// A turn as it is written in JSON. A misspelled word is an error, because a script that
/// silently does something else is hard to find.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Written {
    wait_ms: u64,
    word_ms: u64,
    thinking: String,
    text: String,
    calls: Vec<WrittenCall>,
    end: String,
    usage: WrittenUsage,
    error: String,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct WrittenUsage {
    input: u64,
    cache_read: u64,
    cache_write: u64,
    output: u64,
    cost: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", untagged)]
enum WrittenCall {
    Tool {
        tool: String,
        #[serde(default)]
        input: Value,
    },
    Screen {
        screen: Vec<Act>,
    },
    Look {
        look: Value,
    },
    Where {
        #[serde(rename = "where")]
        _asked: bool,
    },
    Broken {
        broken: String,
    },
}

impl TryFrom<Written> for Turn {
    type Error = String;

    fn try_from(w: Written) -> Result<Turn, String> {
        let end = match w.end.as_str() {
            "" => None,
            "finished" => Some(End::Finished),
            "calls" => Some(End::Calls),
            "too_long" => Some(End::TooLong),
            "refused" => Some(End::Refused),
            other => return Err(format!("\"{other}\" is not an end. Use finished, calls, too_long or refused.")),
        };
        let pretend = || "This is only a script.".to_owned();
        let error = match w.error.as_str() {
            "" => None,
            "key" => Some(ChatError::Key(pretend())),
            "money" => Some(ChatError::Money(pretend())),
            "busy" => Some(ChatError::Busy(5)),
            "offline" => Some(ChatError::Offline(pretend())),
            "full" => Some(ChatError::Full),
            words => Some(ChatError::Other(words.to_owned())),
        };
        let calls: Result<Vec<Want>, String> = w.calls.into_iter().map(Want::try_from).collect();
        let WrittenUsage { input, cache_read, cache_write, output, cost } = w.usage;
        Ok(Turn {
            wait_ms: w.wait_ms,
            word_ms: w.word_ms,
            thinking: w.thinking,
            text: w.text,
            calls: calls?,
            end,
            usage: Usage { input, cache_read, cache_write, output, cost },
            error,
        })
    }
}

impl TryFrom<WrittenCall> for Want {
    type Error = String;

    fn try_from(call: WrittenCall) -> Result<Want, String> {
        Ok(match call {
            WrittenCall::Tool { tool, input } => {
                let input = if input.is_null() { Value::Object(Default::default()) } else { input };
                Want::Tool { name: tool, input }
            }
            WrittenCall::Screen { screen } => Want::Screen(screen),
            WrittenCall::Look { look: Value::Array(part) } => {
                let corners: Vec<i32> = part.iter().filter_map(|n| n.as_i64()?.try_into().ok()).collect();
                Want::Look(Some(
                    corners.try_into().map_err(|_| "\"look\" needs four whole numbers, or true for everything.")?,
                ))
            }
            WrittenCall::Look { .. } => Want::Look(None),
            WrittenCall::Where { .. } => Want::Where,
            WrittenCall::Broken { broken } => Want::Broken(broken),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glider_core::{Point, Target};
    use serde_json::json;
    use std::time::Instant;

    async fn turn(chat: &mut Scripted, words: &str) -> (Result<Reply, ChatError>, Vec<News>) {
        let mut heard = Vec::new();
        let mut hear = |n: News| heard.push(n);
        let reply = chat.turn(vec![Input::Text(words.into())], &mut hear, &Stop::new()).await;
        (reply, heard)
    }

    #[tokio::test]
    async fn a_script_in_json_is_played() {
        let mut chat = Scripted::from_json(
            r#"[
                { "thinking": "Looking for Paint", "text": "Opening it.",
                  "calls": [ { "tool": "open", "input": { "what": "Paint" } }, { "screen": [ { "do": "press", "on": { "at": { "x": 40, "y": 60 } } } ] } ],
                  "usage": { "input": 900, "cache_read": 100, "cost": 0.5 } },
                { "calls": [ { "look": [0, 0, 400, 300] }, { "look": true }, { "where": true }, { "broken": "oops" }, { "tool": "stop" } ] },
                { "error": "offline" },
                { "text": "No.", "end": "refused" }
            ]"#,
        )
        .unwrap();
        let watcher = chat.clone();
        let (reply, news) = turn(&mut chat, "Open Paint").await;
        let reply = reply.unwrap();
        let open = Want::Tool { name: "open".into(), input: json!({ "what": "Paint" }) };
        let press = Want::Screen(vec![Act::press(Target::At(Point::new(40, 60)))]);
        assert_eq!((reply.text.as_str(), reply.end, reply.context), ("Opening it.", End::Calls, 1_000));
        assert_eq!(reply.calls, [Call { id: "call_1".into(), what: open }, Call { id: "call_2".into(), what: press }]);
        assert_eq!(
            news[..4],
            [
                News::Started,
                News::Thinking("Looking for Paint".into()),
                News::Text("Opening ".into()),
                News::Text("it.".into())
            ]
        );
        assert_eq!(news[4], News::CallStarted { name: "open".into() });

        let wants: Vec<Want> = turn(&mut chat, "x").await.0.unwrap().calls.into_iter().map(|c| c.what).collect();
        let stop = Want::Tool { name: "stop".into(), input: json!({}) };
        assert_eq!(
            wants,
            [Want::Look(Some([0, 0, 400, 300])), Want::Look(None), Want::Where, Want::Broken("oops".into()), stop]
        );
        assert!(matches!(turn(&mut chat, "x").await.0, Err(ChatError::Offline(_))));
        assert_eq!(turn(&mut chat, "x").await.0.unwrap().end, End::Refused);
        assert!(matches!(turn(&mut chat, "x").await.0, Err(ChatError::Other(_))), "the script is over");
        assert_eq!((watcher.left(), watcher.heard().len(), chat.spent().cost), (0, 5, 0.5));
        assert!(matches!(&watcher.heard()[0][0], Input::Text(words) if words == "Open Paint"));
    }

    #[test]
    fn mistakes_in_a_script_are_found() {
        for (script, says) in [
            ("{", "can't be read"),
            (r#"[{ "txt": "typo" }]"#, "txt"),
            (r#"[{ "end": "never" }]"#, "never"),
            (r#"[{ "calls": [{ "look": [1, 2] }] }]"#, "four whole numbers"),
        ] {
            let problem = Scripted::from_json(script).unwrap_err();
            assert!(problem.contains(says), "{problem}");
        }
    }

    #[tokio::test]
    async fn it_can_be_stopped() {
        let mut chat = Scripted::new([Turn { wait_ms: 60_000, ..Turn::says("Never.") }, Turn::says("Still here.")]);
        let stop = Stop::new();
        let pressed = stop.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            pressed.cancel();
        });
        let began = Instant::now();
        assert_eq!(chat.turn(Vec::new(), &mut |_| {}, &stop).await.unwrap_err(), ChatError::Stopped);
        assert!(began.elapsed() < Duration::from_secs(5));
        assert_eq!(turn(&mut chat, "x").await.0.unwrap().text, "Still here.");
    }
}
