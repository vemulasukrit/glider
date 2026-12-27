//! Puts an answer together from the events OpenAI sends.

use glider_core::{Call, End, Setup, Usage};
use serde_json::Value;

use super::screen;
use crate::calls::{COMPUTER, own_tool_from_text};
use crate::inbox::Waiting;
use crate::listener::Listener;
use crate::meter::Meter;
use crate::trouble::{Complaint, Trouble};
use crate::view::View;

/// Dollars for one web search.
const SEARCH: f64 = 0.01;

#[derive(Debug, Default)]
pub struct Answer {
    pub id: String,
    /// Everything the model produced, thoughts included, exactly as it came.
    pub items: Vec<Value>,
    pub waiting: Vec<Waiting>,
    pub view: View,
    pub end: End,
    /// OpenAI threw the answer away for safety reasons.
    pub blocked: bool,
    /// It stopped early, so OpenAI does not remember it as something to go on from.
    pub cut_off: bool,
    /// Missing if OpenAI did not say. The cost holds only the fees for web searches yet.
    pub used: Option<Usage>,
}

impl Answer {
    pub fn new(view: View) -> Answer {
        Answer { view, ..Answer::default() }
    }

    /// Takes the next event. True if it was the last one.
    pub fn take(
        &mut self,
        event: &Value,
        setup: &Setup,
        listener: &mut Listener<'_>,
        meter: &mut Meter,
    ) -> Result<bool, Trouble> {
        let delta = event["delta"].as_str().unwrap_or_default();
        match event["type"].as_str().unwrap_or_default() {
            "response.output_item.added" => announce(&event["item"], listener),
            "response.output_text.delta" => {
                meter.wrote(delta.len());
                listener.text(delta);
            }
            "response.refusal.delta" => {
                self.end = End::Refused;
                listener.text(delta);
            }
            "response.function_call_arguments.delta" => meter.wrote(delta.len()),
            "response.reasoning_summary_text.delta" => listener.thinking(delta),
            "response.reasoning_summary_text.done" => listener.finish_note(),
            "response.output_item.done" => self.keep(&event["item"], setup, listener),
            "response.completed" | "response.done" | "response.incomplete" => {
                self.finish(&event["response"]);
                return Ok(true);
            }
            "response.failed" => return Err(Complaint::from_json(&event["response"]).sort("OpenAI")),
            "error" => return Err(Complaint::from_json(event).sort("OpenAI")),
            _ => {}
        }
        Ok(false)
    }

    /// An item is complete. Calls are passed on at once.
    fn keep(&mut self, item: &Value, setup: &Setup, listener: &mut Listener<'_>) {
        self.items.push(item.clone());
        let id = || item["call_id"].as_str().unwrap_or_default().to_owned();
        let (call, built_in) = match item["type"].as_str().unwrap_or_default() {
            "computer_call" => (Call { id: id(), what: screen::read(item, &mut self.view) }, true),
            "function_call" => {
                let text = |name: &str| item[name].as_str().unwrap_or_default();
                let what = own_tool_from_text(setup, text("name"), text("arguments"), &mut self.view);
                (Call { id: id(), what }, false)
            }
            _ => return,
        };
        if item["status"] == "incomplete" {
            return;
        }
        self.waiting.push(Waiting::new(&call, built_in));
        listener.call(call);
    }

    fn finish(&mut self, response: &Value) {
        self.id = response["id"].as_str().unwrap_or_default().to_owned();
        let used = &response["usage"];
        self.used = used.is_object().then(|| {
            let searches =
                self.items.iter().filter(|i| i["type"] == "web_search_call" && i["action"]["type"] == "search");
            Usage { cost: searches.count() as f64 * SEARCH, ..tokens(used) }
        });
        let reason = response["incomplete_details"]["reason"].as_str().unwrap_or_default();
        self.cut_off = response["status"] == "incomplete";
        self.blocked = reason == "content_filter";
        self.end = match self.end {
            _ if self.blocked => End::Refused,
            _ if self.cut_off => End::TooLong,
            End::Refused => End::Refused,
            _ if !self.waiting.is_empty() => End::Calls,
            _ => End::Finished,
        };
        if self.cut_off {
            // Only whole items may be sent back, and a thought only together with what it
            // led to.
            self.items.retain(|i| i["status"] != "incomplete");
            while self.items.last().is_some_and(|i| i["type"] == "reasoning") {
                self.items.pop();
            }
        }
    }
}

fn announce(item: &Value, listener: &mut Listener<'_>) {
    listener.paragraph();
    match item["type"].as_str().unwrap_or_default() {
        "computer_call" => listener.call_started(COMPUTER),
        "function_call" => listener.call_started(item["name"].as_str().unwrap_or_default()),
        "web_search_call" => listener.call_started("web_search"),
        _ => {}
    }
}

fn tokens(used: &Value) -> Usage {
    let count = |path: &str| used.pointer(path).and_then(Value::as_u64).unwrap_or_default();
    let cache_read = count("/input_tokens_details/cached_tokens");
    let cache_write = count("/input_tokens_details/cache_write_tokens");
    Usage {
        input: count("/input_tokens").saturating_sub(cache_read + cache_write),
        cache_read,
        cache_write,
        output: count("/output_tokens"),
        cost: 0.0,
    }
}
