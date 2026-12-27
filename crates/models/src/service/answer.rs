//! Puts an answer together from the pieces a service sends.
//!
//! Every service follows OpenAI's format, and nearly every one bends it a little. This
//! reads all the forms that are known to be out there.

use glider_core::{Call, End, Setup, Usage};
use serde_json::{Map, Value, json};

use super::think::{Piece, Splitter};
use crate::calls::own_tool_from_text;
use crate::inbox::Waiting;
use crate::listener::Listener;
use crate::meter::Meter;
use crate::trouble::{Complaint, Trouble};
use crate::view::View;

#[derive(Debug, Default)]
pub struct Answer {
    pub waiting: Vec<Waiting>,
    pub view: View,
    pub end: End,
    /// Missing if the service did not count.
    pub used: Option<Usage>,
    /// The price, if the service says it itself.
    pub cost: Option<f64>,
    /// The service said that the answer is over.
    over: bool,
    /// Why it ended, in the service's words.
    reason: String,
    splitter: Splitter,
    words: String,
    calls: Vec<Building>,
    /// Thoughts in the two forms that some services want back with the next request.
    thoughts: String,
    sealed: Vec<Value>,
}

/// A call that is still arriving.
#[derive(Debug, Default)]
struct Building {
    index: Option<u64>,
    id: String,
    name: String,
    input: String,
    /// Fields that only this service knows, for example Gemini's signatures. Without them
    /// it refuses the next request.
    more: Map<String, Value>,
    passed_on: bool,
}

impl Building {
    fn is_whole(&self) -> bool {
        serde_json::from_str::<Value>(&self.input).is_ok_and(|input| input.is_object())
    }
}

/// What an answer is read with.
pub struct Reading<'a, 'b> {
    pub setup: &'a Setup,
    pub listener: &'a mut Listener<'b>,
    pub meter: &'a mut Meter,
    /// How many messages came before, which makes ids that a service left out unique.
    pub place: usize,
}

impl Answer {
    pub fn new(view: View) -> Answer {
        Answer { view, ..Answer::default() }
    }

    /// Takes the data of one event. Some services put several lines of JSON into one. True
    /// if nothing comes after it.
    pub fn take(&mut self, event: &str, who: &str, r: &mut Reading<'_, '_>) -> Result<bool, Trouble> {
        if let Ok(chunk) = serde_json::from_str(event) {
            self.take_chunk(&chunk, who, r)?;
            return Ok(false);
        }
        for line in event.lines().map(str::trim) {
            if line == "[DONE]" {
                self.over = true;
                return Ok(true);
            }
            if let Ok(chunk) = serde_json::from_str(line) {
                self.take_chunk(&chunk, who, r)?;
            }
        }
        Ok(false)
    }

    fn take_chunk(&mut self, chunk: &Value, who: &str, r: &mut Reading<'_, '_>) -> Result<(), Trouble> {
        if chunk.get("error").is_some_and(|e| !e.is_null()) {
            return Err(Complaint::from_json(chunk).sort(who));
        }
        r.listener.started();
        for usage in [&chunk["usage"], &chunk["x_groq"]["usage"]] {
            if usage.is_object() {
                self.count(usage);
            }
        }
        let choice = &chunk["choices"][0];
        // A complete answer has a message where a stream has pieces.
        let piece = [&choice["delta"], &choice["message"]].into_iter().find(|p| p.is_object());
        if let Some(piece) = piece {
            self.take_piece(piece, r);
        }
        if let Some(reason) = choice["finish_reason"].as_str().filter(|r| !r.is_empty()) {
            reason.clone_into(&mut self.reason);
            self.over = true;
        }
        Ok(())
    }

    fn take_piece(&mut self, piece: &Value, r: &mut Reading<'_, '_>) {
        for name in ["reasoning_content", "reasoning"] {
            if let Some(thought) = piece[name].as_str().filter(|t| !t.is_empty()) {
                r.listener.thinking(thought);
                if name == "reasoning_content" {
                    self.thoughts.push_str(thought);
                }
                break;
            }
        }
        for detail in piece["reasoning_details"].as_array().into_iter().flatten() {
            self.seal(detail);
        }
        // Words usually come as text, and from a few services as a list of parts.
        match &piece["content"] {
            Value::String(text) => self.say(text, r),
            Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).for_each(|text| self.say(text, r)),
            _ => {}
        }
        for call in piece["tool_calls"].as_array().into_iter().flatten() {
            self.take_call(call, r);
        }
    }

    fn say(&mut self, text: &str, r: &mut Reading<'_, '_>) {
        r.meter.wrote(text.len());
        let pieces = self.splitter.feed(text);
        self.pass_on(pieces, r);
    }

    fn pass_on(&mut self, pieces: Vec<Piece>, r: &mut Reading<'_, '_>) {
        for piece in pieces {
            match piece {
                Piece::Words(words) => {
                    r.listener.text(&words);
                    self.words.push_str(&words);
                }
                Piece::Thought(thought) => r.listener.thinking(&thought),
            }
        }
    }

    /// Puts one piece of a call where it belongs.
    fn take_call(&mut self, piece: &Value, r: &mut Reading<'_, '_>) {
        let index = piece["index"].as_u64();
        let id = piece["id"].as_str().unwrap_or_default();
        let same =
            |b: &Building| (index.is_none() || b.index == index) && (id.is_empty() || b.id.is_empty() || b.id == id);
        // A piece without any number or name belongs to the call before it. Some services
        // give every call the number 0, and then only a new id tells them apart.
        let found =
            if index.is_none() && id.is_empty() && piece["function"]["name"].as_str().is_some_and(|n| !n.is_empty()) {
                None
            } else {
                self.calls.iter().rposition(same)
            };
        let at = found.unwrap_or_else(|| {
            self.pass_on_calls(false, r);
            self.calls.push(Building { index, ..Building::default() });
            self.calls.len() - 1
        });
        let call = &mut self.calls[at];
        if call.id.is_empty() {
            id.clone_into(&mut call.id);
        }
        if call.name.is_empty()
            && let Some(name) = piece["function"]["name"].as_str().filter(|n| !n.is_empty())
        {
            name.clone_into(&mut call.name);
            r.listener.paragraph();
            r.listener.call_started(name);
        }
        match &piece["function"]["arguments"] {
            Value::String(text) => call.input.push_str(text),
            Value::Null => {}
            // Ollama and some others send the finished input as JSON.
            whole => call.input = whole.to_string(),
        }
        r.meter.wrote(piece["function"]["arguments"].as_str().map_or(0, str::len));
        for (name, value) in piece.as_object().into_iter().flatten() {
            if !matches!(name.as_str(), "index" | "id" | "type" | "function") && !value.is_null() {
                call.more.insert(name.clone(), value.clone());
            }
        }
    }

    /// Passes on the calls that are complete, or all of them once the answer is over. Most
    /// services write one call after the other, but they are free to mix them.
    fn pass_on_calls(&mut self, all: bool, r: &mut Reading<'_, '_>) {
        for at in 0..self.calls.len() {
            if self.calls[at].passed_on {
                continue;
            }
            if !all && !self.calls[at].is_whole() {
                return;
            }
            let taken = self.calls[at].id.is_empty() || self.calls[..at].iter().any(|c| c.id == self.calls[at].id);
            let call = &mut self.calls[at];
            call.passed_on = true;
            if taken {
                call.id = format!("call_{}_{at}", r.place);
            }
            let what = own_tool_from_text(r.setup, &call.name, &call.input, &mut self.view);
            let call = Call { id: call.id.clone(), what };
            self.waiting.push(Waiting::new(&call, false));
            r.listener.call(call);
        }
    }

    /// Collects thoughts that only the service itself can read. They come in pieces that
    /// belong together when kind and number are the same.
    fn seal(&mut self, piece: &Value) {
        let same =
            |old: &Value| old["type"] == piece["type"] && old["index"] == piece["index"] && !piece["index"].is_null();
        let Some(old) = self.sealed.last_mut().filter(|old| same(old)) else {
            self.sealed.push(piece.clone());
            return;
        };
        for (name, value) in piece.as_object().into_iter().flatten() {
            match (&mut old[name.as_str()], value) {
                (_, Value::Null) => {}
                (Value::String(so_far), Value::String(more))
                    if matches!(name.as_str(), "text" | "summary" | "data") =>
                {
                    so_far.push_str(more)
                }
                (field, value) => *field = value.clone(),
            }
        }
    }

    fn count(&mut self, usage: &Value) {
        let number = |path: &str| usage.pointer(path).and_then(Value::as_u64).unwrap_or_default();
        let cache_read = number("/prompt_tokens_details/cached_tokens").max(number("/prompt_cache_hit_tokens"));
        let cache_write = number("/prompt_tokens_details/cache_write_tokens");
        self.used = Some(Usage {
            input: number("/prompt_tokens").saturating_sub(cache_read + cache_write),
            cache_read,
            cache_write,
            output: number("/completion_tokens"),
            cost: 0.0,
        });
        self.cost = usage["cost"].as_f64().or(self.cost);
    }

    /// The connection is over. False if the answer was not.
    pub fn finish(&mut self, r: &mut Reading<'_, '_>) -> bool {
        let rest = self.splitter.finish();
        self.pass_on(rest, r);
        if !self.over {
            return false;
        }
        let too_long = matches!(self.reason.as_str(), "length" | "max_tokens" | "model_length");
        if too_long {
            // The call that was being written when the room ran out is only half there.
            self.calls.pop_if(|call| !call.passed_on && !call.is_whole());
        }
        self.pass_on_calls(true, r);
        self.end = match self.reason.as_str() {
            _ if too_long => End::TooLong,
            _ if !self.waiting.is_empty() => End::Calls,
            "content_filter" | "refusal" | "safety" => End::Refused,
            _ => End::Finished,
        };
        true
    }

    /// The answer as it goes into the history. `None` if there was nothing in it.
    pub fn message(self) -> Option<Value> {
        let mut message = Map::from_iter([("role".to_owned(), json!("assistant"))]);
        if self.calls.is_empty() {
            message.insert("content".into(), json!(self.words));
            return (!self.words.is_empty()).then_some(Value::Object(message));
        }
        let words = if self.words.is_empty() { Value::Null } else { json!(self.words) };
        message.insert("content".into(), words);
        // While tools are being used, the model wants its own thoughts back.
        if !self.sealed.is_empty() {
            message.insert("reasoning_details".into(), Value::Array(self.sealed));
        }
        if !self.thoughts.is_empty() {
            message.insert("reasoning_content".into(), json!(self.thoughts));
        }
        let calls = self.calls.into_iter().map(|call| {
            // Input that is not JSON would make some services refuse the whole history.
            let input = if call.is_whole() { call.input } else { "{}".to_owned() };
            let mut whole =
                json!({ "id": call.id, "type": "function", "function": { "name": call.name, "arguments": input } });
            for (name, value) in call.more {
                whole[name] = value;
            }
            whole
        });
        message.insert("tool_calls".into(), calls.collect());
        Some(Value::Object(message))
    }
}
