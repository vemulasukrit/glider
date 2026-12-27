//! Opening links, files, folders and programs, the way the Start menu does it. If the
//! program already has a window, that one comes to the front instead of a second copy.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

use glider_core::{Blocked, How, Outcome, Stop, WindowInfo};
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_NO_ASSOCIATION};
use windows::Win32::UI::Shell::{
    ASSOCF_IS_PROTOCOL, ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW, PathCreateFromUrlW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_core::{HRESULT, HSTRING, PCWSTR, PWSTR};

use crate::DeskHands;
use crate::act::{Tried, nap, wait_for};
use crate::desktop::HIDDEN;
use crate::flatten::shorten;
use crate::input::{Event, send};
use crate::win::{Handle, Sta, secure_screen, title, wide};
use crate::words::plain;

/// Longest a program may take until its first window shows.
const FIRST_WINDOW: Duration = Duration::from_secs(8);
/// Longest until a program that is open already shows one more page.
const NEXT_PAGE: Duration = Duration::from_millis(900);
/// Longest for Windows itself to start something.
pub const STARTING: Duration = Duration::from_secs(10);

/// What somebody wants to open.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Thing {
    Link(String),
    /// A file or folder by its path.
    Place(PathBuf),
    /// One of the folders everybody has, by the name Windows gives it.
    Folder(&'static str),
    Program(String),
}

impl DeskHands {
    pub(crate) fn open_thing(&self, what: &str, stop: &Stop) -> Tried {
        self.front.end();
        let thing = thing(what).map_err(Outcome::failed)?;
        let opener = opener(&thing);
        match thing {
            Thing::Link(link) => self.open_place(&link, opener, &format!("the link {}", shorten(&link, 80)), stop),
            Thing::Folder(shell_name) => self.open_place(shell_name, opener, &format!("the folder \"{}\"", what.trim()), stop),
            Thing::Place(path) => {
                let words = format!("\"{}\"", path.file_name().map_or(path.to_string_lossy(), |n| n.to_string_lossy()));
                may_open(&path).map_err(Outcome::failed)?;
                self.open_place(&path.to_string_lossy(), opener, &words, stop)
            }
            Thing::Program(name) => self.open_program(&name, stop),
        }
    }

    fn open_place(&self, target: &str, opener: Option<String>, words: &str, stop: &Stop) -> Tried {
        if opener.as_ref().is_some_and(|program| self.desk.is_hidden(program)) {
            return Err(Outcome::failed(HIDDEN));
        }
        let before = Before::now(self);
        self.launch(target, stop)?;
        let fits = |w: &WindowInfo| match &opener {
            Some(program) => *program == w.app,
            None => w.front && w.hwnd != before.front,
        };
        // A program that is open already shows it within a moment, or in a page that looks the same as before. Only one
        // that has to start first needs longer.
        let is_open = opener.as_ref().and_then(|program| before.windows.iter().find(|w| w.app == *program)).map(|w| w.hwnd);
        let patience = if is_open.is_some() { NEXT_PAGE } else { FIRST_WINDOW / 2 };
        let mut window = self.window_that_came(&before, fits, patience, stop)?;
        if let (None, Some(old)) = (&window, is_open) {
            window = self.desk.all().into_iter().find(|w| w.hwnd == old);
        }
        Ok(Outcome::done(self.settle_in(window, words, stop)?, How::Direct))
    }

    fn open_program(&self, name: &str, stop: &Stop) -> Tried {
        if self.desk.hides_name(name) {
            return Err(Outcome::failed(HIDDEN));
        }
        let found = self.apps.find(name, stop);
        let app = found.as_ref().ok();
        if let Some(window) = self.desk.all().into_iter().find(|w| crate::programs::belongs_to(w, name, app)) {
            let place = self.come_forward(window.hwnd, stop)?;
            let words = shorten(&window.title, 60);
            return Ok(Outcome::done(format!("{} was open already; its window \"{words}\" is {place} now", window.app), How::Direct));
        }
        let app = found?;
        if app.program.as_ref().is_some_and(|p| self.desk.is_hidden(p)) {
            return Err(Outcome::failed(HIDDEN));
        }
        let before = Before::now(self);
        self.launch(&format!("shell:AppsFolder\\{}", app.id), stop)?;
        let window = self.window_that_came(&before, |w| crate::programs::belongs_to(w, name, Some(&app)), FIRST_WINDOW, stop)?;
        Ok(Outcome::done(self.settle_in(window, &app.name, stop)?, How::Direct))
    }

    /// Lets Windows open something. Windows may ask the user for permission first.
    fn launch(&self, target: &str, stop: &Stop) -> Tried<()> {
        // Windows only lets a new program come to the front if it was started by the one
        // that was used last.
        let _ = send(&[Event::Nudge]);
        let what = target.to_owned();
        match for_shell(STARTING, stop, move || execute(&what))? {
            Some(result) => result.map_err(Outcome::failed),
            None => Err(Outcome::failed("Windows takes unusually long to open that; read the window in a moment")),
        }
    }

    /// Waits for the window of what was just opened. `fits` knows those of its program.
    fn window_that_came(&self, before: &Before, fits: impl Fn(&WindowInfo) -> bool, patience: Duration, stop: &Stop) -> Tried<Option<WindowInfo>> {
        let until = Instant::now() + patience;
        loop {
            let (windows, is_over) = (self.desk.all(), Instant::now() >= until);
            if let Some(window) = before.what_came(&windows, &fits, is_over) {
                return Ok(Some(window.clone()));
            }
            if secure_screen() {
                return Err(permission_asked());
            }
            if is_over {
                return Ok(None);
            }
            nap(60, stop)?;
        }
    }

    fn settle_in(&self, window: Option<WindowInfo>, words: &str, stop: &Stop) -> Tried<String> {
        let came = window.map(|w| self.come_forward(w.hwnd, stop).map(|place| (w.hwnd, place)));
        match came {
            Some(Ok((window, place))) => Ok(format!("opened {words}; \"{}\" is {place} now", shorten(&title(window), 60))),
            Some(Err(why)) if why.blocked != Some(Blocked::Gone) => Err(why),
            // Nothing yet, or only a picture that was there while the program started.
            _ => Ok(format!("opened {words}, but no new window shows yet; read the window in a moment")),
        }
    }

    /// Brings a window to the front to work in it, and says where it is then. Most work can
    /// be done behind other windows as well, so it is no failure if Windows leaves it there.
    fn come_forward(&self, window: Handle, stop: &Stop) -> Tried<&'static str> {
        let came = self.show_window(window, stop);
        if let Err(why) = &came
            && why.blocked.is_some()
        {
            return Err(why.clone());
        }
        self.workplace.note(window, &self.desk);
        Ok(if came.is_ok() { "in front" } else { "open behind the user's window" })
    }
}

/// The windows there were before something was opened.
struct Before {
    /// Front to back.
    windows: Vec<WindowInfo>,
    titles: HashMap<Handle, String>,
    front: Handle,
}

impl Before {
    fn now(hands: &DeskHands) -> Before {
        let windows = hands.desk.all();
        let front = windows.iter().find(|w| w.front).map_or(0, |w| w.hwnd);
        Before { titles: windows.iter().map(|w| (w.hwnd, w.title.clone())).collect(), windows, front }
    }

    /// The window of what was opened: a new one, or an old one with something new in it,
    /// like a browser that got one more page. `windows` are those there are now, front to back.
    fn what_came<'a>(&self, windows: &'a [WindowInfo], fits: impl Fn(&WindowInfo) -> bool, is_over: bool) -> Option<&'a WindowInfo> {
        let is_new = |w: &WindowInfo| !self.titles.contains_key(&w.hwnd);
        let came_forward = |w: &WindowInfo| w.front && w.hwnd != self.front;
        // Many titles change by themselves. Behind other windows that only counts when
        // nothing better has come until the end.
        let says_more = |w: &WindowInfo| (w.front || is_over) && self.titles.get(&w.hwnd) != Some(&w.title);
        let right = windows.iter().find(|w| fits(w) && (is_new(w) || came_forward(w) || says_more(w)));
        right.or_else(|| windows.iter().find(|w| w.front && is_new(w)))
    }
}

fn permission_asked() -> Outcome {
    Outcome::blocked(Blocked::SecureScreen, "Windows asks the user for permission; only the user can answer that")
}

/// Runs something on a thread of its own, set up the way Windows' shell wants it.
/// Such a thread must not lie around idle, so it ends right after.
pub fn for_shell<T: Send + 'static>(limit: Duration, stop: &Stop, job: impl FnOnce() -> T + Send + 'static) -> Tried<Option<T>> {
    let (tell, answer) = sync_channel(1);
    let work = move || {
        let _com = Sta::enter();
        let _ = tell.send(job());
    };
    if std::thread::Builder::new().name("glider-hands-shell".into()).spawn(work).is_err() {
        return Ok(None);
    }
    let until = Instant::now() + limit;
    loop {
        if let Some(value) = wait_for(&answer, Duration::from_millis(250), stop)? {
            return Ok(Some(value));
        }
        if secure_screen() {
            return Err(permission_asked());
        }
        if Instant::now() >= until {
            return Ok(None);
        }
    }
}

/// The error is written for the model.
fn execute(target: &str) -> Result<(), String> {
    let (file, home) = (wide(target), wide(&std::env::var("USERPROFILE").unwrap_or_default()));
    let mut order = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // Without boxes of its own when something goes wrong: the model gets to know instead.
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: PCWSTR(home.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut order) }.map_err(|e| match e.code() {
        code if code == HRESULT::from(ERROR_CANCELLED) => "the user said no to Windows' question about it".into(),
        code if code == HRESULT::from(ERROR_NO_ASSOCIATION) => "Windows knows no program for that kind of file".into(),
        _ => format!("Windows could not open that: {}", e.message()),
    })
}

/// The program that takes a link, a file or a folder, the way windows name it. `None` if
/// Windows does not say, as with Store apps.
fn opener(thing: &Thing) -> Option<String> {
    let (how, kind) = match thing {
        Thing::Folder(_) => return Some("explorer".into()),
        Thing::Place(path) if path.is_dir() => return Some("explorer".into()),
        Thing::Place(path) if path.extension()?.eq_ignore_ascii_case("exe") => return Some(path.file_stem()?.to_string_lossy().to_lowercase()),
        Thing::Place(path) => (ASSOCF_NONE, format!(".{}", path.extension()?.to_string_lossy())),
        Thing::Link(link) => (ASSOCF_IS_PROTOCOL, scheme(link)?.to_owned()),
        Thing::Program(_) => return None,
    };
    let mut text = [0u16; 1024];
    let mut length = text.len() as u32;
    let found = unsafe { AssocQueryStringW(how, ASSOCSTR_EXECUTABLE, &HSTRING::from(kind), None, Some(PWSTR(text.as_mut_ptr())), &mut length) };
    found.ok().ok()?;
    // The length counts the zero at the end.
    let program = String::from_utf16_lossy(&text[..(length as usize).clamp(1, text.len()) - 1]).to_lowercase();
    program.rsplit('\\').next()?.strip_suffix(".exe").map(str::to_owned)
}

/// Link types that only show something, or start a message the user still has to send.
const LINKS: [&str; 10] = ["http", "https", "mailto", "tel", "ms-settings", "ms-windows-store", "spotify", "slack", "msteams", "whatsapp"];

const ELSEWHERE: &str = "files on other computers are not opened";

/// Works out what was meant. The error is written for the model.
fn thing(what: &str) -> Result<Thing, String> {
    let what = what.trim().trim_matches(['"', '\'', '`']).trim();
    if what.is_empty() {
        return Err("say what to open".into());
    }
    if what.starts_with(r"\\") || what.starts_with("//") {
        // Merely looking at such a path sends the user's login to that computer.
        return Err(ELSEWHERE.into());
    }
    if let Some(folder) = folder(what) {
        return Ok(Thing::Folder(folder));
    }
    match scheme(what).map(str::to_lowercase).as_deref() {
        Some("file") => return file_link(what),
        Some(kind) if LINKS.contains(&kind) => return Ok(Thing::Link(what.into())),
        Some(kind) => return Err(format!("links that start with \"{kind}:\" are not opened")),
        None => {}
    }
    if what.starts_with(['~', '%']) || is_drive(what) {
        return path(what);
    }
    if is_web_address(what) {
        return Ok(Thing::Link(format!("{}{what}", if is_this_pc(what) { "http://" } else { "https://" })));
    }
    Ok(Thing::Program(what.into()))
}

/// "https" of "https://x.org". Not the drive letter of "C:\x".
fn scheme(what: &str) -> Option<&str> {
    let (kind, rest) = what.split_once(':')?;
    let spelled = kind.len() > 1
        && kind.starts_with(|c: char| c.is_ascii_alphabetic())
        && kind.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    // "localhost:3000" is an address, and "Notes: today" is a name.
    let first = rest.split('/').next().unwrap_or_default();
    let is_port = !first.is_empty() && first.chars().all(|c| c.is_ascii_digit()) && !kind.eq_ignore_ascii_case("tel");
    (spelled && !is_port && !rest.starts_with(' ')).then_some(kind)
}

/// "file:///C:/My%20notes.txt" is a file on this PC, "file://server/x" is not.
fn file_link(link: &str) -> Result<Thing, String> {
    const LONGEST: usize = 2084;
    let mut text = [0u16; LONGEST];
    let mut length = LONGEST as u32;
    let known = unsafe { PathCreateFromUrlW(&HSTRING::from(link), PWSTR(text.as_mut_ptr()), &mut length, 0) };
    let place = String::from_utf16_lossy(&text[..(length as usize).min(LONGEST)]);
    if known.is_ok() && is_drive(&place) { path(&place) } else { Err(ELSEWHERE.into()) }
}

fn is_drive(what: &str) -> bool {
    let mut letters = what.chars();
    letters.next().is_some_and(|c| c.is_ascii_alphabetic()) && letters.next() == Some(':') && matches!(letters.next(), None | Some('\\' | '/'))
}

fn is_this_pc(address: &str) -> bool {
    address.starts_with("localhost") || address.starts_with(|c: char| c.is_ascii_digit())
}

/// "github.com/x" and "localhost:3000" are addresses, "notes.txt" is a file.
fn is_web_address(what: &str) -> bool {
    const FILES: [&str; 40] = [
        "txt", "md", "pdf", "doc", "docx", "docm", "xls", "xlsx", "xlsm", "ppt", "pptx", "csv", "json", "xml", "html", "htm", "png", "jpg", "jpeg",
        "gif", "svg", "webp", "zip", "rar", "exe", "msi", "bat", "cmd", "ps1", "lnk", "py", "js", "rs", "mp3", "mp4", "mov", "wav", "log", "ini", "rtf",
    ];
    let (host, has_page) = what.split_once('/').map_or((what, false), |(host, _)| (host, true));
    let (name, port) = host.split_once(':').unwrap_or((host, ""));
    if what.contains(' ') || !port.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let parts: Vec<&str> = name.split('.').collect();
    let fine = parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '-'));
    let last = parts.last().map(|l| l.to_lowercase()).unwrap_or_default();
    let numbers = parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok());
    let ending = parts.len() >= 2 && last.len() >= 2 && last.chars().all(char::is_alphabetic) && (has_page || !FILES.contains(&last.as_str()));
    fine && (numbers || ending || name.eq_ignore_ascii_case("localhost"))
}

/// The folders everybody has. The names are the ones Windows understands.
fn folder(what: &str) -> Option<&'static str> {
    let name = plain(what);
    let name = name.strip_suffix(" folder").unwrap_or(&name);
    Some(match name.strip_prefix("my ").unwrap_or(name) {
        "downloads" => "shell:Downloads",
        "documents" => "shell:Personal",
        "desktop" => "shell:Desktop",
        "pictures" => "shell:My Pictures",
        "music" => "shell:My Music",
        "videos" => "shell:My Video",
        "home" => "shell:Profile",
        "recycle bin" | "trash" => "shell:RecycleBinFolder",
        _ => return None,
    })
}

fn path(what: &str) -> Result<Thing, String> {
    let full = PathBuf::from(filled_in(&what.replace('/', "\\")));
    if full.to_string_lossy().starts_with(r"\\") {
        return Err(ELSEWHERE.into());
    }
    if full.exists() { Ok(Thing::Place(full)) } else { Err(format!("there is no file or folder \"{what}\"")) }
}

/// "~\x" and "%APPDATA%\x" with the real folder in place.
fn filled_in(path: &str) -> String {
    let home = || std::env::var("USERPROFILE").unwrap_or_default();
    if let Some(rest) = path.strip_prefix('~') {
        return home() + rest;
    }
    let Some((name, rest)) = path.strip_prefix('%').and_then(|p| p.split_once('%')) else { return path.into() };
    std::env::var(name).map_or_else(|_| path.into(), |value| value + rest)
}

/// Files that would run something are only opened from where installed programs live.
/// The error is written for the model.
fn may_open(path: &Path) -> Result<(), String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // Windows drops dots and spaces at the end of a name, so they must not hide its kind.
    let kind = name.trim_end_matches(['.', ' ']).rsplit_once('.').map(|(_, kind)| kind.to_lowercase()).unwrap_or_default();
    let is_shortcut = matches!(kind.as_str(), "exe" | "lnk" | "url" | "msc");
    if path.is_dir() || !runs_something(&kind) || (is_shortcut && is_installed(path)) {
        return Ok(());
    }
    Err(format!("opening \"{name}\" would run it, which needs the user's yes; use the command tool for that"))
}

fn runs_something(kind: &str) -> bool {
    const KINDS: [&str; 46] = [
        "exe", "com", "bat", "cmd", "ps1", "psm1", "psd1", "ps1xml", "vbs", "vbe", "js", "jse", "wsf", "wsh", "wsc", "msi", "msp", "mst",
        "msix", "msixbundle", "appx", "appxbundle", "appinstaller", "scr", "pif", "cpl", "hta", "reg", "jar", "py", "pyw", "rb", "sh", "lnk",
        "url", "scf", "inf", "msc", "gadget", "application", "appref-ms", "settingcontent-ms", "library-ms", "search-ms", "chm", "rdp",
    ];
    KINDS.contains(&kind)
}

/// In a folder that only installers and the user fill: programs, the Start menu, and for
/// shortcuts the desktop.
fn is_installed(path: &Path) -> bool {
    const PROGRAMS: [(&str, &str); 6] = [
        ("ProgramFiles", ""),
        ("ProgramFiles(x86)", ""),
        ("SystemRoot", r"\System32"),
        ("LOCALAPPDATA", r"\Programs"),
        ("APPDATA", r"\Microsoft\Windows\Start Menu"),
        ("ProgramData", r"\Microsoft\Windows\Start Menu"),
    ];
    const DESKTOPS: [(&str, &str); 2] = [("USERPROFILE", r"\Desktop"), ("PUBLIC", r"\Desktop")];
    // The real place, so that ".." and links to other folders do not help anybody.
    let Ok(real) = path.canonicalize() else { return false };
    let real = real.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
    let is_in = |&(variable, rest): &(&str, &str)| {
        let folder = std::env::var(variable).unwrap_or_default();
        !folder.is_empty() && real.starts_with(&format!("{folder}{rest}\\").to_lowercase())
    };
    PROGRAMS.iter().any(is_in) || (!real.ends_with(".exe") && DESKTOPS.iter().any(is_in))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_meant_is_understood() {
        let link = |what: &str| Ok(Thing::Link(what.into()));
        assert_eq!(thing("https://x.org/a b"), link("https://x.org/a b"));
        assert_eq!(thing(" github.com/rust-lang "), link("https://github.com/rust-lang"));
        assert_eq!(thing("localhost:3000"), link("http://localhost:3000"));
        assert_eq!(thing("192.168.1.20:8080/x"), link("http://192.168.1.20:8080/x"));
        assert_eq!(thing("ms-settings:bluetooth"), link("ms-settings:bluetooth"));
        assert_eq!(thing("mailto:a@b.co"), link("mailto:a@b.co"));
        assert_eq!(thing("tel:123"), link("tel:123"));
        for name in ["\"Visual Studio Code\"", "notepad.exe", "notes.txt", "Notes: today"] {
            assert_eq!(thing(name), Ok(Thing::Program(name.trim_matches('"').into())));
        }
        assert_eq!(thing("My Downloads"), Ok(Thing::Folder("shell:Downloads")));
        assert_eq!(thing("documents folder"), Ok(Thing::Folder("shell:Personal")));
    }

    #[test]
    fn links_to_files_on_this_pc_lead_there() {
        let programs = PathBuf::from(r"C:\Program Files");
        if programs.is_dir() {
            for link in ["file:///C:/Program%20Files", "FILE:///C:/Program Files", "file:///c:/%50rogram%20Files"] {
                let place = thing(link).map(|t| if let Thing::Place(p) = t { p.to_string_lossy().to_lowercase() } else { String::new() });
                assert_eq!(place.as_deref(), Ok(r"c:\program files"), "{link}");
            }
        }
        assert!(thing("file:///C:/no%20such%20file.txt").is_err_and(|e| e.contains("no file or folder")));
    }

    #[test]
    fn the_program_behind_a_folder_is_known() {
        assert_eq!(opener(&Thing::Folder("shell:Downloads")).as_deref(), Some("explorer"));
        assert_eq!(opener(&Thing::Place(std::env::temp_dir())).as_deref(), Some("explorer"));
        assert_eq!(opener(&Thing::Place(r"C:\Tools\Blender.EXE".into())).as_deref(), Some("blender"));
        assert_eq!(opener(&Thing::Place(r"C:\no kind".into())), None);
        assert_eq!(opener(&Thing::Program("word".into())), None);
        assert_eq!(opener(&Thing::Link("no-such-link-kind:x".into())), None);
        // Whatever it is on this PC, it has to look like the name of a program.
        for name in [opener(&Thing::Link("https://x.org".into())), opener(&Thing::Place("x.txt".into()))].into_iter().flatten() {
            assert!(!name.is_empty() && !name.contains(['\\', '"', '%']) && name == name.to_lowercase());
        }
    }

    #[test]
    fn the_window_of_what_was_opened_is_not_mistaken() {
        let window = |hwnd: Handle, app: &str, title: &str| WindowInfo { hwnd, app: app.into(), title: title.into(), ..WindowInfo::default() };
        let in_front = |w: WindowInfo| WindowInfo { front: true, ..w };
        let old = [(1, "/ build"), (2, "Inbox"), (3, "News")].map(|(h, title)| (h, title.to_owned()));
        let before = Before { windows: Vec::new(), titles: HashMap::from(old), front: 1 };
        let came = |windows: &[WindowInfo], is_over| before.what_came(windows, |w| w.app == "chrome", is_over).map(|w| w.hwnd);
        let terminal = in_front(window(1, "terminal", "- build"));
        let (mail, news) = (window(2, "chrome", "Inbox"), window(3, "chrome", "News"));
        assert_eq!(came(&[terminal.clone(), mail.clone(), news.clone()], true), None, "a title that never stands still");
        assert_eq!(came(&[in_front(mail.clone()), terminal.clone()], false), Some(2), "came forward");
        let more_news = window(3, "chrome", "More news");
        assert_eq!(came(&[terminal.clone(), mail.clone(), more_news.clone()], false), None, "perhaps by itself");
        assert_eq!(came(&[terminal.clone(), mail.clone(), more_news.clone()], true), Some(3), "nothing better came");
        assert_eq!(came(&[terminal.clone(), window(9, "chrome", "x"), more_news], false), Some(9), "a new window behind");
        assert_eq!(came(&[in_front(window(8, "openwith", "?")), mail], false), Some(8), "a question of Windows");
    }

    #[test]
    fn unknown_links_and_other_computers_are_refused() {
        for bad in [r"\\server\share\x.docx", "//server/share", "javascript:go()", "some-tool:run", "file://server/share", "", "  \" "] {
            assert!(thing(bad).is_err(), "{bad}");
        }
        let missing = thing(r"C:\there is no such file.txt");
        assert!(missing.is_err_and(|e| e.contains("no file or folder")));
    }

    #[test]
    fn files_that_run_something_need_a_yes() {
        for kind in ["exe", "ps1", "js", "lnk", "msi", "hta"] {
            assert!(may_open(Path::new(&format!(r"C:\Users\someone\Downloads\x.{kind}"))).is_err(), "{kind}");
        }
        assert!(may_open(Path::new(r"C:\Users\someone\Downloads\x.exe. ")).is_err());
        assert!(may_open(Path::new(r"C:\Users\someone\Downloads\x.pdf")).is_ok());
        let windows = std::env::var("SystemRoot").unwrap_or_default();
        assert!(may_open(Path::new(&format!(r"{windows}\System32\notepad.exe"))).is_ok());
    }

    #[test]
    fn paths_with_shortcuts_are_filled_in() {
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        assert_eq!(filled_in(r"~\x"), format!(r"{home}\x"));
        assert_eq!(filled_in(r"%USERPROFILE%\x"), format!(r"{home}\x"));
        assert_eq!(filled_in(r"%NO_SUCH_THING%\x"), r"%NO_SUCH_THING%\x");
        assert_eq!(filled_in(r"C:\x"), r"C:\x");
    }
}
