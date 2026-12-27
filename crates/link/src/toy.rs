//! A pretend deck for the tests of this crate, and a fair way to measure time in them.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use glider_core::{Approval, CallResult, Deck, Risk, Stop, Tool};
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::pictures::samples;

#[derive(Default)]
pub struct Toy {
    pub extra: Mutex<Vec<Tool>>,
    pub started: AtomicU32,
    pub stopped: AtomicU32,
}

/// The quickest of a few tries; each says how long it took. Other programs can make a
/// single try slow at any time. A mistake of ours makes all of them slow.
pub async fn quickest(mut once: impl AsyncFnMut() -> Duration) -> Duration {
    let mut best = Duration::MAX;
    for _ in 0..5 {
        best = best.min(once().await);
    }
    best
}

pub fn tool(name: &str) -> Tool {
    let schema = json!({"type":"object","properties":{"text":{"type":"string"}}});
    Tool { name: name.into(), about: format!("The toy called {name}."), schema }
}

/// Counts a tool that ended because it was told to, or because nobody waited for it.
struct Leaving<'a>(&'a AtomicU32);
impl Drop for Leaving<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl Deck for Toy {
    fn tools(&self) -> Vec<Tool> {
        let mut all: Vec<Tool> = ["read_screen", "echo", "wait_for_ever", "stubborn", "picture", "boom", "nothing", "refuse"].map(tool).into();
        all.extend(self.extra.lock().unwrap().clone());
        all
    }

    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult {
        self.started.fetch_add(1, Ordering::SeqCst);
        let text = |t: &str| CallResult { text: t.into(), ..CallResult::default() };
        match name {
            "echo" => {
                // Later numbers come back first, to see that answers are not mixed up.
                sleep(Duration::from_millis(input["delay"].as_u64().unwrap_or(0))).await;
                text(input["text"].as_str().unwrap_or_default())
            }
            "wait_for_ever" => {
                let _leaving = Leaving(&self.stopped);
                stop.cancelled().await;
                CallResult { failed: true, ..text("stopped by request") }
            }
            // Does not listen to `stop`, as no tool should.
            "stubborn" => {
                let _leaving = Leaving(&self.stopped);
                sleep(Duration::from_secs(60)).await;
                text("too late")
            }
            "picture" => {
                let bytes = input["bytes"].as_u64().unwrap_or(1000) as usize;
                CallResult { picture: Some(samples::png(1176, 784, bytes)), ..text("a picture") }
            }
            "boom" => panic!("a bug in a tool"),
            "nothing" => CallResult::default(),
            _ => CallResult { failed: true, ..text("The button is gone.") },
        }
    }

    fn risk(&self, name: &str, _: &Value) -> Option<Approval> {
        (name == "risky").then(|| Approval { title: "Send it?".into(), detail: String::new(), yes: "Send".into(), risk: Risk::Send, area: None })
    }
}
