//! Which agent programs are on this PC, without starting any of them.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use glider_core::Engine;
use serde_json::{Value, json};

use crate::MCP_WORD;
use crate::child;

/// An agent program on this PC.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// "Claude Code"
    pub name: String,
    pub program: PathBuf,
    /// What to put into `Settings::engine` to let this program do Glider's thinking.
    pub engine: Engine,
    /// How to give this program Glider's tools when the user works in it.
    pub connect: Connect,
}

/// How to add Glider to a program as an MCP server.
#[derive(Clone, Debug, PartialEq)]
pub enum Connect {
    /// A command for a terminal.
    Run(String),
    /// A text that belongs into a file of the program.
    Paste { file: PathBuf, text: String },
}

/// What Glider knows about one program.
pub struct Known {
    /// What its file is called, without the ending.
    pub file: &'static str,
    pub name: &'static str,
    /// The words that make it speak the Agent Client Protocol.
    pub agent: &'static [&'static str],
    /// The words that add an MCP server; Glider's own program follows. None if only
    /// its settings file can do that.
    pub add: &'static [&'static str],
    /// The words that remove an older entry first, for programs that refuse to replace one.
    pub remove: &'static [&'static str],
    /// Its settings file in the user's folder, if Glider may make a copy of it. Claude
    /// Code's is left out: it also holds things about the account, so only Claude Code
    /// itself touches it.
    pub settings: Option<&'static str>,
}

pub const KNOWN: [Known; 6] = [
    Known {
        file: "claude",
        name: "Claude Code",
        agent: &[],
        add: &["mcp", "add", "--transport", "stdio", "--scope", "user", "glider", "--"],
        remove: &["mcp", "remove", "--scope", "user", "glider"],
        settings: None,
    },
    Known { file: "codex", name: "Codex", agent: &[], add: &["mcp", "add", "glider", "--"], remove: &[], settings: Some(".codex/config.toml") },
    Known {
        file: "gemini",
        name: "Gemini CLI",
        agent: &["--acp"],
        // Here the "--" stands behind the program.
        add: &["mcp", "add", "--scope", "user", "glider"],
        remove: &[],
        settings: Some(".gemini/settings.json"),
    },
    Known {
        file: "copilot",
        name: "Copilot",
        agent: &["--acp", "--stdio"],
        add: &["mcp", "add", "glider", "--"],
        remove: &["mcp", "remove", "glider"],
        settings: Some(".copilot/mcp-config.json"),
    },
    Known {
        file: "opencode",
        name: "opencode",
        agent: &["acp"],
        add: &["mcp", "add", "glider", "--global", "--"],
        remove: &[],
        settings: Some(".config/opencode/opencode.json"),
    },
    Known { file: "cursor-agent", name: "Cursor", agent: &["acp"], add: &[], remove: &[], settings: Some(".cursor/mcp.json") },
];

/// The folders programs are usually put into.
pub struct Places {
    /// The folders in PATH.
    pub path: Vec<PathBuf>,
    /// C:\Users\<name>
    pub home: PathBuf,
    /// …\AppData\Roaming
    pub roaming: PathBuf,
    /// …\AppData\Local
    pub local: PathBuf,
}

impl Places {
    pub fn here() -> Places {
        let folder = |name: &str| std::env::var_os(name).map(PathBuf::from).unwrap_or_default();
        let path = std::env::var_os("PATH").unwrap_or_default();
        Places { path: std::env::split_paths(&path).collect(), home: folder("USERPROFILE"), roaming: folder("APPDATA"), local: folder("LOCALAPPDATA") }
    }

    /// PATH first. An app that was started before an installation has an old PATH, so
    /// the usual folders come after it.
    fn folders(&self) -> Vec<PathBuf> {
        let mut all = self.path.clone();
        for near in [".local/bin", ".bun/bin", ".volta/bin", ".opencode/bin", ".claude/local", "scoop/shims"] {
            all.push(self.home.join(near));
        }
        all.push(self.roaming.join("npm"));
        for near in ["Microsoft/WinGet/Links", "pnpm", "cursor-agent", "Programs/cursor-agent", "Yarn/bin"] {
            all.push(self.local.join(near));
        }
        // An unknown home would turn these into "somewhere near here".
        all.retain(|f| f.is_absolute());
        all
    }

    fn find(&self, file: &str) -> Option<PathBuf> {
        if file == "codex" {
            // The entry in PATH leads here too, but through a link that costs Windows
            // memory with every start.
            let real = self.home.join(".codex/packages/standalone/current/bin/codex.exe");
            if real.is_absolute() && child::is_file(&real) {
                return Some(real);
            }
        }
        let found = child::find_in(file, &self.folders());
        if file == "codex" { found.or_else(|| self.newest_codex()) } else { found }
    }

    /// The Codex app brings its own copy, in a folder with a new name after each update.
    fn newest_codex(&self) -> Option<PathBuf> {
        let bin = Some(self.local.join("OpenAI/Codex/bin")).filter(|b| b.is_absolute())?;
        let programs = std::fs::read_dir(bin).ok()?.flatten().map(|folder| folder.path().join("codex.exe"));
        let age = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        programs.filter(|p| child::is_file(p)).max_by_key(age)
    }
}

/// The agent programs on this PC, with how to connect each to Glider. Starts nothing.
/// It looks into every folder of PATH, which can take a tenth of a second when the disk
/// is slow, so don't call it where the screen is drawn.
pub fn found() -> Vec<Found> {
    let glider = std::env::current_exe().unwrap_or_else(|_| "glider.exe".into());
    found_in(&Places::here(), &glider)
}

pub fn found_in(places: &Places, glider: &Path) -> Vec<Found> {
    let one = |known: &Known| {
        let program = places.find(known.file)?;
        let engine = match known.file {
            "claude" => Engine::ClaudeCode,
            "codex" => Engine::Codex,
            // By name and not by place, so that it survives an update of the program.
            _ => Engine::Agent([&[known.file], known.agent].concat().join(" ")),
        };
        // What a terminal finds by itself needs no path.
        let on_path = child::find_in(known.file, &places.path).as_ref() == Some(&program);
        let word = if on_path { known.file.into() } else { program.display().to_string() };
        Some(Found { name: known.name.into(), engine, connect: how(known, &word, glider, &places.home), program })
    };
    KNOWN.iter().filter_map(one).collect()
}

/// Finds one of the known programs, also where a terminal would not.
pub fn locate(file: &str) -> Option<PathBuf> {
    Places::here().find(file)
}

/// "gemini", "gemini.cmd" and "C:\tools\Gemini.exe" are all the same program.
pub fn known(program: &str) -> Option<&'static Known> {
    let stem = Path::new(program).file_stem()?.to_str()?;
    KNOWN.iter().find(|k| k.file.eq_ignore_ascii_case(stem))
}

fn how(known: &Known, program: &str, glider: &Path, home: &Path) -> Connect {
    if let (true, Some(settings)) = (known.add.is_empty(), known.settings) {
        return Connect::Paste { file: home.join(settings), text: file_with(entry(glider)) };
    }
    let program = quoted(program);
    // PowerShell, the usual terminal, takes a line that begins with a quote for a text.
    let start = if program.starts_with('"') { "& " } else { "" };
    let words: Vec<String> = add_words(known, glider).iter().map(|w| quoted(w)).collect();
    Connect::Run(format!("{start}{program} {}", words.join(" ")))
}

/// Everything behind the program's own name that adds Glider.
pub fn add_words(known: &Known, glider: &Path) -> Vec<String> {
    let mut words: Vec<String> = known.add.iter().map(|w| w.to_string()).collect();
    words.push(glider.display().to_string());
    if known.add.last() != Some(&"--") {
        words.push("--".into());
    }
    words.push(MCP_WORD.into());
    words
}

/// The entry most programs understand.
pub fn entry(glider: &Path) -> Value {
    json!({"type": "stdio", "command": glider.display().to_string(), "args": [MCP_WORD]})
}

/// A whole settings file with nothing but the entry in it.
pub fn file_with(entry: Value) -> String {
    format!("{:#}", json!({"mcpServers": {"glider": entry}}))
}

/// For a terminal. A bare "--" gets lost in PowerShell.
fn quoted(word: &str) -> String {
    let harmless = !word.is_empty() && word != "--" && word.chars().all(|c| c.is_alphanumeric() || matches!(c, '\\' | '/' | ':' | '.' | '-' | '_' | '~'));
    if harmless { word.to_string() } else { format!("\"{word}\"") }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A pretend user folder that disappears at the end.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Home {
            let folder = std::env::temp_dir().join(format!("glider-found-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Home(folder)
        }
        fn put(&self, file: &str) -> PathBuf {
            let file = self.0.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, "").unwrap();
            file
        }
        fn places(&self) -> Places {
            Places { path: vec![self.0.join("bin")], home: self.0.join("me"), roaming: self.0.join("me/roaming"), local: self.0.join("me/local") }
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn programs_are_found_where_installers_put_them() {
        let home = Home::new("all");
        assert!(found_in(&home.places(), Path::new("glider.exe")).is_empty());
        home.put("me/.local/bin/claude.exe");
        home.put("me/roaming/npm/gemini");
        let gemini = home.put("me/roaming/npm/gemini.cmd");
        home.put("bin/opencode.exe");
        home.put("me/local/cursor-agent/cursor-agent.cmd");
        let all = found_in(&home.places(), Path::new(r"C:\Glider\glider.exe"));
        assert_eq!(all.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Claude Code", "Gemini CLI", "opencode", "Cursor"]);
        assert_eq!(all[1].program, gemini);
        assert_eq!(all[0].engine, Engine::ClaudeCode);
        assert_eq!(all[1].engine, Engine::Agent("gemini --acp".into()));
        assert_eq!(all[2].engine, Engine::Agent("opencode acp".into()));
        // This one is in PATH, so its name is enough.
        assert_eq!(all[2].connect, Connect::Run(r#"opencode mcp add glider --global "--" C:\Glider\glider.exe --mcp"#.into()));
        let Connect::Paste { file, text } = &all[3].connect else { panic!("Cursor has no command for it") };
        assert_eq!(*file, home.places().home.join(".cursor/mcp.json"));
        let entry: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(entry["mcpServers"]["glider"], json!({"type":"stdio","command":r"C:\Glider\glider.exe","args":["--mcp"]}));
    }

    #[test]
    fn codex_is_looked_for_where_it_moves_to() {
        let home = Home::new("codex");
        let old = home.put("me/local/OpenAI/Codex/bin/aaa/codex.exe");
        std::thread::sleep(std::time::Duration::from_millis(20));
        let new = home.put("me/local/OpenAI/Codex/bin/0b1/codex.exe");
        home.put("me/local/OpenAI/Codex/bin/readme.txt");
        assert_eq!(home.places().find("codex"), Some(new.clone()));
        // An update: the new folder replaces the old ones.
        fs::remove_dir_all(new.parent().unwrap()).unwrap();
        assert_eq!(home.places().find("codex"), Some(old));
        let on_path = home.put("bin/codex.cmd");
        assert_eq!(home.places().find("codex"), Some(on_path));
        let real = home.put("me/.codex/packages/standalone/current/bin/codex.exe");
        assert_eq!(home.places().find("codex").unwrap().canonicalize().unwrap(), real.canonicalize().unwrap());
    }

    #[test]
    fn commands_can_be_pasted_into_any_terminal() {
        let run = |file: &str, glider: &str| match how(known(file).unwrap(), file, Path::new(glider), Path::new("x")) {
            Connect::Run(line) => line,
            other => panic!("{other:?}"),
        };
        let spaced = r"C:\Program Files\Glider\glider.exe";
        assert_eq!(run("claude", spaced), format!(r#"claude mcp add --transport stdio --scope user glider "--" "{spaced}" --mcp"#));
        assert_eq!(run("codex", r"C:\g.exe"), r#"codex mcp add glider "--" C:\g.exe --mcp"#);
        assert_eq!(run("gemini", r"C:\g.exe"), r#"gemini mcp add --scope user glider C:\g.exe "--" --mcp"#);
        assert_eq!(run(r"C:\my tools\copilot.cmd", r"C:\g.exe"), r#"& "C:\my tools\copilot.cmd" mcp add glider "--" C:\g.exe --mcp"#);
    }

    #[test]
    fn known_programs_go_by_many_names() {
        assert_eq!(known(r"C:\tools\Gemini.EXE").unwrap().name, "Gemini CLI");
        assert_eq!(known("copilot.cmd").unwrap().name, "Copilot");
        assert!(known("my-agent").is_none());
    }

    /// Only looks, starts nothing, and shows nothing but how long it took.
    #[test]
    fn looking_on_this_pc_works() {
        for one in found() {
            assert!(child::is_file(&one.program), "{}", one.name);
        }
    }
}
