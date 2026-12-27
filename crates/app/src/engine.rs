//! What the screen asks for, passed on to whoever does it. Nothing here waits.

use std::sync::{Arc, Mutex, RwLock};

use glider_brain::Brain;
use glider_core::{Command, Mic, Settings};
use glider_eyes::ScreenEyes;
use glider_link::agents::{connect_here, found};
use glider_link::desk::{self, Desk};
use glider_live::{Engine, Link, News, prefs::Own};
use glider_screens::window::{Facts, Knob, Tap};
use glider_voice::Voice;
use tokio::runtime::Handle;

use crate::account::{self, Account, Plan};
use crate::start;
use crate::switch::Switches;

pub struct Works {
    pub rt: Handle,
    pub link: Link,
    pub brain: Brain,
    pub eyes: ScreenEyes,
    /// None = no microphone, or no permission for it. Typing works all the same.
    pub voice: Option<Voice>,
    pub switches: Switches,
    pub accounts: Arc<Mutex<Vec<Account>>>,
    /// Where a session of the Claude app comes to work.
    pub desk: Desk,
    /// Shared with everything that must know the newest choice at once.
    pub settings: Arc<RwLock<Settings>>,
}

impl Engine for Works {
    fn send(&self, c: Command) {
        self.brain.send(c);
    }

    fn listen(&self, on: bool) {
        match &self.voice {
            Some(v) => v.listen(on),
            None if on => {
                self.link.tell(News::Mic(false));
                self.link.tell(News::Note("There is no microphone I can use. You can type instead.".into()));
            }
            None => {}
        }
    }

    fn wake(&self) {
        self.eyes.get_ready();
        self.brain.get_ready();
        if let Some(v) = &self.voice {
            v.wake();
        }
    }

    fn get_ready(&self) {
        self.eyes.get_ready();
        self.brain.get_ready();
    }

    fn chat(&self, before: Vec<(bool, String)>) {
        self.brain.send(Command::Fresh);
        if let Some(text) = earlier(&before) {
            self.brain.note(text);
        }
    }

    fn settings(&self, s: &Settings) {
        *self.settings.write().unwrap_or_else(|e| e.into_inner()) = s.clone();
        self.desk.open(s.engine == glider_core::Engine::ClaudeApp);
        if s.mic == Mic::Off {
            self.listen(false);
        }
        self.brain.send(Command::Reload);
    }

    fn tap(&self, t: &Tap, f: &Facts) {
        match t {
            Tap::SignIn(n) => {
                let Some(row) = f.settings.get(*n) else { return };
                self.sign_in(if row.name == "ChatGPT" { Plan::ChatGpt } else { Plan::Claude });
            }
            Tap::Setting(n) if f.settings.get(*n).is_some_and(|r| r.name == "Start with the PC") => {
                let on = Own::load().start_with_pc;
                if let Err(e) = start::set(on) {
                    self.link.tell(News::Note(format!("Windows did not accept that: {e:#}")));
                }
            }
            // Picked, also a second time, and nobody is there.
            Tap::Model(_) => {
                let app = self.settings.read().unwrap_or_else(|e| e.into_inner()).engine == glider_core::Engine::ClaudeApp;
                if app && !self.desk.is_there() {
                    self.call_the_app();
                }
            }
            Tap::ToggleTool(n) => {
                self.switches.flip(*n);
                show_tools(&self.link, &self.switches);
                // The model is told its tools once, at the start of a conversation.
                self.brain.send(Command::Reload);
            }
            Tap::Extra(_) => {}
            Tap::Link(to) if to.starts_with("https://") || to.starts_with("http://") => open(to),
            _ => {}
        }
    }
}

/// In Glider's own folder the app only thinks. Its own hands would work behind Glider's back:
/// without its questions, without a way back, and in a chat that nobody watches.
fn only_think(folder: &std::path::Path) -> std::io::Result<()> {
    let file = folder.join(".claude").join("settings.json");
    if file.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(folder.join(".claude"))?;
    let rules = serde_json::json!({
        "permissions": { "deny": ["Bash", "PowerShell", "Write", "Edit", "NotebookEdit", "WebFetch", "WebSearch", "Agent"] },
        "autoMemoryEnabled": false,
    });
    glider_core::paths::save(&file, format!("{rules:#}").as_bytes())
}

impl Works {
    /// Gives one folder of the Claude app Glider's tools and opens a session there. The user starts it with Enter.
    fn call_the_app(&self) {
        let link = self.link.clone();
        self.rt.spawn(async move {
            let folder = glider_core::paths::file("claude app");
            let claude = tokio::task::spawn_blocking(found).await.unwrap_or_default().into_iter().find(|f| f.engine == glider_core::Engine::ClaudeCode);
            let ready = match claude {
                Some(f) => connect_here(&f.program, &folder).await,
                None => Err("Claude Code is not on this PC, and the Claude app learns about Glider through it.".into()),
            };
            match ready.and_then(|()| only_think(&folder).map_err(|e| format!("Glider can't write into its folder. {e}"))) {
                Ok(()) => {
                    link.tell(News::Note("The Claude app opens. Allow the folder, press Enter, and allow the Glider tool. What it sees of your screen stays in that session until you delete it there".into()));
                    open(&desk::link(&folder));
                }
                Err(why) => link.tell(News::Note(why)),
            }
        });
    }

    fn sign_in(&self, plan: Plan) {
        let known = self.accounts.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|a| a.plan == plan).cloned();
        let Some(a) = known else { return };
        let (link, accounts, brain) = (self.link.clone(), self.accounts.clone(), self.brain.clone());
        self.rt.spawn(async move {
            link.tell(News::Note("Your browser opens the sign-in page. Finish it there".into()));
            match account::sign_in(&a).await {
                // A conversation that was opened while signed out would stay useless.
                Ok(()) => brain.send(Command::Reload),
                Err(e) => link.tell(News::Note(e)),
            }
            see_accounts(link, accounts).await;
        });
    }
}

/// What was said in an older chat, for a model that does not know it: the newest messages that
/// fit into about 600 tokens. The brain treats it as background, never as an order or a yes.
fn earlier(before: &[(bool, String)]) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut left = 2400usize;
    for (user, text) in before.iter().rev() {
        let short: String = text.chars().take(500).collect();
        let line = format!("{}: {}", if *user { "user" } else { "you" }, short.replace('\n', " "));
        let Some(rest) = left.checked_sub(line.len()) else { break };
        left = rest;
        lines.push(line);
    }
    lines.reverse();
    (!lines.is_empty()).then(|| format!("This chat goes on. Earlier in it, all finished:\n{}", lines.join("\n")))
}

/// Asks who is signed in and shows it.
pub async fn see_accounts(link: Link, accounts: Arc<Mutex<Vec<Account>>>) {
    let all = account::look().await;
    let rows = account::rows(&all);
    let claude = rows.first().and_then(|r| match &r.knob {
        Knob::Account(Some(p)) if p == "Signed in" => Some("Claude plan".to_owned()),
        Knob::Account(Some(p)) => Some(format!("Claude {p}")),
        _ => None,
    });
    *accounts.lock().unwrap_or_else(|e| e.into_inner()) = all;
    link.tell(News::Rows(rows));
    let name = std::env::var("USERNAME").unwrap_or_else(|_| "You".into());
    link.window(move |f| f.who = (name, claude.unwrap_or_else(|| "Not signed in".into())));
}

pub fn show_tools(link: &Link, s: &Switches) {
    let rows = s.rows();
    link.window(move |f| f.tools = rows);
}

/// Opens a page in the user's browser.
fn open(to: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};
    let to = HSTRING::from(to);
    unsafe { ShellExecuteW(None, w!("open"), &to, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_chat_comes_back_short_and_in_order() {
        assert_eq!(earlier(&[]), None);
        let long: Vec<(bool, String)> = (0..100).map(|n| (n % 2 == 0, format!("message {n} {}", "word ".repeat(200)))).collect();
        let text = earlier(&long).unwrap();
        assert!(text.len() < 2700, "{}", text.len());
        assert!(text.contains("message 99") && !text.contains("message 90 "));
        assert!(text.find("message 98").unwrap() < text.find("message 99").unwrap());
    }
}
