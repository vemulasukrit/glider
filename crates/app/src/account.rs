//! Whose plan does the thinking. Glider never sees a password or a sign-in token: it asks the
//! user's own programs whether they are signed in, and lets them open their own sign-in page.

use std::path::PathBuf;
use std::time::Duration;

use glider_core::Engine;
use glider_link::agents::{Found, found};
use glider_screens::window::{Knob, Setting};
use serde_json::Value;
use tokio::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Claude,
    ChatGpt,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// The program is not on this PC.
    Missing,
    SignedOut,
    /// "Max", "Pro", or empty if the program does not say.
    In(String),
}

#[derive(Clone, Debug)]
pub struct Account {
    pub plan: Plan,
    pub program: Option<PathBuf>,
    pub state: State,
}

impl Plan {
    fn name(self) -> &'static str {
        match self {
            Plan::Claude => "Claude",
            Plan::ChatGpt => "ChatGPT",
        }
    }
    fn is(self, f: &Found) -> bool {
        matches!((self, &f.engine), (Plan::Claude, Engine::ClaudeCode) | (Plan::ChatGpt, Engine::Codex))
    }
    fn asks(self) -> &'static [&'static str] {
        match self {
            Plan::Claude => &["auth", "status"],
            Plan::ChatGpt => &["login", "status"],
        }
    }
    fn signs_in(self) -> &'static [&'static str] {
        match self {
            Plan::Claude => &["auth", "login"],
            Plan::ChatGpt => &["login"],
        }
    }
}

/// A program without a window of its own.
fn quiet(program: &PathBuf, words: &[&str]) -> Command {
    let mut c = Command::new(program);
    c.args(words).creation_flags(0x0800_0000).stdin(std::process::Stdio::null()).kill_on_drop(true);
    c
}

/// "max" from the program becomes "Max".
fn plan_name(v: &Value) -> String {
    let raw = ["subscriptionType", "plan", "planType"].iter().find_map(|k| v.get(k)?.as_str()).unwrap_or("");
    let mut c = raw.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn read(plan: Plan, ok: bool, text: &str) -> State {
    match plan {
        Plan::Claude => match serde_json::from_str::<Value>(text) {
            Ok(v) if v["loggedIn"] == true => State::In(plan_name(&v)),
            _ => State::SignedOut,
        },
        // It says "Logged in using ChatGPT", or ends with an error code.
        Plan::ChatGpt if ok && text.contains("ChatGPT") => State::In(String::new()),
        Plan::ChatGpt => State::SignedOut,
    }
}

/// Asks both programs. Free: neither talks to a model for this.
pub async fn look() -> Vec<Account> {
    let here = tokio::task::spawn_blocking(found).await.unwrap_or_default();
    let mut all = Vec::new();
    for plan in [Plan::Claude, Plan::ChatGpt] {
        let program = here.iter().find(|f| plan.is(f)).map(|f| f.program.clone());
        let state = match &program {
            None => State::Missing,
            Some(p) => match tokio::time::timeout(Duration::from_secs(20), quiet(p, plan.asks()).output()).await {
                Ok(Ok(o)) => read(plan, o.status.success(), &(String::from_utf8_lossy(&o.stdout) + String::from_utf8_lossy(&o.stderr))),
                _ => State::SignedOut,
            },
        };
        all.push(Account { plan, program, state });
    }
    all
}

/// Opens the program's own sign-in page in the browser and waits until the user is through.
pub async fn sign_in(a: &Account) -> Result<(), String> {
    let Some(p) = &a.program else {
        return Err(match a.plan {
            Plan::Claude => "Claude Code is not on this PC yet. Get it from claude.com/claude-code, then sign in here".into(),
            Plan::ChatGpt => "Codex is not on this PC yet. Get it from OpenAI, then sign in here".into(),
        });
    };
    let done = tokio::time::timeout(Duration::from_secs(600), quiet(p, a.plan.signs_in()).status()).await;
    match done {
        Ok(Ok(s)) if s.success() => Ok(()),
        _ => Err(format!("{} sign-in was not finished", a.plan.name())),
    }
}

/// Rows for the settings page, in the order of `all`.
pub fn rows(all: &[Account]) -> Vec<Setting> {
    all.iter()
        .map(|a| Setting {
            section: "Models".into(),
            group: "Your plans".into(),
            name: a.plan.name().into(),
            note: match (&a.state, a.plan) {
                (State::Missing, Plan::Claude) => "Needs Claude Code on this PC".into(),
                (State::Missing, Plan::ChatGpt) => "Needs Codex on this PC. Not required".into(),
                (State::SignedOut, _) => "Opens its own page in your browser. Glider never sees your password".into(),
                (State::In(_), Plan::Claude) => "Does the thinking".into(),
                (State::In(_), Plan::ChatGpt) => "Second choice for thinking".into(),
            },
            knob: Knob::Account(match &a.state {
                State::In(p) if p.is_empty() => Some("Signed in".into()),
                State::In(p) => Some(p.clone()),
                _ => None,
            }),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_programs_say_is_understood() {
        assert_eq!(read(Plan::Claude, true, r#"{"loggedIn": false, "authMethod": "none"}"#), State::SignedOut);
        assert_eq!(read(Plan::Claude, true, r#"{"loggedIn": true, "subscriptionType": "max"}"#), State::In("Max".into()));
        assert_eq!(read(Plan::Claude, true, r#"{"loggedIn": true}"#), State::In(String::new()));
        assert_eq!(read(Plan::Claude, false, "something new"), State::SignedOut);
        assert_eq!(read(Plan::ChatGpt, true, "Logged in using ChatGPT"), State::In(String::new()));
        assert_eq!(read(Plan::ChatGpt, false, "Not logged in"), State::SignedOut);
    }

    #[test]
    fn a_missing_program_says_what_to_do() {
        let all = [Account { plan: Plan::Claude, program: None, state: State::Missing }];
        assert_eq!(rows(&all)[0].knob, Knob::Account(None));
        assert!(rows(&all)[0].note.contains("Claude Code"));
    }
}
