//! A browser inside Glider's own window. Windows 11 brings the engine; this starts it and gives it a place. It is a
//! child window, so mouse, keyboard and scrolling reach it without us.

mod raw;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use windows::Win32::Foundation::{HWND, RECT, S_OK};
use windows::Win32::System::Com::IStream;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
use windows::core::{HRESULT, HSTRING, Interface, PCWSTR, PWSTR, implement, s};

use raw::*;

/// What happened in the browser.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seen {
    /// It can be used now.
    Ready,
    /// The address, the title or the way back changed.
    Changed,
    Loaded,
    Failed,
}
type Tell = Arc<dyn Fn(Seen)>;

/// COM wants everything to be fit for all threads. The browser calls back only on the thread that opened it.
struct Here<T>(T);
unsafe impl<T> Send for Here<T> {}
unsafe impl<T> Sync for Here<T> {}

type Shared = Arc<Mutex<Option<Parts>>>;

struct Parts {
    controller: Controller,
    view: View,
}

/// Lives on the thread of the window. Everything is asynchronous: the window must hand out messages.
pub struct Browser {
    parts: Shared,
}

/// The engine in Windows, newest first.
fn engine() -> Result<PathBuf> {
    let programs = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
    let all = Path::new(&programs).join("Microsoft\\EdgeWebView\\Application");
    let number = |p: &Path| p.file_name()?.to_str()?.split('.').map(|n| n.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
    let mut found: Vec<PathBuf> = std::fs::read_dir(all)?.flatten().map(|e| e.path()).filter(|p| number(p).is_some()).collect();
    found.sort_by_key(|p| number(p));
    let kind = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    let file = |p: PathBuf| p.join("EBWebView").join(kind).join("EmbeddedBrowserWebView.dll");
    found.into_iter().rev().map(file).find(|p| p.exists()).context("this PC has no browser engine")
}

impl Browser {
    /// `data` holds cookies and sign-ins, apart from every other browser.
    pub fn open(parent: isize, data: &Path, tell: Tell) -> Result<Browser> {
        type Start = unsafe extern "system" fn(bool, i32, PCWSTR, *mut std::ffi::c_void, *mut std::ffi::c_void) -> HRESULT;
        std::fs::create_dir_all(data)?;
        // The engine only lives on a thread like this. Being one already is fine.
        // SAFETY: only says how this thread talks to others.
        unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) }.ok().context("this thread cannot hold a browser")?;
        let parts = Arc::new(Mutex::new(None));
        let start: Start = unsafe {
            let lib = LoadLibraryExW(&HSTRING::from(engine()?.as_os_str()), None, LOAD_WITH_ALTERED_SEARCH_PATH)?;
            std::mem::transmute(GetProcAddress(lib, s!("CreateWebViewEnvironmentWithOptionsInternal")).context("this browser engine is too new")?)
        };
        let done: EnvironmentDone = OnEnvironment(Here((HWND(parent as *mut _), parts.clone(), tell))).into();
        let code = unsafe { start(true, 0, PCWSTR(HSTRING::from(data.as_os_str()).as_ptr()), std::ptr::null_mut(), done.as_raw()) };
        code.ok().context("the browser engine does not start")?;
        Ok(Browser { parts })
    }

    fn with<R>(&self, f: impl FnOnce(&Parts) -> R) -> Option<R> {
        self.parts.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(f)
    }

    pub fn is_ready(&self) -> bool {
        self.with(|_| ()).is_some()
    }

    pub fn go(&self, to: &str) {
        self.with(|p| unsafe { p.view.Navigate(PCWSTR(HSTRING::from(to).as_ptr())) });
    }
    pub fn back(&self) {
        self.with(|p| unsafe { p.view.GoBack() });
    }
    pub fn forward(&self) {
        self.with(|p| unsafe { p.view.GoForward() });
    }
    pub fn again(&self) {
        self.with(|p| unsafe { p.view.Reload() });
    }

    /// Address and title.
    pub fn place(&self) -> (String, String) {
        let text = |f: &dyn Fn(*mut PWSTR) -> HRESULT| {
            let mut p = PWSTR::null();
            if f(&mut p).is_err() || p.is_null() {
                return String::new();
            }
            let s = unsafe { p.to_string() }.unwrap_or_default();
            unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _)) };
            s
        };
        self.with(|p| (text(&|o| unsafe { p.view.get_Source(o) }), text(&|o| unsafe { p.view.get_DocumentTitle(o) }))).unwrap_or_default()
    }

    /// Where it is, in pixels of the parent window, and how many pixels a unit has.
    pub fn put(&self, at: RECT, scale: f64) {
        self.with(|p| unsafe { p.controller.SetBoundsAndZoomFactor(at, scale) });
    }
    pub fn show(&self, yes: bool) {
        self.with(|p| unsafe { p.controller.put_IsVisible(yes.into()) });
    }
    pub fn focus(&self) {
        self.with(|p| unsafe { p.controller.MoveFocus(0) });
    }
    /// A PNG of what it shows.
    pub fn picture(&self, then: impl Fn(Result<Vec<u8>>) + 'static) -> Result<()> {
        let to = unsafe { CreateStreamOnHGlobal(Default::default(), true) }?;
        let done: PictureDone = OnPicture(Here((to.clone(), Box::new(then)))).into();
        self.with(|p| unsafe { p.view.CapturePreview(0, to.as_raw(), done.as_raw()) }).context("the browser is not ready")?.ok()?;
        Ok(())
    }

    /// Any command of the DevTools protocol: read the page, press, type. The answer is JSON.
    pub fn command(&self, name: &str, json: &str, then: impl Fn(Result<String>) + 'static) -> Result<()> {
        let done: AnswerDone = OnAnswer(Here(Box::new(then))).into();
        self.with(|p| unsafe { p.view.CallDevToolsProtocolMethod(PCWSTR(HSTRING::from(name).as_ptr()), PCWSTR(HSTRING::from(json).as_ptr()), done.as_raw()) }).context("the browser is not ready")?.ok()?;
        Ok(())
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.with(|p| unsafe { p.controller.Close() });
    }
}

#[implement(EnvironmentDone)]
struct OnEnvironment(Here<(HWND, Shared, Tell)>);
impl EnvironmentDone_Impl for OnEnvironment_Impl {
    unsafe fn Invoke(&self, _error: HRESULT, made: Hole) -> HRESULT {
        let (parent, parts, tell) = &self.0.0;
        let done: ControllerDone = OnController(Here((parts.clone(), tell.clone()))).into();
        if !unsafe { Environment::from_raw_borrowed(&made) }.is_some_and(|e| unsafe { e.CreateCoreWebView2Controller(*parent, done.as_raw()) }.is_ok()) {
            tell(Seen::Failed);
        }
        S_OK
    }
}

#[implement(ControllerDone)]
struct OnController(Here<(Shared, Tell)>);
impl OnController {
    fn take(&self, made: Option<&Controller>) -> Result<Parts> {
        let controller = made.context("no browser")?.clone();
        let mut view = None;
        unsafe {
            controller.get_CoreWebView2(&mut view).ok()?;
            let view: View = view.context("no page")?;
            let mut token = 0;
            let on = |seen: Seen| -> Event { OnEvent(Here((seen, self.0.0.1.clone()))).into() };
            view.add_SourceChanged(on(Seen::Changed).as_raw(), &mut token).ok()?;
            view.add_HistoryChanged(on(Seen::Changed).as_raw(), &mut token).ok()?;
            view.add_DocumentTitleChanged(on(Seen::Changed).as_raw(), &mut token).ok()?;
            view.add_NavigationCompleted(on(Seen::Loaded).as_raw(), &mut token).ok()?;
            Ok(Parts { controller, view })
        }
    }
}
impl ControllerDone_Impl for OnController_Impl {
    unsafe fn Invoke(&self, _error: HRESULT, made: Hole) -> HRESULT {
        let seen = match self.take(unsafe { Controller::from_raw_borrowed(&made) }) {
            Ok(parts) => {
                *self.0.0.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(parts);
                Seen::Ready
            }
            Err(_) => Seen::Failed,
        };
        (self.0.0.1)(seen);
        S_OK
    }
}

#[implement(Event)]
struct OnEvent(Here<(Seen, Tell)>);
impl Event_Impl for OnEvent_Impl {
    unsafe fn Invoke(&self, _: Hole, _: Hole) -> HRESULT {
        (self.0.0.1)(self.0.0.0);
        S_OK
    }
}

#[implement(PictureDone)]
struct OnPicture(Here<(IStream, Box<dyn Fn(Result<Vec<u8>>)>)>);
impl PictureDone_Impl for OnPicture_Impl {
    unsafe fn Invoke(&self, error: HRESULT) -> HRESULT {
        let read = || -> Result<Vec<u8>> {
            error.ok()?;
            let (mut all, mut some) = (Vec::new(), vec![0u8; 65536]);
            unsafe { self.0.0.0.Seek(0, windows::Win32::System::Com::STREAM_SEEK_SET, None) }?;
            loop {
                let mut n = 0;
                unsafe { self.0.0.0.Read(some.as_mut_ptr().cast(), some.len() as u32, Some(&mut n)) }.ok()?;
                if n == 0 {
                    return Ok(all);
                }
                all.extend(&some[..n as usize]);
            }
        };
        (self.0.0.1)(read());
        S_OK
    }
}

#[implement(AnswerDone)]
struct OnAnswer(Here<Box<dyn Fn(Result<String>)>>);
impl AnswerDone_Impl for OnAnswer_Impl {
    unsafe fn Invoke(&self, error: HRESULT, json: PCWSTR) -> HRESULT {
        let text = if json.is_null() { String::new() } else { unsafe { json.to_string() }.unwrap_or_default() };
        (self.0.0)(if error.is_ok() { Ok(text) } else { Err(anyhow::anyhow!("{error:?} {text}")) });
        S_OK
    }
}
