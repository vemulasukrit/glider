//! Everything the user can choose, as rows for the settings page. A row is here only when
//! the choice really does something.

use glider_core::{Engine, Mic, Pace, Risk, Settings, paths};
use glider_screens::window::{Knob, Setting};
use serde::{Deserialize, Serialize};

/// Choices about the look, which no other part of Glider needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub less_motion: bool,
    /// 0 small, 1 normal, 2 large.
    pub text: usize,
    pub start_with_pc: bool,
    pub side_closed: bool,
    /// Where the Code tab works.
    pub folder: String,
    /// Last place of the main window: x, y, w, h in desktop pixels.
    pub window: Option<[i32; 4]>,
    /// The petals stay at the top of the screen instead of going to the work.
    pub at_top: bool,
}

impl Default for Own {
    fn default() -> Own {
        Own { less_motion: false, text: 1, start_with_pc: false, side_closed: false, folder: String::new(), window: None, at_top: false }
    }
}

impl Own {
    pub fn load() -> Own {
        std::fs::read(paths::file("look.json")).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        if let Ok(t) = serde_json::to_vec_pretty(self) {
            let _ = paths::save(&paths::file("look.json"), &t);
        }
    }
    /// How much larger or smaller everything in the window is.
    pub fn zoom(&self) -> f32 {
        [0.92, 1.0, 1.12][self.text.min(2)]
    }
}

pub struct Prefs {
    pub all: Settings,
    pub own: Own,
}

/// What a press on a row asks the app to do besides saving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Nothing,
    /// The thinking side must read the settings again.
    Tell,
    Recorded,
    StartWithPc,
}

struct Row {
    section: &'static str,
    group: &'static str,
    name: &'static str,
    note: &'static str,
    knob: fn(&Prefs) -> Knob,
    set: fn(&mut Prefs, usize) -> Then,
}

fn pick(names: &[&str], now: usize) -> Knob {
    Knob::Choice(names.iter().map(|n| (*n).to_owned()).collect(), now)
}

const ROWS: &[Row] = &[
    Row { section: "General", group: "Window", name: "Start with the PC", note: "", knob: |p| Knob::Switch(p.own.start_with_pc), set: |p, _| { p.own.start_with_pc ^= true; Then::StartWithPc } },
    Row { section: "General", group: "Window", name: "Less motion", note: "Things appear instead of sliding", knob: |p| Knob::Switch(p.own.less_motion), set: |p, _| { p.own.less_motion ^= true; Then::Nothing } },
    Row { section: "General", group: "Window", name: "Text size", note: "", knob: |p| pick(&["Small", "Normal", "Large"], p.own.text), set: |p, n| { p.own.text = n; Then::Nothing } },
    Row { section: "General", group: "Keys", name: "Call Glider", note: "The first one no other program uses", knob: |p| Knob::Keys(p.all.shortcuts.first().cloned().unwrap_or_default()), set: |_, _| Then::Nothing },
    Row { section: "Voice", group: "", name: "Listen", note: "", knob: |p| pick(&["Always", "On shortcut", "Never"], match p.all.mic { Mic::Open => 0, Mic::Hold => 1, Mic::Off => 2 }), set: |p, n| { p.all.mic = [Mic::Open, Mic::Hold, Mic::Off][n.min(2)]; Then::Tell } },
    Row { section: "Screen", group: "", name: "Where Glider sits", note: "", knob: |p| pick(&["Follows the work", "Always at the top"], p.own.at_top as usize), set: |p, n| { p.own.at_top = n == 1; Then::Nothing } },
    Row { section: "Screen", group: "", name: "Show Glider in recordings", note: "Off: screenshots and screen shares never see it", knob: |p| Knob::Switch(p.all.in_recordings), set: |p, _| { p.all.in_recordings ^= true; Then::Recorded } },
    Row { section: "Screen", group: "", name: "Its own pointer", note: "Has no effect on what it costs", knob: |p| pick(&["Calm", "Balanced", "Fast"], match p.all.pace { Pace::Calm => 0, Pace::Balanced => 1, Pace::Fast => 2 }), set: |p, n| { p.all.pace = [Pace::Calm, Pace::Balanced, Pace::Fast][n.min(2)]; Then::Tell } },
    Row { section: "Screen", group: "", name: "Programs it never looks at", note: "Add names in settings.json", knob: |p| Knob::Fact(p.all.hidden_apps.join(", ")), set: |_, _| Then::Nothing },
    Row { section: "Models", group: "", name: "Model", note: "", knob: |p| Knob::Fact(MODELS[model(&p.all)].name.to_owned()), set: |_, _| Then::Nothing },
    Row { section: "Memory", group: "", name: "Remember things about me", note: "Only what you tell it to", knob: |p| Knob::Switch(p.all.memory), set: |p, _| { p.all.memory ^= true; Then::Tell } },
    Row { section: "Memory", group: "", name: "Learn recipes", note: "Repeats known work without a model, so it is quicker and free", knob: |p| Knob::Switch(p.all.recipes), set: |p, _| { p.all.recipes ^= true; Then::Tell } },
    Row { section: "Usage", group: "", name: "Stop for the day at", note: "Only counts when a paid key is used, not a plan", knob: |p| pick(&["Never", "$1", "$5"], if p.all.day_cap <= 0.0 { 0 } else if p.all.day_cap <= 1.0 { 1 } else { 2 }), set: |p, n| { p.all.day_cap = [0.0, 1.0, 5.0][n.min(2)]; Then::Tell } },
];

pub struct Model {
    pub name: &'static str,
    pub note: &'static str,
    pub engine: Engine,
    pub id: &'static str,
    /// Asked once when it is stuck.
    pub adviser: &'static str,
}

/// Which plan does the work is the user's choice. Which model of it, and how hard it thinks, is ours: the quick
/// one does what is easy, and the strong one is only asked where the quick one would fail. That is what keeps
/// Glider cheap.
pub const MODELS: &[Model] = &[
    Model { name: "Claude", note: "Your Claude plan. Glider picks the right model for each step", engine: Engine::ClaudeCode, id: "claude-sonnet-5-6", adviser: "claude-opus-5-6" },
    Model { name: "ChatGPT", note: "Your ChatGPT plan. Glider picks the right model for each step", engine: Engine::Codex, id: "gpt-6-luna", adviser: "gpt-6.1-terra" },
    Model { name: "Claude app", note: "Through one open session in the Claude app", engine: Engine::ClaudeApp, id: "", adviser: "" },
];

pub const MODES: &[(&str, &str)] = &[
    ("Auto", "What you say is the go-ahead. It asks aloud before anything you did not ask for"),
    ("Everything", "Never asks, except about money. Only for a PC you can lose"),
];

fn model(s: &Settings) -> usize {
    let fits = |m: &&Model| m.engine == s.engine && m.id == s.model && m.adviser.is_empty() == s.adviser.is_empty();
    MODELS.iter().find(fits).and_then(|m| MODELS.iter().position(|o| std::ptr::eq(o, m))).unwrap_or(0)
}

impl Prefs {
    pub fn load() -> Prefs {
        Prefs { all: Settings::load(), own: Own::load() }
    }

    pub fn rows(&self) -> Vec<Setting> {
        ROWS.iter()
            .map(|r| Setting { section: r.section.into(), group: r.group.into(), name: r.name.into(), note: r.note.into(), knob: (r.knob)(self) })
            .collect()
    }

    /// `n` counts the rows of this module. Saves at once.
    pub fn set(&mut self, n: usize, choice: usize) -> Then {
        let Some(r) = ROWS.get(n) else { return Then::Nothing };
        let then = (r.set)(self, choice);
        self.save();
        then
    }

    pub fn save(&self) {
        let _ = self.all.save();
        self.own.save();
    }

    pub fn models(&self) -> (Vec<(String, String)>, usize) {
        (MODELS.iter().map(|m| (m.name.to_owned(), m.note.to_owned())).collect(), model(&self.all))
    }
    pub fn pick_model(&mut self, n: usize) {
        let Some(m) = MODELS.get(n) else { return };
        (self.all.engine, self.all.model, self.all.adviser) = (m.engine.clone(), m.id.into(), m.adviser.into());
        self.save();
    }

    pub fn mode(&self) -> usize {
        (self.all.ask_first.len() <= 1) as usize
    }
    pub fn pick_mode(&mut self, n: usize) {
        self.all.ask_first = if n == 1 { vec![Risk::Pay] } else { vec![Risk::Send, Risk::Pay, Risk::Delete, Risk::Install, Risk::Command, Risk::Security] };
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Prefs {
        // Rows are changed directly here, so nothing is written to the user's folder.
        Prefs { all: Settings::default(), own: Own::default() }
    }

    #[test]
    fn every_row_shows_what_was_chosen() {
        for (n, r) in ROWS.iter().enumerate() {
            let mut p = fresh();
            match (r.knob)(&p) {
                Knob::Switch(was) => {
                    (r.set)(&mut p, 0);
                    assert_eq!((r.knob)(&p), Knob::Switch(!was), "row {n}: {}", r.name);
                }
                Knob::Choice(names, _) => {
                    for k in 0..names.len() {
                        (r.set)(&mut p, k);
                        assert!(matches!((r.knob)(&p), Knob::Choice(_, now) if now == k), "row {n}: {} {k}", r.name);
                    }
                }
                _ => {}
            }
        }
    }

    #[test]
    fn every_model_is_found_again() {
        for (n, m) in MODELS.iter().enumerate() {
            let s = Settings { engine: m.engine.clone(), model: m.id.into(), adviser: m.adviser.into(), ..Settings::default() };
            assert_eq!(model(&s), n, "{}", m.name);
        }
    }

    #[test]
    fn money_is_asked_about_in_every_mode() {
        let mut p = fresh();
        p.all.ask_first = vec![Risk::Pay];
        assert_eq!(p.mode(), 1);
        assert_eq!(fresh().mode(), 0);
    }
}
