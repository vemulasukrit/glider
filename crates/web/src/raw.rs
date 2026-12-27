//! The parts of WebView2 that Glider uses, written down by hand: the browser engine is part of Windows 11, so nothing
//! has to be downloaded or shipped. The order of the methods is what counts. Unused ones only hold their place.

#![allow(non_snake_case, clippy::missing_safety_doc, clippy::too_many_arguments)]

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, RECT};
use windows::core::{BOOL, HRESULT, IUnknown, PCWSTR, PWSTR, interface};

/// Interfaces are handed over as bare pointers: a reference to one would be a pointer to a pointer.
pub type Hole = *mut c_void;

#[interface("4e8a3389-c9d8-4bd2-b6b5-124fee6cc14d")]
pub unsafe trait EnvironmentDone: IUnknown {
    pub fn Invoke(&self, error: HRESULT, made: Hole) -> HRESULT;
}

#[interface("6c4819f3-c9b7-4260-8127-c9f5bde7f68c")]
pub unsafe trait ControllerDone: IUnknown {
    pub fn Invoke(&self, error: HRESULT, made: Hole) -> HRESULT;
}

#[interface("b96d755e-0319-4e92-a296-23436f46a1fc")]
pub unsafe trait Environment: IUnknown {
    pub fn CreateCoreWebView2Controller(&self, parent: HWND, done: Hole) -> HRESULT;
    pub fn CreateWebResourceResponse(&self, a: Hole, b: i32, c: PCWSTR, d: PCWSTR, e: Hole) -> HRESULT;
    pub fn get_BrowserVersionString(&self, out: *mut PWSTR) -> HRESULT;
    pub fn add_NewBrowserVersionAvailable(&self, a: Hole, b: Hole) -> HRESULT;
    pub fn remove_NewBrowserVersionAvailable(&self, a: i64) -> HRESULT;
}

#[interface("4d00c0d1-9434-4eb6-8078-8697a560334f")]
pub unsafe trait Controller: IUnknown {
    pub fn get_IsVisible(&self, out: *mut BOOL) -> HRESULT;
    pub fn put_IsVisible(&self, yes: BOOL) -> HRESULT;
    pub fn get_Bounds(&self, out: *mut RECT) -> HRESULT;
    pub fn put_Bounds(&self, to: RECT) -> HRESULT;
    pub fn get_ZoomFactor(&self, out: *mut f64) -> HRESULT;
    pub fn put_ZoomFactor(&self, to: f64) -> HRESULT;
    pub fn add_ZoomFactorChanged(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_ZoomFactorChanged(&self, a: i64) -> HRESULT;
    pub fn SetBoundsAndZoomFactor(&self, to: RECT, zoom: f64) -> HRESULT;
    pub fn MoveFocus(&self, why: i32) -> HRESULT;
    pub fn add_MoveFocusRequested(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_MoveFocusRequested(&self, a: i64) -> HRESULT;
    pub fn add_GotFocus(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_GotFocus(&self, a: i64) -> HRESULT;
    pub fn add_LostFocus(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_LostFocus(&self, a: i64) -> HRESULT;
    pub fn add_AcceleratorKeyPressed(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_AcceleratorKeyPressed(&self, a: i64) -> HRESULT;
    pub fn get_ParentWindow(&self, out: *mut HWND) -> HRESULT;
    pub fn put_ParentWindow(&self, to: HWND) -> HRESULT;
    pub fn NotifyParentWindowPositionChanged(&self) -> HRESULT;
    pub fn Close(&self) -> HRESULT;
    pub fn get_CoreWebView2(&self, out: *mut Option<View>) -> HRESULT;
}

/// Every event handler looks like this: who sent it, and what it is about.
#[interface("00000000-0000-0000-c000-000000000046")]
pub unsafe trait Event: IUnknown {
    pub fn Invoke(&self, sender: Hole, about: Hole) -> HRESULT;
}

#[interface("697e05e9-3d8f-45fa-96f4-8ffe1ededaf5")]
pub unsafe trait PictureDone: IUnknown {
    pub fn Invoke(&self, error: HRESULT) -> HRESULT;
}

#[interface("5c4889f0-5ef6-4c5a-952c-d8f1b92d0574")]
pub unsafe trait AnswerDone: IUnknown {
    pub fn Invoke(&self, error: HRESULT, json: PCWSTR) -> HRESULT;
}

#[interface("76eceacb-0462-4d94-ac83-423a6793775e")]
pub unsafe trait View: IUnknown {
    pub fn get_Settings(&self, out: *mut Option<IUnknown>) -> HRESULT;
    pub fn get_Source(&self, out: *mut PWSTR) -> HRESULT;
    pub fn Navigate(&self, to: PCWSTR) -> HRESULT;
    pub fn NavigateToString(&self, html: PCWSTR) -> HRESULT;
    pub fn add_NavigationStarting(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_NavigationStarting(&self, a: i64) -> HRESULT;
    pub fn add_ContentLoading(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_ContentLoading(&self, a: i64) -> HRESULT;
    pub fn add_SourceChanged(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_SourceChanged(&self, a: i64) -> HRESULT;
    pub fn add_HistoryChanged(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_HistoryChanged(&self, a: i64) -> HRESULT;
    pub fn add_NavigationCompleted(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_NavigationCompleted(&self, a: i64) -> HRESULT;
    pub fn add_FrameNavigationStarting(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_FrameNavigationStarting(&self, a: i64) -> HRESULT;
    pub fn add_FrameNavigationCompleted(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_FrameNavigationCompleted(&self, a: i64) -> HRESULT;
    pub fn add_ScriptDialogOpening(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_ScriptDialogOpening(&self, a: i64) -> HRESULT;
    pub fn add_PermissionRequested(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_PermissionRequested(&self, a: i64) -> HRESULT;
    pub fn add_ProcessFailed(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_ProcessFailed(&self, a: i64) -> HRESULT;
    pub fn AddScriptToExecuteOnDocumentCreated(&self, a: PCWSTR, b: Hole) -> HRESULT;
    pub fn RemoveScriptToExecuteOnDocumentCreated(&self, a: PCWSTR) -> HRESULT;
    pub fn ExecuteScript(&self, code: PCWSTR, b: Hole) -> HRESULT;
    pub fn CapturePreview(&self, kind: i32, to: Hole, done: Hole) -> HRESULT;
    pub fn Reload(&self) -> HRESULT;
    pub fn PostWebMessageAsJson(&self, a: PCWSTR) -> HRESULT;
    pub fn PostWebMessageAsString(&self, a: PCWSTR) -> HRESULT;
    pub fn add_WebMessageReceived(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_WebMessageReceived(&self, a: i64) -> HRESULT;
    pub fn CallDevToolsProtocolMethod(&self, name: PCWSTR, json: PCWSTR, done: Hole) -> HRESULT;
    pub fn get_BrowserProcessId(&self, out: *mut u32) -> HRESULT;
    pub fn get_CanGoBack(&self, out: *mut BOOL) -> HRESULT;
    pub fn get_CanGoForward(&self, out: *mut BOOL) -> HRESULT;
    pub fn GoBack(&self) -> HRESULT;
    pub fn GoForward(&self) -> HRESULT;
    pub fn GetDevToolsProtocolEventReceiver(&self, a: PCWSTR, b: Hole) -> HRESULT;
    pub fn Stop(&self) -> HRESULT;
    pub fn add_NewWindowRequested(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_NewWindowRequested(&self, a: i64) -> HRESULT;
    pub fn add_DocumentTitleChanged(&self, a: Hole, b: *mut i64) -> HRESULT;
    pub fn remove_DocumentTitleChanged(&self, a: i64) -> HRESULT;
    pub fn get_DocumentTitle(&self, out: *mut PWSTR) -> HRESULT;
}
