//! Other programs, started out of sight and never left behind.

use std::future::pending;
use std::io;
use std::os::windows::io::BorrowedHandle;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rmcp::transport::child_process::process_wrap::tokio::resume_process;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};
use tokio_util::task::AbortOnDropHandle;
use windows::Win32::System::Threading::{ABOVE_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED};

use crate::family::Family;
use crate::wording;

/// How much of a program's complaints is remembered.
const MEMORY: usize = 4096;
/// The longest complaint worth showing.
const SHOWN: usize = 300;
/// A dying program may still be writing its reason.
const LAST_BREATH: Duration = Duration::from_millis(200);
/// How long a program that is no longer needed may take to put its things in order.
const FAREWELL: Duration = Duration::from_millis(500);

/// A program and how to start it.
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub path: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Names it must not inherit from us.
    pub without: &'static [&'static str],
    pub folder: Option<PathBuf>,
}

/// A running program. Dropping it ends it, together with everything it started,
/// except for apps the user can see.
pub struct Child {
    family: Family,
    /// How it ended, once it has.
    end: watch::Receiver<Option<ExitStatus>>,
    complaints: Arc<Mutex<Vec<u8>>>,
    listener: Reading,
    /// Keys and passwords it was given. They must not appear in its complaints.
    secrets: Vec<String>,
}

/// Somebody who listens in the background until this is dropped.
type Reading = AbortOnDropHandle<()>;

/// A program that was just started, with the two ends to talk through.
pub struct Started {
    pub child: Child,
    pub into: ChildStdin,
    pub out: ChildStdout,
}

impl Program {
    /// Starts it without any window. Must be called inside a tokio runtime.
    pub fn start(&self) -> io::Result<Started> {
        let mut command = Command::new(&self.path);
        command.args(&self.args).envs(self.env.iter().map(|(name, value)| (name, value)));
        for name in self.without {
            command.env_remove(name);
        }
        if let Some(folder) = &self.folder {
            command.current_dir(folder);
        }
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // It sleeps until it is in its family. So nothing it starts can be missed.
        // The user waits for its first word, also while other programs keep the whole processor busy. What it starts
        // itself runs like everything else.
        command.creation_flags((CREATE_NO_WINDOW | CREATE_SUSPENDED | ABOVE_NORMAL_PRIORITY_CLASS).0);
        let mut process = command.spawn()?;
        let family = match wake(&process) {
            Ok(family) => family,
            Err(e) => {
                let _ = process.start_kill();
                return Err(e);
            }
        };
        let (Some(into), Some(out), Some(err)) = (process.stdin.take(), process.stdout.take(), process.stderr.take()) else {
            family.end();
            return Err(io::Error::other("the program started without a way to talk to it"));
        };
        let complaints = Arc::new(Mutex::new(Vec::new()));
        let listener = remember(err, complaints.clone());
        let (tell, end) = watch::channel(None);
        tokio::spawn(async move {
            // If Windows can't say how it ended, `tell` is dropped, and that says enough.
            if let Ok(status) = process.wait().await {
                tell.send_replace(Some(status));
            }
        });
        Ok(Started { child: Child { family, end, complaints, listener, secrets: self.secrets() }, into, out })
    }

    /// Runs it to its end. If it fails, gives the reason in its own words.
    pub async fn run(&self, longest: Duration) -> Result<(), String> {
        let Started { child, into, out } = self.start().map_err(|e| format!("Windows could not start it. {e}"))?;
        // Nobody is there to answer its questions, so it should not wait for that.
        drop(into);
        // Many programs print their errors here.
        let said = remember(out, child.complaints.clone());
        if timeout(longest, child.ended()).await.is_err() {
            return Err(format!("It did not finish within {} seconds.", longest.as_secs()));
        }
        if child.end.borrow().is_some_and(|status| status.success()) {
            return Ok(());
        }
        last_breath(&said).await;
        Err(child.last_words().await)
    }

    /// The values of everything that is called a key or a password.
    fn secrets(&self) -> Vec<String> {
        let mut named: Vec<(&str, &str)> = self.env.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        for arg in &self.args {
            // "--api-key=abc", "Authorization: Bearer abc", "https://example.com?token=abc"
            named.extend(arg.match_indices(['=', ':']).map(|(at, _)| (&arg[..at], &arg[at + 1..])));
        }
        // "--api-key abc"
        let pairs = self.args.windows(2).filter(|pair| pair[0].starts_with('-') && !pair[0].contains('='));
        named.extend(pairs.map(|pair| (pair[0].as_str(), pair[1].as_str())));
        let secret = |name: &str| ["KEY", "TOKEN", "SECRET", "PASS", "AUTH", "CREDENTIAL"].iter().any(|w| name.to_uppercase().contains(w));
        // A short one would hide half of every sentence.
        named.into_iter().filter(|(name, value)| secret(name) && value.trim().len() >= 6).map(|(_, value)| value.trim().to_string()).collect()
    }
}

/// Lets a program run that was started asleep.
fn wake(process: &tokio::process::Child) -> io::Result<Family> {
    let handle = process.raw_handle().ok_or_else(|| io::Error::other("the program ended before it began"))?;
    // SAFETY: `process` keeps the handle open for longer than we use it.
    let handle = unsafe { BorrowedHandle::borrow_raw(handle) };
    let family = Family::of(handle)?;
    resume_process(handle)?;
    Ok(family)
}

impl Child {
    /// Whether the program has come to a bad end.
    ///
    /// The end of its output alone does not tell: what the program has started may hold it
    /// open for ever. And a good end means nothing, as long as somebody still talks: some
    /// programs hand over to another one, for example those in Python that use "exec".
    pub fn has_failed(&self) -> bool {
        self.family.has_failed()
    }

    /// Waits until the program has failed and its last output has had time to arrive.
    pub async fn failed(&self) {
        self.ended().await;
        if self.end.borrow().is_some_and(|status| status.success()) {
            return pending().await;
        }
        sleep(LAST_BREATH).await;
    }

    async fn ended(&self) {
        let _ = self.end.clone().wait_for(Option::is_some).await;
    }

    /// Why it stopped, in its own words when it left any.
    pub async fn last_words(&self) -> String {
        last_breath(&self.listener).await;
        let said = pick(&self.complaints.lock().unwrap_or_else(PoisonError::into_inner), &self.secrets);
        if !said.is_empty() {
            return format!("It said: {said}");
        }
        let end = *self.end.borrow();
        match end.map(|status| status.code()) {
            Some(Some(code)) => format!("It closed with code {code} and gave no reason."),
            Some(None) => "It closed and gave no reason.".into(),
            None => "It stopped answering.".into(),
        }
    }

    /// Lets it end by itself, which it should once its input is closed. Not for long.
    pub async fn farewell(self) {
        let began = Instant::now();
        while !self.family.is_gone() && began.elapsed() < FAREWELL {
            sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        self.family.end();
    }
}

/// Keeps the end of what a program complains about. It must always be read, or
/// the program would hang once Windows' own buffer is full.
fn remember(mut from: impl AsyncRead + Unpin + Send + 'static, into: Arc<Mutex<Vec<u8>>>) -> Reading {
    Reading::new(tokio::spawn(async move {
        let mut piece = [0; 1024];
        while let Ok(n @ 1..) = from.read(&mut piece).await {
            let mut kept = into.lock().unwrap_or_else(PoisonError::into_inner);
            kept.extend_from_slice(&piece[..n]);
            let extra = kept.len().saturating_sub(MEMORY);
            kept.drain(..extra);
        }
    }))
}

/// Waits a moment for what a dying program is still saying.
async fn last_breath(reading: &Reading) {
    let began = Instant::now();
    while !reading.is_finished() && began.elapsed() < LAST_BREATH {
        sleep(Duration::from_millis(5)).await;
    }
}

/// The one line that says most: the last that speaks of an error, or else the last.
fn pick(complaints: &[u8], secrets: &[String]) -> String {
    // If the beginning was forgotten, what is left may start with half a key, which
    // would not be recognised as one.
    let whole = complaints.len() < MEMORY;
    let start = if whole { 0 } else { complaints.iter().position(u8::is_ascii_whitespace).unwrap_or(complaints.len()) };
    let mut text = without_colours(&String::from_utf8_lossy(&complaints[start..]));
    for secret in secrets {
        text = text.replace(secret, "[hidden]");
    }
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let bad = |l: &&&str| {
        let l = l.to_lowercase();
        ["error", "not found", "not recognized", "cannot", "failed", "denied"].iter().any(|w| l.contains(w))
    };
    let line = lines.iter().rev().find(bad).or(lines.last()).copied().unwrap_or_default();
    wording::cut(line, SHOWN)
}

/// Removes the colour codes programs write for terminals.
fn without_colours(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut letters = text.chars();
    while let Some(c) = letters.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        // Escape, "[", numbers, and one letter that ends it.
        if letters.next() == Some('[') {
            letters.by_ref().find(|c| c.is_ascii_alphabetic());
        }
    }
    out
}

/// What Windows can start, in the order a terminal tries them.
const ENDINGS: [&str; 4] = ["com", "exe", "bat", "cmd"];

/// Finds a program the way a terminal would, without starting it. "npx" is
/// found as "npx.cmd", which starting it by name alone would miss.
pub fn find(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    find_in(name, &std::env::split_paths(&path).collect::<Vec<_>>())
}

pub(crate) fn find_in(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    if name.trim().is_empty() {
        return None;
    }
    let given = Path::new(name);
    if given.components().count() > 1 {
        return startable(given);
    }
    // An empty entry in PATH would mean "the current folder", which could be anywhere.
    folders.iter().filter(|f| !f.as_os_str().is_empty()).find_map(|f| startable(&f.join(given)))
}

fn startable(path: &Path) -> Option<PathBuf> {
    let complete = path.extension().is_some_and(|e| ENDINGS.iter().any(|known| e.eq_ignore_ascii_case(known)));
    if complete && is_file(path) {
        return Some(path.to_path_buf());
    }
    ENDINGS.iter().find_map(|ending| {
        let mut whole = path.as_os_str().to_owned();
        whole.push(".");
        whole.push(ending);
        let whole = PathBuf::from(whole);
        is_file(&whole).then_some(whole)
    })
}

/// Does not follow links: programs from the Store are links that can be started
/// but not looked into.
pub(crate) fn is_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_dir())
}

/// Splits a command the way Windows programs expect: spaces separate, quotes keep
/// together, and a backslash is just part of a path.
pub(crate) fn split(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut started) = (false, false);
    for c in command.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if std::mem::take(&mut started) {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncReadExt;

    use super::*;

    /// Every Windows has cmd. With /d it runs nothing the user configured.
    fn cmd(line: &str) -> Program {
        let args = ["/d", "/c", line].map(String::from).to_vec();
        Program { path: find("cmd").expect("Windows has cmd"), args, ..Program::default() }
    }

    #[tokio::test]
    async fn output_and_reason_are_kept() {
        let mut s = cmd("echo hello& echo Error: no such thing 1>&2& echo bye 1>&2& exit 3").start().unwrap();
        let mut out = String::new();
        s.out.read_to_string(&mut out).await.unwrap();
        assert_eq!(out.trim(), "hello");
        assert_eq!(s.child.last_words().await, "It said: Error: no such thing");
        assert_eq!(s.child.last_words().await, "It said: Error: no such thing");

        let s = cmd("exit 7").start().unwrap();
        s.child.failed().await;
        assert!(s.child.has_failed());
        assert_eq!(s.child.last_words().await, "It closed with code 7 and gave no reason.");
    }

    #[tokio::test]
    async fn running_to_the_end_tells_how_it_went() {
        assert_eq!(cmd("echo fine").run(Duration::from_secs(20)).await, Ok(()));
        assert_eq!(cmd("echo Error: no& exit 1").run(Duration::from_secs(20)).await, Err("It said: Error: no".into()));
        // It asks something, and nobody will ever answer.
        assert!(cmd("set /p x=Really?& exit 5").run(Duration::from_secs(20)).await.is_err());
        let slow = cmd("ping -n 30 127.0.0.1").run(Duration::from_millis(300)).await;
        assert_eq!(slow, Err("It did not finish within 0 seconds.".into()));
    }

    #[tokio::test]
    async fn dropping_it_ends_the_whole_family() {
        // The outer cmd starts an inner one that waits for input for ever.
        let mut s = cmd("echo up& cmd /d /c set /p x=").start().unwrap();
        let mut first = [0; 2];
        s.out.read_exact(&mut first).await.unwrap();
        assert_eq!(&first, b"up");
        assert!(!s.child.has_failed());
        let began = Instant::now();
        drop(s.child);
        // The output only ends when nobody holds it any more. Our end of the input
        // stays open, so the inner cmd could not have ended by itself.
        let mut rest = Vec::new();
        s.out.read_to_end(&mut rest).await.unwrap();
        assert!(began.elapsed() < Duration::from_secs(10));
        drop(s.into);
    }

    /// Those are links that only Windows can follow, and they run in a box of their own.
    #[tokio::test]
    #[ignore = "needs winget, which not every PC has"]
    async fn programs_from_the_store_start_too() {
        let program = Program { path: find("winget").unwrap(), args: vec!["--version".into()], ..Program::default() };
        let mut s = program.start().unwrap();
        let mut out = String::new();
        s.out.read_to_string(&mut out).await.unwrap();
        assert!(out.starts_with('v'), "{out}");
    }

    #[test]
    fn programs_are_found_like_in_a_terminal() {
        let folder = std::env::temp_dir().join(format!("glider-find-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // npm writes both: one for other shells, one for Windows.
        std::fs::write(folder.join("npx"), "#!/bin/sh").unwrap();
        std::fs::write(folder.join("npx.cmd"), "@echo off").unwrap();
        let folders = [PathBuf::new(), folder.join("missing"), folder.clone()];
        assert_eq!(find_in("npx", &folders), Some(folder.join("npx.cmd")));
        assert_eq!(find_in("NPX.CMD", &folders), Some(folder.join("NPX.CMD")));
        assert_eq!(find_in("nothing", &folders), None);
        assert_eq!(find_in(" ", &folders), None);
        assert_eq!(find_in(folder.join("npx").to_str().unwrap(), &[]), Some(folder.join("npx.cmd")));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn commands_split_like_windows_does() {
        assert_eq!(split(r#"gemini --acp"#), ["gemini", "--acp"]);
        assert_eq!(split(r#" "C:\Program Files\a b\x.exe"  --name "two words" "" "#), [r"C:\Program Files\a b\x.exe", "--name", "two words", ""]);
        assert!(split("   ").is_empty());
    }

    #[test]
    fn the_line_that_matters_is_picked() {
        let npm = b"\x1b[31mnpm ERR!\x1b[0m start\nError: Cannot find module 'x'\n    at load (a.js:1)\n\nNode.js v22.1.0\n";
        assert_eq!(pick(npm, &[]), "Error: Cannot find module 'x'");
        assert_eq!(pick(b"one\ntwo\n", &[]), "two");
        assert_eq!(pick(b"", &[]), "");
        assert!(pick("error ä".repeat(200).as_bytes(), &[]).chars().count() <= SHOWN + 1);
        // The beginning was forgotten, and with it half a key.
        let long = format!("3xyz is no good key: error {}", "x".repeat(MEMORY));
        assert!(pick(&long.as_bytes()[..MEMORY], &["abc123xyz".into()]).starts_with("is no good key"));
    }

    #[tokio::test]
    async fn keys_do_not_appear_in_complaints() {
        let env = [("NOTES_API_KEY", "abc123xyz"), ("NOTES_FOLDER", "my-notes"), ("PASS", "no")].map(|(n, v)| (n.to_string(), v.to_string()));
        let program = Program { env: env.to_vec(), ..cmd("echo Error: no access to %NOTES_FOLDER% with key %NOTES_API_KEY% 1>&2") };
        let mut s = program.start().unwrap();
        s.out.read_to_string(&mut String::new()).await.unwrap();
        assert_eq!(s.child.last_words().await, "It said: Error: no access to my-notes with key [hidden]");

        let given = |args: &[&str]| Program { args: args.iter().map(|a| a.to_string()).collect(), ..Program::default() }.secrets();
        assert_eq!(given(&["-y", "notes", "--api-key", "abc123xyz", "--stdio"]), ["abc123xyz"]);
        assert_eq!(given(&["--api-key=abc123xyz", "--folder=my-notes", "--stdio"]), ["abc123xyz"]);
        assert_eq!(given(&["https://example.com/mcp", "--header", "Authorization: Bearer abc123xyz"]), ["Bearer abc123xyz"]);
        assert_eq!(given(&["https://example.com/mcp?token=abc123xyz"]), ["abc123xyz"]);
    }
}
