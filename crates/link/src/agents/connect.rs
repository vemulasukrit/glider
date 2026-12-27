//! Adds Glider to another program as an MCP server.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use glider_core::paths;
use serde_json::{Value, json};

use super::found::{self, Connect, Found, Known};
use crate::child::Program;

/// These programs start slowly, but not that slowly.
const LONGEST: Duration = Duration::from_secs(60);

/// Gives one of the found programs Glider's tools, for the times the user works in it.
/// Tells what was done, or what went wrong, in words for the user.
///
/// This changes the settings of another program. Call it only when the user has just
/// asked for it. Where Glider may read the settings, a copy is kept next to them, with
/// ".before-glider" at the end of its name.
pub async fn connect(found: &Found) -> Result<String, String> {
    let glider = std::env::current_exe().map_err(|e| format!("Windows does not say where Glider is. {e}"))?;
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).ok_or("Windows does not say where your folder is.")?;
    connect_in(found, &glider, &home).await
}

/// Gives a session that is opened in `folder` Glider's tools, and no other. The user's own set-up
/// for everything else stays as it is.
pub async fn connect_here(claude: &Path, folder: &Path) -> Result<(), String> {
    let glider = std::env::current_exe().map_err(|e| format!("Windows does not say where Glider is. {e}"))?;
    connect_there(claude, &glider, folder).await
}

async fn connect_there(claude: &Path, glider: &Path, folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| format!("{} can't be made. {e}", folder.display()))?;
    let run = async |words: &[&str]| {
        let without = &["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SSE_PORT"];
        let args = words.iter().map(|w| w.to_string()).collect();
        Program { path: claude.into(), args, env: Vec::new(), without, folder: Some(folder.into()) }.run(LONGEST).await
    };
    // Fails when there is no older entry, which is fine.
    let _ = run(&["mcp", "remove", "--scope", "local", "glider"]).await;
    let glider = glider.display().to_string();
    run(&["mcp", "add", "--transport", "stdio", "--scope", "local", "glider", "--", &glider, crate::MCP_WORD])
        .await
        .map(drop)
        .map_err(|why| format!("Claude Code did not accept Glider. {why}"))
}

async fn connect_in(found: &Found, glider: &Path, home: &Path) -> Result<String, String> {
    let file = found.program.file_stem().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let known = found::known(&file).ok_or_else(|| format!("Glider does not know how to connect {}.", found.name))?;
    match &found.connect {
        Connect::Paste { file, .. } => add_to_file(file, glider)?,
        Connect::Run(_) => let_it_add(known, &found.program, glider, home).await?,
    }
    Ok(format!("{} can use Glider now. If it is open, start it again.", found.name))
}

/// The program's own command does it. It knows best what its settings look like.
async fn let_it_add(known: &Known, path: &Path, glider: &Path, home: &Path) -> Result<(), String> {
    if let Some(settings) = known.settings {
        for name in [settings.to_string(), format!("{settings}c")] {
            keep_copy(&home.join(name))?;
        }
    }
    let run = async |args: Vec<String>| {
        let without = &["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SSE_PORT"];
        let folder = Some(home.to_path_buf()).filter(|h| h.is_dir());
        Program { path: path.into(), args, env: Vec::new(), without, folder }.run(LONGEST).await
    };
    if !known.remove.is_empty() {
        // Fails when there is no older entry, which is fine.
        let _ = run(known.remove.iter().map(|w| w.to_string()).collect()).await;
    }
    run(found::add_words(known, glider)).await.map(drop).map_err(|why| format!("{} did not accept it. {why}", known.name))
}

/// Adds the entry to a settings file and leaves everything else in it alone.
fn add_to_file(file: &Path, glider: &Path) -> Result<(), String> {
    let by_hand = || format!("Glider can't add itself to {}. Please add this yourself:\n{}", file.display(), found::file_with(found::entry(glider)));
    let mut all = match fs::read_to_string(file) {
        Ok(text) if !text.trim_start_matches('\u{FEFF}').trim().is_empty() => {
            serde_json::from_str::<Value>(text.trim_start_matches('\u{FEFF}')).map_err(|_| by_hand())?
        }
        Ok(_) => json!({}),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(format!("{} can't be read. {e}", file.display())),
    };
    let servers = all.as_object_mut().ok_or_else(by_hand)?.entry("mcpServers").or_insert_with(|| json!({}));
    servers.as_object_mut().ok_or_else(by_hand)?.insert("glider".into(), found::entry(glider));
    keep_copy(file)?;
    let text = serde_json::to_vec_pretty(&all).map_err(|_| by_hand())?;
    let folder = file.parent().unwrap_or(file);
    fs::create_dir_all(folder).and_then(|()| paths::save(file, &text)).map_err(|e| format!("{} can't be written. {e}", file.display()))
}

/// A copy of the file as it was before Glider was in it.
fn keep_copy(file: &Path) -> Result<(), String> {
    let Ok(now) = fs::read(file) else { return Ok(()) };
    let mut copy = file.as_os_str().to_owned();
    copy.push(".before-glider");
    let copy = PathBuf::from(copy);
    // The second time, Glider is already in the file, and the first copy is the good one.
    let ours_inside = now.windows(6).any(|w| w == b"glider");
    if ours_inside && copy.exists() {
        return Ok(());
    }
    fs::write(&copy, now).map_err(|e| format!("Glider changes nothing, because it can't keep a copy of {} first. {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::found::{Places, found_in};

    /// A pretend user folder. The real one is never touched by a test.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Home {
            let folder = std::env::temp_dir().join(format!("glider connect {} {name}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(folder.join("bin")).unwrap();
            Home(folder)
        }
        /// A program that writes down what it was told.
        fn program(&self, name: &str, ends: &str) -> Found {
            let script = format!("@echo %* >> \"%~dp0{name}.log\"\r\n{ends}\r\n");
            fs::write(self.0.join(format!("bin/{name}.cmd")), script).unwrap();
            let places = Places { path: vec![self.0.join("bin")], home: self.0.clone(), roaming: PathBuf::new(), local: PathBuf::new() };
            found_in(&places, Path::new("unused")).into_iter().find(|f| f.program.file_stem().is_some_and(|s| s == name)).unwrap()
        }
        fn log(&self, name: &str) -> Vec<String> {
            fs::read_to_string(self.0.join(format!("bin/{name}.log"))).unwrap_or_default().lines().map(|l| l.trim().to_string()).collect()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn programs_add_glider_themselves_and_a_copy_is_kept() {
        let home = Home::new("run");
        let glider = Path::new(r"C:\Program Files\Glider\glider.exe");
        fs::create_dir_all(home.0.join(".gemini")).unwrap();
        fs::write(home.0.join(".gemini/settings.json"), "{\"theme\":\"dark\"}").unwrap();
        let gemini = home.program("gemini", "@exit /b 0");
        let said = connect_in(&gemini, glider, &home.0).await.unwrap();
        assert_eq!(said, "Gemini CLI can use Glider now. If it is open, start it again.");
        assert_eq!(home.log("gemini"), [r#"mcp add --scope user glider "C:\Program Files\Glider\glider.exe" -- --mcp"#]);
        assert_eq!(fs::read_to_string(home.0.join(".gemini/settings.json.before-glider")).unwrap(), "{\"theme\":\"dark\"}");

        // Claude Code refuses to replace an entry, so the old one goes first.
        let claude = home.program("claude", "@exit /b 0");
        connect_in(&claude, glider, &home.0).await.unwrap();
        let log = home.log("claude");
        assert_eq!(log[0], "mcp remove --scope user glider");
        assert!(log[1].starts_with("mcp add --transport stdio --scope user glider -- ") && log.len() == 2, "{log:?}");
    }

    #[tokio::test]
    async fn a_refusal_is_passed_on() {
        let home = Home::new("refuse");
        let codex = home.program("codex", "@echo Error: config.toml is damaged 1>&2\r\n@exit /b 2");
        let why = connect_in(&codex, Path::new("g.exe"), &home.0).await.unwrap_err();
        assert_eq!(why, "Codex did not accept it. It said: Error: config.toml is damaged");
    }

    #[tokio::test]
    async fn files_keep_everything_else() {
        let home = Home::new("file");
        let cursor = home.program("cursor-agent", "");
        let file = home.0.join(".cursor/mcp.json");
        let glider = Path::new(r"C:\Glider\glider.exe");
        let read = |f: &Path| serde_json::from_str::<Value>(&fs::read_to_string(f).unwrap()).unwrap();

        // Nothing there yet.
        connect_in(&cursor, glider, &home.0).await.unwrap();
        assert_eq!(read(&file)["mcpServers"]["glider"]["command"], r"C:\Glider\glider.exe");

        let before = "\u{FEFF}{\"mcpServers\":{\"other\":{\"command\":\"x\"}},\"more\":[1]}";
        fs::write(&file, before).unwrap();
        connect_in(&cursor, glider, &home.0).await.unwrap();
        // Once more, after an update moved Glider.
        connect_in(&cursor, Path::new(r"D:\g.exe"), &home.0).await.unwrap();
        let now = read(&file);
        assert_eq!((&now["mcpServers"]["other"]["command"], &now["more"]), (&json!("x"), &json!([1])));
        assert_eq!(now["mcpServers"]["glider"]["command"], r"D:\g.exe");
        assert_eq!(fs::read_to_string(home.0.join(".cursor/mcp.json.before-glider")).unwrap(), before);

        // What Glider can't read it does not touch.
        for odd in ["{ // a comment\n}", "[]", "{\"mcpServers\":[]}"] {
            fs::write(&file, odd).unwrap();
            assert!(connect_in(&cursor, glider, &home.0).await.unwrap_err().contains("add this yourself"));
            assert_eq!(fs::read_to_string(&file).unwrap(), odd);
        }
    }
}
