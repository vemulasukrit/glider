//! The settings of the mind, kept in `mind.json`. Missing or unknown fields never stop the file
//! from opening, and one bad value never costs the others.

use std::path::{Path, PathBuf};

use glider_core::{Effort, Settings, paths};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::ladder::Dial;

pub const FILE: &str = "mind.json";

/// Full-price tokens for one dollar with the quick model of today, Haiku 5.5. Only used once, to turn
/// the old caps in dollars into tokens. Users of a dearer model get more than their old cap meant.
const TOKENS_FOR_A_DOLLAR: f64 = 10_000_000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Short,
    Normal,
    Teaching,
    Own,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AfterRestart {
    #[default]
    GoOn,
    Ask,
    No,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub effort: Dial,
    /// A hard lid on `effort` and on everything the ladder does by itself.
    pub highest: Dial,
    /// Go on with the other service when one is full.
    pub other_service: bool,

    pub memory: bool,
    /// Nothing is read or written until this is false again.
    pub paused: bool,
    pub learn: bool,
    pub recipes: bool,
    /// Health, belief and the like may be kept as facts.
    pub sensitive: bool,

    pub style: Style,
    pub own_style: String,

    /// Tokens at full price. 0 = none.
    pub task_budget: u64,
    pub day_budget: u64,
    /// Part of the plan's window kept for the user: 0.2.
    pub keep_free: f32,
    pub go_on_at_reset: bool,

    pub helpers: u8,
    pub after_restart: AfterRestart,
    /// Percent of battery from which background work may run. 0 = always, over 100 = never on battery.
    pub battery_from: u8,
    pub make_up_missed: bool,
    pub results: PathBuf,
    /// Days that finished tasks are kept. 0 = always.
    pub keep_days: u32,
}

impl Default for Prefs {
    fn default() -> Prefs {
        let user = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        Prefs {
            effort: Dial::Automatic,
            highest: Dial::Extra,
            other_service: true,
            memory: true,
            paused: false,
            learn: true,
            recipes: true,
            sensitive: false,
            style: Style::Short,
            own_style: String::new(),
            task_budget: 0,
            day_budget: 0,
            keep_free: 0.2,
            go_on_at_reset: true,
            helpers: 2,
            after_restart: AfterRestart::GoOn,
            battery_from: 30,
            make_up_missed: true,
            results: user.join("Documents").join("Glider"),
            keep_days: 30,
        }
    }
}

impl Prefs {
    /// Reads the file in `home`. Without one, the old settings of the app are taken over once. The
    /// text says what was wrong with a file; the damaged file is kept as `mind.broken.json`.
    pub fn load(home: &Path, old: &Settings) -> (Prefs, Option<String>) {
        let path = home.join(FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Prefs::from_settings(old), None),
            Err(e) => return (Prefs::from_settings(old), Some(format!("{FILE} could not be read: {e}"))),
        };
        let (prefs, bad) = match serde_json::from_str::<Map<String, Value>>(text.trim_start_matches('\u{feff}')) {
            Ok(fields) => Prefs::from_fields(fields),
            Err(e) => (Prefs::from_settings(old), vec![e.to_string()]),
        };
        if bad.is_empty() {
            return (prefs, None);
        }
        // Without the copy the next save would wipe out what the user wrote.
        let _ = std::fs::copy(&path, home.join("mind.broken.json"));
        (prefs, Some(format!("{FILE} had mistakes, a copy is in mind.broken.json: {}", bad.join(", "))))
    }

    /// Fields this version does not know stay in the file.
    pub fn save(&self, home: &Path) -> std::io::Result<()> {
        let path = home.join(FILE);
        let old = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str::<Map<String, Value>>(&text).ok());
        let mut fields = old.unwrap_or_default();
        if let Value::Object(new) = serde_json::to_value(self)? {
            fields.extend(new);
        }
        paths::save(&path, &serde_json::to_vec_pretty(&fields)?)
    }

    fn from_settings(old: &Settings) -> Prefs {
        let tokens = |dollars: f64| if dollars > 0.0 { (dollars * TOKENS_FOR_A_DOLLAR) as u64 } else { 0 };
        let effort = match old.effort {
            Effort::Quick => Dial::Low,
            // Low is what the app starts with, so it is no sign of a wish.
            Effort::Low => Dial::Automatic,
            Effort::Medium => Dial::Medium,
            Effort::High => Dial::High,
            Effort::Extra => Dial::Extra,
            Effort::Max => Dial::Max,
        };
        let budgets = (tokens(old.task_cap), tokens(old.day_cap));
        Prefs { effort, memory: old.memory, recipes: old.recipes, task_budget: budgets.0, day_budget: budgets.1, ..Prefs::default() }
    }

    /// Takes over every field that can be read. The others keep their first value and are named.
    fn from_fields(fields: Map<String, Value>) -> (Prefs, Vec<String>) {
        let (mut prefs, mut bad) = (Prefs::default(), Vec::new());
        let Ok(Value::Object(mut all)) = serde_json::to_value(&prefs) else { return (prefs, bad) };
        for (name, value) in fields {
            let Some(before) = all.insert(name.clone(), value) else {
                // From a newer version: nothing to read here.
                all.shift_remove(&name);
                continue;
            };
            match serde_json::from_value(Value::Object(all.clone())) {
                Ok(read) => prefs = read,
                Err(_) => {
                    all.insert(name.clone(), before);
                    bad.push(name);
                }
            }
        }
        (prefs.in_bounds(), bad)
    }

    /// Numbers written by hand can be anything. These are the limits of MIND.md 8.2.
    pub fn in_bounds(mut self) -> Prefs {
        self.helpers = self.helpers.min(4);
        self.keep_free = if self.keep_free.is_finite() { self.keep_free.clamp(0.0, 0.5) } else { 0.2 };
        // "Automatic" is no height, so it cannot be a lid.
        if self.highest == Dial::Automatic {
            self.highest = Dial::Extra;
        }
        self
    }

    /// The dial for a task: the user's words for this task win over the menu, the lid over both.
    pub fn dial(&self, asked: Option<Dial>) -> Dial {
        asked.unwrap_or(self.effort).min(self.highest)
    }

    /// Whether anything may be read from or written to the memory now.
    pub fn remembers(&self) -> bool {
        self.memory && !self.paused
    }

    /// Whether background work may run with this battery.
    pub fn background_on(&self, battery: Option<u8>, plugged: bool) -> bool {
        plugged || battery.is_none_or(|percent| percent >= self.battery_from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own under the temp folder, deleted at the end.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Home {
            let path = std::env::temp_dir().join(format!("glider-mind-prefs-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Home(path)
        }
        fn write(&self, text: &str) {
            std::fs::write(self.0.join(FILE), text).unwrap();
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_was_saved_comes_back() {
        let home = Home::new("round");
        let prefs = Prefs { effort: Dial::High, style: Style::Own, own_style: "like a pirate".into(), helpers: 0, keep_free: 0.35, ..Prefs::default() };
        prefs.save(&home.0).unwrap();
        assert_eq!(Prefs::load(&home.0, &Settings::default()), (prefs, None));
    }

    #[test]
    fn one_bad_value_does_not_cost_the_others() {
        let home = Home::new("bad");
        home.write("\u{feff}{\"effort\":\"ultra\",\"keep_days\":7,\"from_the_future\":{\"a\":1},\"helpers\":99,\"style\":\"teaching\"}");
        let (prefs, trouble) = Prefs::load(&home.0, &Settings::default());
        assert_eq!((prefs.effort, prefs.keep_days, prefs.helpers, prefs.style), (Dial::Automatic, 7, 4, Style::Teaching));
        assert!(trouble.unwrap().contains("effort"));
        assert!(home.0.join("mind.broken.json").exists());
    }

    #[test]
    fn a_broken_file_is_kept_and_named() {
        let home = Home::new("broken");
        home.write("{\"effort\":");
        let (prefs, trouble) = Prefs::load(&home.0, &Settings::default());
        assert_eq!(prefs, Prefs::default());
        assert!(trouble.is_some());
        assert_eq!(std::fs::read_to_string(home.0.join("mind.broken.json")).unwrap(), "{\"effort\":");
    }

    #[test]
    fn fields_of_a_newer_version_survive_a_save() {
        let home = Home::new("newer");
        home.write(r#"{"from_the_future":{"a":1},"keep_days":7}"#);
        let (prefs, trouble) = Prefs::load(&home.0, &Settings::default());
        assert_eq!(trouble, None, "an unknown field is no mistake");
        Prefs { keep_days: 90, ..prefs }.save(&home.0).unwrap();
        let text = std::fs::read_to_string(home.0.join(FILE)).unwrap();
        assert!(text.contains("from_the_future") && text.contains("90"), "{text}");
    }

    #[test]
    fn the_first_time_the_old_settings_count() {
        let home = Home::new("first");
        assert_eq!(Prefs::load(&home.0, &Settings::default()), (Prefs::default(), None));
        let old = Settings { memory: false, effort: Effort::High, day_cap: 0.5, ..Settings::default() };
        let (prefs, _) = Prefs::load(&home.0, &old);
        assert_eq!((prefs.memory, prefs.recipes, prefs.effort, prefs.day_budget, prefs.task_budget), (false, true, Dial::High, 5_000_000, 0));
    }

    #[test]
    fn the_lid_and_the_battery_hold() {
        let prefs = Prefs { effort: Dial::Medium, highest: Dial::High, ..Prefs::default() };
        assert_eq!([prefs.dial(None), prefs.dial(Some(Dial::Max)), prefs.dial(Some(Dial::Low))], [Dial::Medium, Dial::High, Dial::Low]);
        assert_eq!(Prefs { highest: Dial::Automatic, ..Prefs::default() }.in_bounds().highest, Dial::Extra);
        assert!(prefs.background_on(Some(30), false) && prefs.background_on(None, false) && prefs.background_on(Some(3), true));
        assert!(!prefs.background_on(Some(29), false));
        assert!(!Prefs { battery_from: 101, ..Prefs::default() }.background_on(Some(100), false));
    }
}
