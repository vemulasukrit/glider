//! What an agent wants to know from the user, and who asks them.

use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;
use glider_core::{Approval, Decision, Face, Question, Risk};
use serde_json::Value;
use tokio::sync::Mutex;

use super::speech::text;
use crate::wording::{both_ends, cut, plain};

/// Whoever can put a question to the user. In the app that is its [`Face`], see [`through`].
///
/// If the program takes a question back, or the user stops the request, the future
/// is dropped. The question should then disappear from the screen.
#[async_trait]
pub trait Asker: Send + Sync {
    /// May the agent do this? No answer in time means no.
    async fn allow(&self, what: Approval) -> Decision;
    /// What the user picked or typed. None if they closed the question.
    async fn ask(&self, question: Question) -> Option<String>;
}

/// Lets an agent's questions appear the way Glider's own do.
pub fn through(face: Arc<dyn Face>) -> Arc<dyn Asker> {
    Arc::new(ThroughFace(face))
}

struct ThroughFace(Arc<dyn Face>);

#[async_trait]
impl Asker for ThroughFace {
    async fn allow(&self, what: Approval) -> Decision {
        self.0.approve(what).await
    }
    async fn ask(&self, question: Question) -> Option<String> {
        self.0.ask(question).await
    }
}

/// For when nobody can be asked. Silence never means yes.
pub struct Nobody;

#[async_trait]
impl Asker for Nobody {
    async fn allow(&self, _: Approval) -> Decision {
        Decision::No
    }
    async fn ask(&self, _: Question) -> Option<String> {
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Allow {
        what: Approval,
        /// What counts as "this kind of thing" if the user does not want to be asked
        /// about it again.
        kind: String,
    },
    Ask(Vec<Question>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Yes,
    /// Also when the question was closed without an answer.
    No,
    /// One answer for each question.
    Said(Vec<String>),
}

/// Puts the questions of one request to the user, one at a time.
pub struct Counter {
    asker: Arc<dyn Asker>,
    /// What the user has agreed to for the rest of this request. Whoever holds the
    /// lock may ask; the others wait in line.
    agreed: Mutex<HashSet<String>>,
}

impl Counter {
    pub fn new(asker: Arc<dyn Asker>) -> Counter {
        Counter { asker, agreed: Mutex::default() }
    }

    pub async fn put(&self, wish: Wish) -> Reply {
        let mut agreed = self.agreed.lock().await;
        match wish {
            Wish::Allow { what, kind } if can_stand(what.risk, &kind) && agreed.contains(&kind) => Reply::Yes,
            Wish::Allow { what, kind } => {
                let risk = what.risk;
                match self.asker.allow(what).await {
                    Decision::Yes => Reply::Yes,
                    Decision::YesForTask => {
                        if can_stand(risk, &kind) {
                            agreed.insert(kind);
                        }
                        Reply::Yes
                    }
                    Decision::No => Reply::No,
                }
            }
            Wish::Ask(questions) => {
                let mut said = Vec::new();
                for question in questions {
                    match self.asker.ask(question).await {
                        Some(answer) => said.push(answer),
                        None => return Reply::No,
                    }
                }
                Reply::Said(said)
            }
        }
    }
}

/// The usual question about something an agent wants to do.
pub fn allow(title: String, detail: &str, yes: &str, risk: Risk, kind: String) -> Wish {
    let what = Approval { title, detail: both_ends(&plain(detail), 700), yes: yes.into(), risk, area: None };
    Wish::Allow { what, kind }
}

/// The question about a command line.
pub fn command(agent: &str, line: &str, why: Option<&str>) -> Wish {
    let detail = match why.map(str::trim).filter(|w| !w.is_empty()) {
        Some(why) => format!("{line}\n\n{why}"),
        None => line.to_string(),
    };
    allow(format!("Let {agent} run this command?"), &detail, "Run", Risk::Command, kind_of_command(line))
}

/// A question with choices, the way both Claude Code and Codex write it.
pub fn question(q: &Value) -> Question {
    let choices = q["options"].as_array().into_iter().flatten().map(|o| plain(text(o, "label"))).collect();
    let several = if q["multiSelect"] == true { "\n(You can name more than one.)" } else { "" };
    Question { text: format!("{}{several}", cut(&plain(text(q, "question")), 600)), choices }
}

/// Whether "yes, for the whole task" may stand for more than the one thing it was said to.
/// Whatever others get to see, whatever cannot be taken back and tools nobody here knows
/// need a yes each time, whoever asks.
fn can_stand(risk: Risk, kind: &str) -> bool {
    matches!(risk, Risk::Command | Risk::Install) && ["change files", "read ", "open ", "run "].iter().any(|k| kind.starts_with(k))
}

/// What one yes for the whole task covers: "cargo test -p a" and "cargo test -p b" are the
/// same kind of thing. Empty when a command needs a yes of its own each time, which is
/// everything but the work that is done again and again and that stays on this PC.
fn kind_of_command(line: &str) -> String {
    const AGAIN_AND_AGAIN: [(&str, &[&str]); 11] = [
        ("cargo", &["build", "check", "clippy", "doc", "fmt", "test"]),
        ("git", &["add", "blame", "commit", "diff", "log", "show", "status"]),
        ("npm", &["run", "test"]),
        ("pnpm", &["run", "test"]),
        ("yarn", &["run", "test"]),
        ("bun", &["run", "test"]),
        ("go", &["build", "test", "vet"]),
        ("dotnet", &["build", "test"]),
        ("mvn", &["compile", "test"]),
        ("gradle", &["build", "test"]),
        ("make", &["check", "test"]),
    ];
    if line.contains(['&', '|', ';', '<', '>', '`', '$', '%', '^', '(', '\n', '\r']) {
        return String::new();
    }
    let mut words = line.split_whitespace();
    let program = words.next().unwrap_or_default().to_ascii_lowercase();
    let program = program.trim_end_matches(".exe").trim_end_matches(".cmd");
    let second = words.next().unwrap_or_default();
    if !AGAIN_AND_AGAIN.iter().any(|(p, what)| *p == program && what.contains(&second)) {
        return String::new();
    }
    // "npm run build" says nothing about "npm run deploy".
    let script = if second == "run" { words.next().unwrap_or_default() } else { "" };
    format!("run {program} {second} {script}").trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as StdMutex;

    use super::*;

    /// Gives the answers it was made with, and remembers what it was asked.
    struct Script {
        decisions: StdMutex<Vec<Decision>>,
        asked: StdMutex<Vec<String>>,
    }

    #[async_trait]
    impl Asker for Script {
        async fn allow(&self, what: Approval) -> Decision {
            self.asked.lock().unwrap().push(what.detail);
            self.decisions.lock().unwrap().pop().unwrap_or(Decision::No)
        }
        async fn ask(&self, q: Question) -> Option<String> {
            q.choices.first().cloned()
        }
    }

    #[tokio::test]
    async fn yes_for_the_task_covers_the_same_kind_only() {
        let script = Arc::new(Script { decisions: vec![Decision::YesForTask].into(), asked: StdMutex::default() });
        let counter = Counter::new(script.clone());
        assert_eq!(counter.put(command("Codex", "cargo test -p a", Some(" Needed. "))).await, Reply::Yes);
        assert_eq!(counter.put(command("Codex", "cargo test -p b", None)).await, Reply::Yes);
        assert_eq!(*script.asked.lock().unwrap(), ["cargo test -p a\n\nNeeded."]);
        assert_eq!(counter.put(command("Codex", "cargo publish", None)).await, Reply::No);
        // A new request starts from zero.
        assert_eq!(Counter::new(script).put(command("Codex", "cargo test", None)).await, Reply::No);
    }

    #[tokio::test]
    async fn what_others_see_or_cannot_be_taken_back_needs_a_yes_each_time() {
        let of = |risk, kind: &str| allow("?".into(), "x", "Allow", risk, kind.into());
        let wishes: [&dyn Fn() -> Wish; 9] = [
            &|| command("Codex", "git push origin main", None),
            &|| command("Codex", "git reset --hard", None),
            &|| command("Codex", "npm publish", None),
            &|| command("Codex", "rm build", None),
            &|| of(Risk::Command, "use mail send"),
            &|| of(Risk::Security, "permissions {}"),
            &|| of(Risk::Delete, "change files"),
            &|| of(Risk::Send, "open example.com"),
            &|| of(Risk::Pay, "open example.com"),
        ];
        for wish in wishes {
            let script = Arc::new(Script { decisions: vec![Decision::YesForTask].into(), asked: StdMutex::default() });
            let counter = Counter::new(script.clone());
            assert_eq!(counter.put(wish()).await, Reply::Yes);
            assert_eq!(counter.put(wish()).await, Reply::No, "{:?}", script.asked.lock().unwrap());
        }
    }

    #[test]
    fn only_work_that_is_done_again_and_again_has_a_kind() {
        assert_eq!(kind_of_command("npm run build"), "run npm run build");
        assert_eq!(kind_of_command("npm run deploy"), "run npm run deploy");
        assert_eq!(kind_of_command("Cargo.exe test --all"), "run cargo test");
        for alone in ["rm build", "cargo test && rm x", "npm run $(x)", "git push", "git push --force", "git clean", "cargo run", "npm install x", "type a > b", "python make.py", "dir", ""] {
            assert_eq!(kind_of_command(alone), "", "{alone}");
        }
    }

    #[tokio::test]
    async fn questions_come_one_by_one_and_closing_one_ends_them() {
        let counter = Counter::new(Arc::new(Script { decisions: StdMutex::default(), asked: StdMutex::default() }));
        let q = |choices: &[&str]| Question { text: "?".into(), choices: choices.iter().map(|c| c.to_string()).collect() };
        assert_eq!(counter.put(Wish::Ask(vec![q(&["a", "b"]), q(&["c"])])).await, Reply::Said(vec!["a".into(), "c".into()]));
        assert_eq!(counter.put(Wish::Ask(vec![q(&["a"]), q(&[])])).await, Reply::No);
        assert_eq!(Counter::new(Arc::new(Nobody)).put(command("x", "dir", None)).await, Reply::No);
    }
}
