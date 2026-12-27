//! Who thinks: the user's Claude plan first, then whatever else they chose.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use glider_brain::Doors;
use glider_brain::mind::{Advice, Lane, Mind, NoMind, Now, Over, Tried};
use glider_core::{ChatError, Clock, Effort, Engine, Settings, Setup, Usage};
use glider_link::agents::{self, Window};
use glider_link::desk::Desk;
use glider_link::inside::Inside;
use glider_live::Link;
use glider_screens::window::Limit;

/// Commands after "/" that the thinking part understands.
pub fn commands() -> Vec<(String, String)> {
    [
        ("/goal", "Keep going until something is true"),
        ("/tasks", "What runs in the background"),
        ("/tried", "What failed before, and why it is not tried again"),
        ("/remember", "Keep something in mind"),
        ("/forget", "Remove something from memory"),
        ("/undo", "Take back the last change"),
    ]
    .map(|(a, b)| (a.into(), b.into()))
    .to_vec()
}

fn newest(s: &RwLock<Settings>) -> Settings {
    s.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// `inside` = Glider runs as an add-on of the Claude app, and that app thinks, whatever was chosen before.
pub fn open(settings: Arc<RwLock<Settings>>, desk: Desk, inside: Option<Inside>, link: Link, clock: Clock, free: Arc<std::sync::atomic::AtomicBool>) -> Doors {
    let mind = Arc::new(Chosen(settings.clone()));
    let chat = {
        let (settings, inside) = (settings.clone(), inside.clone());
        Arc::new(move |setup: Setup| {
            if let Some(app) = &inside {
                return Ok(app.chat(setup));
            }
            let s = newest(&settings);
            match &s.engine {
                Engine::ClaudeCode => agents::chat_in(setup, claude()),
                Engine::ClaudeApp => Ok(desk.chat(setup)),
                Engine::Codex | Engine::Agent(_) => Err(ChatError::Other("This one works as a whole agent and not as a plain model. Pick Claude in the settings.".into())),
                other => glider_models::open(setup, other, &s.services),
            }
        })
    };
    let asker = agents::through(Arc::new(link));
    let agent = Arc::new(move |s: &Settings| match &inside {
        Some(app) => Ok(app.agent(s.model.clone())),
        None => agents::open_with(s, asker.clone()).map(|o| o.agent),
    });
    let library = glider_models::FreePictures::new().ok().map(|p| Arc::new(p) as Arc<dyn glider_core::Library>);
    let imagine = {
        let (chat, model) = (chat.clone(), newest(&settings).model);
        Some(Arc::new(crate::imagine::Maker::new(chat, model)) as Arc<dyn glider_core::Imagine>)
    };
    Doors { chat, agent, mind, clock, library, imagine, free }
}

/// Where the user's Claude Code is. Only builds for testing can be sent to a pretend one.
fn claude() -> agents::Place {
    let program = if cfg!(debug_assertions) { std::env::var_os("GLIDER_PRETEND_CLAUDE").map(Into::into) } else { None };
    agents::Place { program, ..agents::Place::default() }
}

/// Always the models the user has chosen now, not the ones from when Glider was started.
struct Chosen(Arc<RwLock<Settings>>);

impl Mind for Chosen {
    fn advise(&self, now: &Now) -> Advice {
        lanes(&newest(&self.0)).advise(now)
    }
    fn dead_end(&self, _: &str, _: &str) -> Option<String> {
        None
    }
    fn tried(&self, _: &Tried) {}
    fn spent(&self, _: &Lane, _: &Usage) {}
    fn talked(&self, _: f32) {}
    fn over(&self, _: u64, _: Over) {}
}

fn lanes(s: &Settings) -> NoMind {
    let quick = Lane { model: s.model.clone(), effort: s.effort, fast: false };
    let strong = match s.adviser.is_empty() {
        true => Lane { effort: Effort::High, ..quick.clone() },
        false => Lane { model: s.adviser.clone(), effort: Effort::Medium, fast: false },
    };
    NoMind { quick, strong }
}

/// Shows how full the user's plan is. The numbers come along with the answers, so looking
/// at them is free.
pub async fn watch_plan(link: Link) {
    let mut last = agents::Plan::default();
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let now = agents::plan();
        if now != last {
            last = now;
            let limits = limits(&now);
            link.window(move |f| f.limits = limits);
        }
    }
}

fn limits(p: &agents::Plan) -> Vec<Limit> {
    let row = |name: &str, w: Option<Window>| w.map(|w| Limit { name: name.into(), used: w.used, note: format!("opens again in {}", until(w.resets)) });
    [row("5 hours", p.five_hours), row("This week", p.week)].into_iter().flatten().collect()
}

fn until(at: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let minutes = ((at - now).max(0) + 59) / 60;
    match minutes {
        0..60 => format!("{minutes} min"),
        60..2880 => format!("{} h", minutes / 60),
        _ => format!("{} days", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_chosen_later_counts_at_once() {
        let settings = Arc::new(RwLock::new(Settings::default()));
        let mind = Chosen(settings.clone());
        for model in ["claude-haiku-5-5", "claude-opus-5-6"] {
            settings.write().unwrap().model = model.into();
            assert_eq!(lanes(&newest(&mind.0)).quick.model, model);
        }
    }

    #[test]
    fn only_what_the_plan_reported_is_shown() {
        assert!(limits(&agents::Plan::default()).is_empty());
        let p = agents::Plan { week: Some(Window { used: 0.25, resets: 0 }), ..Default::default() };
        let l = limits(&p);
        assert_eq!((l.len(), l[0].name.as_str(), l[0].used), (1, "This week", 0.25));
    }
}
