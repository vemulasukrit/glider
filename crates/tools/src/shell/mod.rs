//! The "shell" tool: runs one PowerShell command without a window. Stop and the time
//! limit end the command together with everything it has started.

mod chain;
mod output;
mod process;

use std::path::Path;
use std::time::{Duration, Instant};

use glider_core::{Stop, Tool};
use serde_json::json;

use crate::Answer;
use crate::ask::Ask;
use crate::win::trouble;
use output::Output;
use process::Hidden;

const USUAL_TIME: f64 = 60.0;
const LONGEST_TIME: f64 = 600.0;

/// Stands before every command: UTF-8 in both directions, wide tables, no progress
/// bars, and lists that are not cut off after four entries.
const BEFORE: &str = "try{$OutputEncoding=[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);\
                      $Host.UI.RawUI.BufferSize=[Management.Automation.Host.Size]::new(200,3000)}catch{};\
                      $ProgressPreference='SilentlyContinue';$FormatEnumerationLimit=20";
/// Stands behind it, and tells if the last step worked.
const AFTER: &str = "exit $(if($?){0}elseif($LASTEXITCODE){$LASTEXITCODE}else{1})";

/// Makes other programs behave when nobody watches them.
const ENVIRONMENT: &[(&str, &str)] = &[
    ("NO_COLOR", "1"),
    // Fail at once instead of asking for a password in a window that nobody can see.
    ("GIT_TERMINAL_PROMPT", "0"),
    // Without this, `git status` writes a file, so it would not only look.
    ("GIT_OPTIONAL_LOCKS", "0"),
    // A folder from a stranger may hold settings that make `git status` or `git log` run
    // a program. These two win over them.
    ("GIT_CONFIG_COUNT", "2"),
    ("GIT_CONFIG_KEY_0", "core.fsmonitor"),
    ("GIT_CONFIG_VALUE_0", "false"),
    ("GIT_CONFIG_KEY_1", "log.showSignature"),
    ("GIT_CONFIG_VALUE_1", "false"),
    ("PYTHONUTF8", "1"),
    ("PYTHONUNBUFFERED", "1"),
    ("WSL_UTF8", "1"),
    // A program in the working folder must not pass itself off as `git`.
    ("NoDefaultCurrentDirectoryInExePath", "1"),
];

pub fn tool() -> Tool {
    Tool {
        name: "shell".into(),
        about: "Runs one Windows PowerShell 5.1 command without a window and returns what it prints. Use it for what the other tools cannot do. \
                Every call starts fresh, so put steps that belong together into one command. If the command changes something, the user is asked \
                first. Example: {\"command\":\"Get-Process | Sort-Object CPU -Descending | Select-Object -First 5 Name, CPU\"}"
            .into(),
        schema: json!({
            "type": "object",
            "properties": {
                "command": {"type": "string"},
                "folder": {"type": "string", "description": "Where to run it, like Documents or C:\\work. Usually the home folder."},
                "seconds": {"type": "number", "description": "Time limit, 60 if left out, at most 600"}
            },
            "required": ["command"]
        }),
    }
}

/// Where to run a command, if the model said so.
pub fn folder(ask: &Ask) -> Option<String> {
    ask.word(&["folder", "cwd", "dir", "directory", "workdir", "workingdirectory", "workingfolder", "path", "in"])
}

/// Exactly what is going to run, so that the user can be asked about it before.
pub fn script(ask: &Ask) -> Result<String, String> {
    const EXAMPLE: &str = "Say what to run, in command. Example: {\"command\":\"Get-Date\"}";
    let text = ask.word(&["command", "commands", "cmd", "script", "code", "line", "run"]).ok_or(EXAMPLE)?;
    Ok(chain::translated(without_fence(&text)))
}

pub fn run(ask: &Ask, folder: &Path, stop: &Stop) -> Answer {
    let line = command_line(&script(ask)?);
    // Windows takes no longer ones.
    if line.encode_utf16().count() >= 32_700 {
        return Err("The command is too long. Write it into a .ps1 file with the files tool, then run that file.".into());
    }
    let limit = time_limit(ask);
    let mut program = Hidden::start(&line, folder, ENVIRONMENT).map_err(|e| format!("PowerShell did not start. {}", trouble(&e)))?;
    let mut output = Output::default();
    let code = watch(&mut program, &mut output, limit, stop)?;
    let text = output.text();
    let Some(code) = code else {
        let seconds = limit.as_secs_f64();
        let hint = "Set seconds if it needs longer, up to 600. To open something that goes on running, use Start-Process.";
        return Err(format!("It was not done after {seconds} s, so it was ended. {hint}\n{text}").trim_end().to_string());
    };
    let still = program.let_go();
    let running = if still.is_empty() { String::new() } else { format!("\nStill running: {}.", still.join(", ")) };
    // Windows programs that crash have codes like 0xC0000005, which read better as -1073741819.
    match (code as i32, text.is_empty()) {
        (0, true) => Ok(format!("Done. It printed nothing.{running}")),
        (0, false) => Ok(format!("Done.\n{text}{running}")),
        (code, true) => Err(format!("It ended with code {code} and printed nothing.{running}")),
        (code, false) => Err(format!("It ended with code {code}.\n{text}{running}")),
    }
}

/// Collects the output until the program ends. None means that time ran out.
fn watch(program: &mut Hidden, output: &mut Output, limit: Duration, stop: &Stop) -> Result<Option<u32>, String> {
    let until = Instant::now() + limit;
    loop {
        program.read(|bytes| output.add(bytes));
        if stop.is_cancelled() {
            program.end();
            return Err("Stopped.".into());
        }
        if let Some(code) = program.wait(Duration::from_millis(10)) {
            program.read(|bytes| output.add(bytes));
            return Ok(Some(code));
        }
        if Instant::now() > until {
            program.end();
            return Ok(None);
        }
    }
}

fn time_limit(ask: &Ask) -> Duration {
    let mut seconds = ask.number(&["seconds", "timeout", "timeoutseconds", "timelimit", "limit", "timeoutms"]).unwrap_or(USUAL_TIME);
    if seconds > LONGEST_TIME * 5.0 {
        // Many models are used to thousandths of a second.
        seconds /= 1000.0;
    }
    Duration::from_secs_f64(seconds.clamp(1.0, LONGEST_TIME))
}

fn command_line(script: &str) -> String {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let program = format!(r"{windows}\System32\WindowsPowerShell\v1.0\powershell.exe");
    let whole = quoted(&format!("{BEFORE}\n{script}\n{AFTER}"));
    // RemoteSigned lets the user's own scripts run, and small helpers such as npm.ps1,
    // but no unsigned ones from the internet. Windows itself would refuse them all.
    format!("\"{program}\" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy RemoteSigned -OutputFormat Text -Command {whole}")
}

/// Packs a text so that a program gets it back as one argument, letter for letter.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in text.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                // Backslashes only count as special right before a quote.
                out.push_str(&"\\".repeat(slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.push_str(&"\\".repeat(slashes));
    out.push('"');
    out
}

/// Models like to wrap code into ```powershell … ```.
fn without_fence(text: &str) -> &str {
    let text = text.trim();
    let Some(inner) = text.strip_prefix("```").and_then(|t| t.strip_suffix("```")) else { return text };
    match inner.split_once('\n') {
        Some((language, code)) if language.trim().chars().all(char::is_alphanumeric) => code.trim(),
        _ => inner.trim(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn run_in(folder: &Path, input: Value) -> Answer {
        run(&Ask::read(&input, "command"), folder, &Stop::new())
    }

    #[test]
    fn results_say_what_happened() {
        let temp = crate::testing::Folder::new();
        temp.file("a b.txt", "x");
        let run = |command: &str| run_in(temp.path(), json!({"command": command}));
        // Starting PowerShell takes a while, so these run side by side.
        std::thread::scope(|scope| {
            let words = scope.spawn(|| run("'₹ तेज़ \"quoted\\\" back\\\\slash'; '₹' | findstr .; (Get-ChildItem).Name; $Host.UI.RawUI.BufferSize.Width"));
            let nothing = scope.spawn(|| run("$x = 5"));
            let failed = scope.spawn(|| run("cmd /c exit 3"));
            let unknown = scope.spawn(|| run("Get-Foo"));
            let chain = scope.spawn(|| run("cmd /c exit 1 && 'no' || 'yes'"));
            let broken = scope.spawn(|| run("if ("));
            assert_eq!(words.join().unwrap(), Ok("Done.\n₹ तेज़ \"quoted\\\" back\\\\slash\n₹\na b.txt\n200".into()));
            assert_eq!(nothing.join().unwrap(), Ok("Done. It printed nothing.".into()));
            assert_eq!(failed.join().unwrap(), Err("It ended with code 3 and printed nothing.".into()));
            assert_eq!(chain.join().unwrap(), Ok("Done.\nyes".into()));
            let unknown = unknown.join().unwrap().unwrap_err();
            assert!(unknown.starts_with("It ended with code 1.\nGet-Foo : ") && !unknown.contains("CategoryInfo"), "{unknown}");
            let broken = broken.join().unwrap().unwrap_err();
            assert!(broken.contains("Missing") && broken.contains("'if"), "{broken}");
        });
    }

    #[test]
    fn slow_commands_end_in_time_and_keep_what_they_printed() {
        let said = run_in(&std::env::temp_dir(), json!({"command": "Start-Sleep 300", "seconds": 1})).unwrap_err();
        assert!(said.starts_with("It was not done after 1 s, so it was ended."), "{said}");
        // On a busy PC, PowerShell may need many seconds to start. This is quicker.
        let mut program = Hidden::start("cmd /d /c echo first& ping -n 300 127.0.0.1 >nul", &std::env::temp_dir(), &[]).unwrap();
        let mut output = Output::default();
        assert_eq!(watch(&mut program, &mut output, Duration::from_secs(4), &Stop::new()), Ok(None));
        assert_eq!(output.text(), "first");
    }

    #[test]
    fn stop_ends_it_at_once() {
        let stop = Stop::new();
        let soon = stop.clone();
        let (tell, hear) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            let _ = tell.send(Instant::now());
            soon.cancel();
        });
        let said = run(&Ask::read(&json!("Start-Sleep 300"), "command"), &std::env::temp_dir(), &stop);
        let late = hear.recv().unwrap().elapsed();
        assert_eq!(said, Err("Stopped.".into()));
        assert!(late < Duration::from_millis(500), "{late:?}");
    }

    #[test]
    fn arguments_survive_the_trip() {
        assert_eq!(quoted("a b"), "\"a b\"");
        assert_eq!(quoted("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(quoted(r#"C:\dir\"#), r#""C:\dir\\""#);
        assert_eq!(quoted(r#"a\\"b"#), r#""a\\\\\"b""#);
    }

    #[test]
    fn small_models_are_understood() {
        let ask = |input: Value| Ask::read(&input, "command");
        assert_eq!(script(&ask(json!("Get-Date"))).unwrap(), "Get-Date");
        assert_eq!(script(&ask(json!({"cmd": "```powershell\nGet-Date\n```"}))).unwrap(), "Get-Date");
        assert_eq!(script(&ask(json!({"command": "```Get-Date```"}))).unwrap(), "Get-Date");
        assert!(script(&ask(json!({"command": " "}))).unwrap_err().contains("Example"));
        assert_eq!(time_limit(&ask(json!({}))), Duration::from_secs(60));
        assert_eq!(time_limit(&ask(json!({"timeout": 30000}))), Duration::from_secs(30));
        assert_eq!(time_limit(&ask(json!({"timeout_ms": "120,000"}))), Duration::from_secs(120));
        assert_eq!(time_limit(&ask(json!({"seconds": 1000}))), Duration::from_secs(600));
        assert!(run_in(&std::env::temp_dir(), json!({"command": "x".repeat(40_000)})).unwrap_err().contains(".ps1"));
    }
}
