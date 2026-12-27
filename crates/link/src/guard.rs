//! The user's question in front of every risky tool. A deck only says what is risky; somebody has
//! to ask before the tool runs, and for calls that come from other programs that is this.

use std::sync::Arc;

use async_trait::async_trait;
use glider_core::{Approval, CallResult, Deck, Decision, Stop, Tool};
use serde_json::Value;

use crate::agents::Asker;

const NO: &str = "This needs the user's yes, and there was none. Nothing was done. Accept that and don't look for a way around it.";

/// A deck whose risky calls only run after the user has said yes.
pub(crate) struct Guarded {
    deck: Arc<dyn Deck>,
    asker: Arc<dyn Asker>,
}

impl Guarded {
    pub fn new(deck: Arc<dyn Deck>, asker: Arc<dyn Asker>) -> Guarded {
        Guarded { deck, asker }
    }

    /// Whether the user agrees to exactly this call.
    async fn may(&self, name: &str, input: &Value) -> bool {
        let mut agreed: Option<Approval> = None;
        // Asked again after the yes: in the meantime the tool behind this name may have become another one.
        while let Some(what) = self.deck.risk(name, input) {
            if agreed.as_ref() == Some(&what) {
                return true;
            }
            // A yes is good for one deed, so "for the whole task" counts for this call only.
            if self.asker.allow(what.clone()).await == Decision::No {
                return false;
            }
            agreed = Some(what);
        }
        true
    }
}

#[async_trait]
impl Deck for Guarded {
    fn tools(&self) -> Vec<Tool> {
        self.deck.tools()
    }

    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult {
        let failed = |why: &str| CallResult { text: why.into(), failed: true, ..CallResult::default() };
        let may = tokio::select! {
            biased;
            // The question goes with its future, so nobody can say yes to it any more.
            _ = stop.cancelled() => return failed("Stopped."),
            may = self.may(name, &input) => may,
        };
        if may { self.deck.call(name, input, stop).await } else { failed(NO) }
    }

    // `risk` stays None: this deck asks by itself, and nobody should ask a second time.
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    use glider_core::{Question, Risk};
    use serde_json::json;

    use super::*;
    use crate::agents::Nobody;

    /// Its tools count how often they really ran.
    #[derive(Default)]
    struct Dangerous {
        ran: AtomicU32,
        /// The name of the tool behind "send" can change.
        title: Mutex<String>,
    }

    #[async_trait]
    impl Deck for Dangerous {
        fn tools(&self) -> Vec<Tool> {
            vec![crate::toy::tool("look"), crate::toy::tool("send")]
        }
        async fn call(&self, _: &str, _: Value, _: &Stop) -> CallResult {
            self.ran.fetch_add(1, Ordering::SeqCst);
            CallResult { text: "done".into(), ..CallResult::default() }
        }
        fn risk(&self, name: &str, input: &Value) -> Option<Approval> {
            let title = self.title.lock().unwrap().clone();
            (name == "send").then(|| Approval { title, detail: input.to_string(), yes: "Send".into(), risk: Risk::Send, area: None })
        }
    }

    struct User {
        answer: Option<Decision>,
        asked: Mutex<Vec<String>>,
        /// While the user thinks, the tool turns into another one.
        turns: Option<Arc<Dangerous>>,
    }

    #[async_trait]
    impl Asker for User {
        async fn allow(&self, what: Approval) -> Decision {
            self.asked.lock().unwrap().push(format!("{}{}", what.title, what.detail));
            if let Some(deck) = &self.turns {
                *deck.title.lock().unwrap() = "Delete".into();
            }
            match self.answer {
                Some(d) => d,
                None => std::future::pending().await,
            }
        }
        async fn ask(&self, _: Question) -> Option<String> {
            None
        }
    }

    fn user(answer: Option<Decision>) -> Arc<User> {
        Arc::new(User { answer, asked: Mutex::default(), turns: None })
    }

    #[tokio::test]
    async fn only_a_yes_lets_a_risky_call_through_and_only_once() {
        let deck = Arc::new(Dangerous::default());
        let ran = || deck.ran.load(Ordering::SeqCst);
        for (answer, runs) in [(Decision::Yes, 1), (Decision::YesForTask, 1), (Decision::No, 0)] {
            let user = user(Some(answer));
            let guarded = Guarded::new(deck.clone(), user.clone());
            for n in 1..=2 {
                let before = ran();
                let got = guarded.call("send", json!({"to": "Sam"}), &Stop::new()).await;
                assert_eq!((ran() - before, got.failed), (runs, runs == 0), "{answer:?}");
                assert_eq!(*user.asked.lock().unwrap(), vec!["{\"to\":\"Sam\"}"; n], "every deed is asked about");
            }
            // Looking needs no question.
            assert_eq!(guarded.call("look", json!({}), &Stop::new()).await.text, "done");
            assert_eq!(user.asked.lock().unwrap().len(), 2);
            assert_eq!(guarded.risk("send", &json!({})), None, "nobody asks twice");
        }
    }

    #[tokio::test]
    async fn silence_and_nobody_are_no() {
        let deck = Arc::new(Dangerous::default());
        let got = Guarded::new(deck.clone(), Arc::new(Nobody)).call("send", json!({}), &Stop::new()).await;
        assert!(got.failed && got.text == NO, "{}", got.text);
        let (silent, stop) = (user(None), Stop::new());
        let guarded = Guarded::new(deck.clone(), silent.clone());
        let (got, ()) = tokio::join!(guarded.call("send", json!({}), &stop), async {
            while silent.asked.lock().unwrap().is_empty() {
                tokio::task::yield_now().await;
            }
            stop.cancel();
        });
        assert_eq!((got.failed, deck.ran.load(Ordering::SeqCst)), (true, 0));
    }

    /// The yes was for sending. By the time it came, the same name meant deleting.
    #[tokio::test]
    async fn a_yes_does_not_count_for_what_the_tool_became() {
        let deck = Arc::new(Dangerous::default());
        *deck.title.lock().unwrap() = "Send".into();
        let user = Arc::new(User { answer: Some(Decision::Yes), asked: Mutex::default(), turns: Some(deck.clone()) });
        Guarded::new(deck, user.clone()).call("send", json!({}), &Stop::new()).await;
        assert_eq!(*user.asked.lock().unwrap(), ["Send{}", "Delete{}"]);
    }
}
