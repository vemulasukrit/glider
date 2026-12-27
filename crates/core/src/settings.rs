//! The user's choices, kept in `settings.json`. Keys are never stored here.

use serde::{Deserialize, Serialize};

use crate::chat::Effort;
use crate::face::Risk;
use crate::paths;
use std::path::PathBuf;

/// Who does the thinking.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    /// Anthropic's API with the user's key.
    #[default]
    Claude,
    /// OpenAI's API with the user's key.
    OpenAi,
    /// Any service that speaks OpenAI's format. The text is the name in `services`.
    Service(String),
    /// The user's own Claude Code, already signed in.
    ClaudeCode,
    /// A session in the user's own Claude app, which asks Glider for work.
    ClaudeApp,
    /// The user's own Codex, already signed in.
    Codex,
    /// Any program that speaks the Agent Client Protocol. The text is the command.
    Agent(String),
}

/// A service that speaks OpenAI's chat format: OpenRouter, Groq, Ollama, LM Studio…
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Service {
    pub name: String,
    pub url: String,
    pub needs_key: bool,
    pub model: String,
    /// Dollars per million tokens, when known.
    pub price_in: f64,
    pub price_out: f64,
    pub sees: bool,
}

/// An outside MCP server whose tools Glider may use.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outside {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: std::collections::BTreeMap<String, String>,
    pub on: bool,
}

/// How fast Glider's pointer moves. Has no effect on cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    Calm,
    #[default]
    Balanced,
    Fast,
}

impl Pace {
    /// Longest wait for the pointer to arrive before acting, in milliseconds.
    pub const fn wait_ms(self) -> u32 {
        match self {
            Pace::Calm => 620,
            Pace::Balanced => 80,
            Pace::Fast => 30,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mic {
    /// Listens only while the shortcut is held, or after pressing the microphone.
    #[default]
    Hold,
    /// Keeps listening after the bar is opened. Free with the recogniser of this PC; with
    /// a live voice from a plan, listening counts against that plan.
    Open,
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub engine: Engine,
    /// The quick model that does most of the work.
    pub model: String,
    /// The strong model it asks when stuck. Empty = never.
    pub adviser: String,
    pub effort: Effort,
    pub services: Vec<Service>,
    pub outside: Vec<Outside>,

    /// Tried in order. The first one that is free is used.
    pub shortcuts: Vec<String>,
    pub mic: Mic,

    pub pace: Pace,
    /// Keep typing into Glider while it works in other apps.
    pub keep_typing: bool,
    /// Always ask first for these.
    pub ask_first: Vec<Risk>,
    /// Programs Glider must never see or touch, by name: "keepass", "1password".
    pub hidden_apps: Vec<String>,

    /// Stop when a day costs more than this many dollars. 0 = no limit.
    pub day_cap: f64,
    /// Ask before one request costs more than this. 0 = no limit.
    pub task_cap: f64,

    /// "#RRGGBB"
    pub bubble: String,
    pub ink: String,
    pub size: f32,
    /// Show Glider in screenshots and screen recordings.
    pub in_recordings: bool,

    /// The language he speaks, in English words or as a code: "hindi", "de". Empty = as in his Claude app.
    pub language: String,
    /// The user's own standing instructions.
    pub instructions: String,
    pub memory: bool,
    pub recipes: bool,
    pub welcomed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            engine: Engine::ClaudeCode,
            // Measured on 24 December 2026: as quick to its first word as Haiku, and it finishes what Haiku gets lost in.
            model: "claude-sonnet-5-6".into(),
            adviser: "claude-opus-5-6".into(),
            effort: Effort::Low,
            services: Vec::new(),
            outside: Vec::new(),
            shortcuts: vec!["Ctrl+Shift+Space".into(), "Ctrl+Alt+G".into()],
            mic: Mic::Open,
            pace: Pace::Balanced,
            keep_typing: true,
            ask_first: vec![Risk::Send, Risk::Pay, Risk::Delete, Risk::Install, Risk::Command, Risk::Security],
            hidden_apps: vec!["keepass".into(), "keepassxc".into(), "1password".into(), "bitwarden".into()],
            // The owner wants no caps.
            day_cap: 0.0,
            task_cap: 0.0,
            bubble: "#121316".into(),
            ink: "#FFFFFF".into(),
            size: 1.0,
            in_recordings: false,
            language: String::new(),
            instructions: String::new(),
            memory: true,
            recipes: true,
            welcomed: false,
        }
    }
}

/// Every language that Claude's ear understands, with the letters that English does not have.
const LANGUAGES: [(&str, &str, &str, &[std::ops::RangeInclusive<char>]); 20] = [
    ("en", "english", "english", &[]), ("cs", "czech", "čeština", &[]), ("da", "danish", "dansk", &[]), ("nl", "dutch", "nederlands", &[]), ("fr", "french", "français", &[]), ("de", "german", "deutsch", &[]),
    ("el", "greek", "ελληνικά", &['\u{370}'..='\u{3ff}', '\u{1f00}'..='\u{1fff}']), ("hi", "hindi", "हिन्दी", &['\u{900}'..='\u{97f}']), ("id", "indonesian", "bahasa indonesia", &[]), ("it", "italian", "italiano", &[]),
    ("ja", "japanese", "日本語", &['\u{3040}'..='\u{30ff}', '\u{3400}'..='\u{9fff}']), ("ko", "korean", "한국어", &['\u{1100}'..='\u{11ff}', '\u{3130}'..='\u{318f}', '\u{ac00}'..='\u{d7af}']),
    ("no", "norwegian", "norsk", &[]), ("pl", "polish", "polski", &[]), ("pt", "portuguese", "português", &[]), ("ru", "russian", "русский", &['\u{400}'..='\u{52f}']), ("es", "spanish", "español", &[]),
    ("sv", "swedish", "svenska", &[]), ("tr", "turkish", "türkçe", &[]), ("uk", "ukrainian", "українська", &['\u{400}'..='\u{52f}']),
];

/// A language that can be heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Language {
    pub code: &'static str,
    pub name: &'static str,
    pub letters: &'static [std::ops::RangeInclusive<char>],
}

/// "German", "de", "de-AT" and "Deutsch" are one. None = Claude's ear does not know it.
pub fn language(word: &str) -> Option<Language> {
    let word = word.trim().to_lowercase();
    let code = word.split(['-', '_']).next().unwrap_or_default();
    LANGUAGES.iter().find(|(c, name, own, _)| *c == code || *name == word || *own == word).map(|(code, name, _, letters)| Language { code, name, letters })
}

/// What he speaks: as he told Glider, else as his Claude app has it, else English.
pub fn spoken() -> Language {
    let own = Settings::load().language;
    let app = || {
        let text = std::fs::read(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".claude").join("settings.json")).ok()?;
        serde_json::from_slice::<serde_json::Value>(&text).ok()?["language"].as_str().map(str::to_string)
    };
    language(&own).or_else(|| language(&app()?)).unwrap_or(Language { code: "en", name: "english", letters: &[] })
}

impl Settings {
    /// Which plan works is the user's choice; the models of it and how hard they think are ours. An older file may
    /// still hold a choice from when that was different. Tests compare models, so they may choose.
    fn with_our_models(mut self) -> Settings {
        if std::env::var_os("GLIDER_TELL").is_none() {
            let ours = Settings::default();
            match self.engine {
                Engine::ClaudeCode => (self.model, self.adviser) = (ours.model, ours.adviser),
                Engine::Codex => (self.model, self.adviser) = ("gpt-6-luna".into(), "gpt-6.1-terra".into()),
                _ => {}
            }
            self.effort = ours.effort;
        }
        self
    }

    /// Reads the file. A missing or damaged file gives the defaults; a damaged one
    /// is kept next to it as `settings.broken.json` so nothing is lost.
    pub fn load() -> Settings {
        let p = paths::file("settings.json");
        let Ok(text) = std::fs::read_to_string(&p) else {
            return Settings::default();
        };
        match serde_json::from_str(&text) {
            Ok(s) => Settings::with_our_models(s),
            Err(_) => {
                let _ = std::fs::copy(&p, paths::file("settings.broken.json"));
                Settings::default()
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let text = serde_json::to_vec_pretty(self).expect("settings are plain data");
        paths::save(&paths::file("settings.json"), &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_has_many_names() {
        for (word, code) in [("German", "de"), ("deutsch", "de"), ("de-AT", "de"), ("हिन्दी", "hi"), ("Hindi", "hi"), ("日本語", "ja")] {
            assert_eq!(language(word).map(|l| l.code), Some(code), "{word}");
        }
        assert_eq!(language("klingon"), None);
        assert_eq!(language(""), None);
    }

    #[test]
    fn old_or_partial_files_still_open() {
        let s: Settings = serde_json::from_str(r#"{"model":"gpt-6-luna","engine":"open_ai","something_new":1}"#).unwrap();
        assert_eq!(s.engine, Engine::OpenAi);
        assert_eq!(s.model, "gpt-6-luna");
        assert_eq!(s.day_cap, 0.0);
    }

    #[test]
    fn round_trip() {
        let s = Settings { engine: Engine::Service("Ollama".into()), ..Settings::default() };
        let t = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&t).unwrap(), s);
    }
}
