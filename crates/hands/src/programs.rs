//! The programs on this PC: what people call them, what Windows calls them, and which
//! windows are theirs.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use glider_core::{Outcome, Stop, WindowInfo};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{BHID_EnumItems, IEnumShellItems, IShellItem, IShellItem2, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows_core::{GUID, Interface, PWSTR, w};

use crate::act::Tried;
use crate::open::{STARTING, for_shell};
use crate::win::{Owned, hwnd};
use crate::words::{Found, fit, pick, plain};

/// The name to look for when somebody uses a nickname.
pub fn usual_name(asked: &str) -> Option<&'static str> {
    Some(match plain(asked).as_str() {
        "vscode" | "vs code" | "code" => "visual studio code",
        "vs" => "visual studio",
        "ppt" | "power point" | "powerpnt" => "powerpoint",
        "winword" | "ms word" => "word",
        "ms excel" => "excel",
        "olk" | "mail" => "outlook",
        "cmd" | "command line" => "command prompt",
        "powershell" | "power shell" => "windows powershell",
        "wt" | "windows terminal" | "console" => "terminal",
        "explorer" | "files" | "my computer" | "this pc" | "windows explorer" | "file manager" | "finder" => "file explorer",
        "calc" => "calculator",
        "store" | "app store" | "windows store" => "microsoft store",
        "msedge" | "edge" | "edge browser" => "microsoft edge",
        "chrome" | "chrome browser" => "google chrome",
        "snip" | "snipping" | "screenshot tool" => "snipping tool",
        "system settings" | "windows settings" | "preferences" | "pc settings" => "settings",
        "taskmgr" | "activity monitor" => "task manager",
        "mspaint" | "ms paint" => "paint",
        "teams" | "ms teams" => "microsoft teams",
        _ => return None,
    })
}

/// One entry of the list behind the Start menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub name: String,
    /// What Windows calls it, also for its windows.
    pub id: String,
    /// The file name of its program, lower case and without ".exe".
    pub program: Option<String>,
}

/// The installed programs. Making the list takes a moment, so it is kept for a while.
#[derive(Default)]
pub struct Apps(Mutex<Option<Listed>>);

#[derive(Clone)]
struct Listed {
    apps: Arc<Vec<App>>,
    made: Instant,
}

impl Apps {
    /// All of them, by the names of their icons.
    pub fn names(&self, stop: &Stop) -> Vec<String> {
        // Looking for none makes the list.
        _ = self.find("", stop);
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
        kept.map(|l| l.apps.iter().filter(|a| !plain(&a.name).contains("uninstall")).map(|a| a.name.clone()).collect()).unwrap_or_default()
    }

    pub fn find(&self, name: &str, stop: &Stop) -> Tried<App> {
        const FRESH: Duration = Duration::from_secs(600);
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(list) = kept.filter(|l| l.made.elapsed() < FRESH)
            && let Ok(app) = app_called(name, &list.apps)
        {
            return Ok(app);
        }
        // Perhaps it was installed a minute ago.
        let apps = for_shell(STARTING, stop, installed)?.and_then(Result::ok);
        let apps = Arc::new(apps.ok_or_else(|| Outcome::failed("Windows does not give the list of programs right now; try again"))?);
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Listed { apps: apps.clone(), made: Instant::now() });
        app_called(name, &apps).map_err(Outcome::failed)
    }
}

/// The program that was meant. The error is written for the model.
fn app_called(name: &str, apps: &[App]) -> Result<App, String> {
    let removes = |text: &str| plain(text).contains("uninstall");
    let usable: Vec<&App> = apps.iter().filter(|a| removes(name) || !removes(&a.name)).collect();
    let names: Vec<&str> = usable.iter().map(|a| a.name.as_str()).collect();
    let asked = without_exe(name);
    if let Some(app) = usable.iter().find(|a| a.program.as_ref().is_some_and(|p| *p == asked) && fit(&asked, &a.name) == 0) {
        // "devenv" is on no icon, but it is the program behind one.
        return Ok((*app).clone());
    }
    let mut several = Vec::new();
    for asked in [Some(asked.as_str()), usual_name(&asked)].into_iter().flatten() {
        match pick(asked, &names) {
            Found::One(n) => return Ok(usable[n].clone()),
            Found::Several(fits) => several = fits,
            Found::Nothing => {}
        }
    }
    if several.is_empty() {
        return Err(format!("there is no program called \"{name}\" in the Start menu"));
    }
    let list: Vec<String> = several.iter().take(8).map(|&n| format!("\"{}\"", names[n])).collect();
    Err(format!("several programs fit \"{name}\": {}; say the whole name", list.join(", ")))
}

fn without_exe(name: &str) -> String {
    let name = name.trim().to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

/// True if this window is one of that program. Without `app`, only names are left to
/// tell, and the title does not count: a web page about Word is not Word.
pub fn belongs_to(w: &WindowInfo, name: &str, app: Option<&App>) -> bool {
    const SURELY: u32 = 90;
    match app {
        Some(app) => app.program.as_ref().is_some_and(|p| *p == w.app) || id_of(w).is_some_and(|id| id.eq_ignore_ascii_case(&app.id)),
        None => fit(&without_exe(name), &w.app) >= SURELY,
    }
}

/// What Windows calls the program of a window. Programs may name their windows, and
/// Store apps carry the name in their process.
fn id_of(w: &WindowInfo) -> Option<String> {
    let store: windows_core::Result<IPropertyStore> = unsafe { SHGetPropertyStoreForWindow(hwnd(w.hwnd)) };
    let own = store.and_then(|s| unsafe { s.GetValue(&APP_ID) }).map(|v| v.to_string()).unwrap_or_default();
    if own.is_empty() { id_of_process(w.pid) } else { Some(own) }
}

fn id_of_process(pid: u32) -> Option<String> {
    let process = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut text = [0u16; 256];
    let mut length = text.len() as u32;
    unsafe { GetApplicationUserModelId(process.0, &mut length, Some(PWSTR(text.as_mut_ptr()))) }.ok().ok()?;
    // The length counts the zero at the end.
    let length = (length as usize).clamp(1, text.len()) - 1;
    Some(String::from_utf16_lossy(&text[..length]))
}

/// System.AppUserModel.ID
const APP_ID: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };
/// System.Link.TargetParsingPath
const TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };

/// Everything in the Start menu, Store apps included.
fn installed() -> windows_core::Result<Vec<App>> {
    const MOST: usize = 5000;
    let mut apps = Vec::new();
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
        let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        for _ in 0..MOST {
            let mut next = [None];
            let mut count = 0;
            let _ = list.Next(&mut next, Some(&mut count));
            let Some(item) = next[0].take() else { break };
            apps.extend(app_from(&item));
        }
    }
    Ok(apps)
}

fn app_from(item: &IShellItem) -> Option<App> {
    let item: IShellItem2 = item.cast().ok()?;
    let name = copied(unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?);
    let id = copied(unsafe { item.GetString(&APP_ID) }.ok()?);
    let target = unsafe { item.GetString(&TARGET) }.ok().map(copied);
    let file = target.map(|t| t.rsplit('\\').next().unwrap_or_default().to_lowercase());
    let program = file.and_then(|f| f.strip_suffix(".exe").map(str::to_owned));
    (!name.is_empty() && !id.is_empty()).then_some(App { name, id, program })
}

/// Copies a text that Windows made for us, and frees it.
fn copied(text: PWSTR) -> String {
    let copy = unsafe { text.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(text.0.cast())) };
    copy
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, program: &str) -> App {
        App { name: name.into(), id: format!("id of {name}"), program: (!program.is_empty()).then(|| program.into()) }
    }

    #[test]
    fn nicknames_are_known_in_any_spelling() {
        assert_eq!(usual_name(" VS-Code "), Some("visual studio code"));
        assert_eq!(usual_name("PPT"), Some("powerpoint"));
        assert_eq!(usual_name("blender"), None);
    }

    #[test]
    fn programs_are_found_by_any_of_their_names() {
        let apps = [
            app("Google Chrome", "chrome"),
            app("Visual Studio Code", "code"),
            app("Visual Studio 2026", "devenv"),
            app("Uninstall Google Chrome", "setup"),
            app("Calculator", ""),
        ];
        let named = |name: &str| app_called(name, &apps).map(|a| a.name);
        let wanted = [
            ("chrome", "Google Chrome"),
            ("vs code", "Visual Studio Code"),
            ("Code.exe", "Visual Studio Code"),
            ("devenv", "Visual Studio 2026"),
            ("calc", "Calculator"),
            ("uninstall chrome", "Uninstall Google Chrome"),
        ];
        for (asked, found) in wanted {
            assert_eq!(named(asked).as_deref(), Ok(found), "{asked}");
        }
        assert!(named("visual studio").is_err_and(|e| e.contains("Visual Studio 2026") && e.contains("Visual Studio Code")));
        assert!(named("blender").is_err_and(|e| e.contains("no program")));
    }

    #[test]
    fn a_page_about_a_program_is_not_the_program() {
        let window = |title: &str, app: &str| WindowInfo { title: title.into(), app: app.into(), ..WindowInfo::default() };
        assert!(!belongs_to(&window("Word of the day", "chrome"), "word", None));
        assert!(belongs_to(&window("Report", "winword"), "winword.exe", None));
        assert!(belongs_to(&window("x", "code"), "vs code", Some(&app("Visual Studio Code", "code"))));
        assert!(!belongs_to(&window("Calculator", "chrome"), "calculator", Some(&app("Calculator", ""))));
    }

    #[test]
    fn the_start_menu_can_be_listed() {
        // Reads the names, compares them and keeps nothing.
        let apps = for_shell(Duration::from_secs(20), &Stop::new(), installed).ok().flatten();
        let apps = apps.and_then(Result::ok).unwrap_or_default();
        assert!(apps.len() > 5 && apps.iter().all(|a| !a.id.is_empty()), "{} programs", apps.len());
        assert!(apps.iter().any(|a| a.program.is_some()), "programs know their files");
    }
}
