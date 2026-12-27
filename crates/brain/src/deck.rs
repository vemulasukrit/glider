//! Glider's own screen tools for other programs, such as Claude Code. They write the same lines
//! as Glider's own model, and the same rules hold: anything lasting is asked about on this PC.

use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use glider_core::{CallResult, Deck, Stop, Tool};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;

use crate::live::{Msg, Request};

/// Every request has its own number, whichever program it comes from. So a stop ends only its own.
static REQUESTS: AtomicU64 = AtomicU64::new(1);

pub struct ScreenDeck {
    queue: UnboundedSender<Msg>,
}

impl ScreenDeck {
    pub fn new(queue: UnboundedSender<Msg>) -> ScreenDeck {
        ScreenDeck { queue }
    }
}

const DO: &str = "Does things on the screen, one line each, in order, and answers with what happened and what changed. T is a number from the list (14), a name \
(\"Save\", button \"Save\") or @x,y in the last picture. Lines: press T [right|double] | press @x,y \"what is there\" | set T \"text\" | type \"text\" | key ctrl+s | choose T \"option\" | toggle T on | \
drag T T | scroll down 5 | open \"app, file or address\" | window \"name\" front | expect text \"Saved\" | until window \"name\" | find \"words\" | \
circle T \"label\" | say \"text\". Stops at the first line that fails. Glider asks the user itself before anything is sent, paid or deleted.";

#[async_trait]
impl Deck for ScreenDeck {
    fn tools(&self) -> Vec<Tool> {
        vec![
            Tool {
                name: "see".into(),
                about: "Lists the numbered controls of the front window; later calls only tell what changed. picture: true adds a picture, for things a list cannot show.".into(),
                schema: json!({"type": "object", "properties": {"picture": {"type": "boolean"}}}),
            },
            Tool {
                name: "do".into(),
                about: DO.into(),
                schema: json!({"type": "object", "properties": {"lines": {"type": "string"}, "picture": {"type": "boolean"}}, "required": ["lines"]}),
            },
        ]
    }

    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult {
        let failed = |text: &str| CallResult { text: text.into(), failed: true, ..CallResult::default() };
        let lines = input["lines"].as_str().unwrap_or_default().to_string();
        match name {
            "see" => {}
            "do" if lines.trim().is_empty() => return failed("Write lines, for example: {\"lines\":\"press 14\"}"),
            "do" => {}
            _ => return failed("There is no tool of this name."),
        }
        let (reply, answer) = oneshot::channel();
        let id = REQUESTS.fetch_add(1, Ordering::Relaxed);
        let request = Request { id, lines: if name == "do" { lines } else { String::new() }, picture: input["picture"] == true, reply };
        if self.queue.send(Msg::Outside(request)).is_err() {
            return failed("Glider is closing.");
        }
        tokio::select! {
            biased;
            () = stop.cancelled() => {
                let _ = self.queue.send(Msg::OutsideStop(id));
                failed("Stopped.")
            }
            answer = answer => answer.unwrap_or_else(|_| failed("Glider stopped in the middle. Look at the screen before trying again.")),
        }
    }
}
