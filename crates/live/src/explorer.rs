//! Windows' own window for choosing files, because everybody knows where things are in it.

use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

/// Any kind of file, as many as wanted, or one folder. Waits for the user, so never on the thread that draws.
pub fn pick(folder: bool) -> Vec<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let picked = show(folder).unwrap_or_default();
        CoUninitialize();
        picked
    }
}

unsafe fn show(folder: bool) -> windows::core::Result<Vec<String>> {
    unsafe {
        let window: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let kind = if folder { FOS_PICKFOLDERS } else { FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST };
        window.SetOptions(window.GetOptions()? | kind | FOS_FORCEFILESYSTEM)?;
        // An error here is the user who pressed Cancel.
        window.Show(None)?;
        let all = window.GetResults()?;
        let mut out = Vec::new();
        for n in 0..all.GetCount()? {
            let name = all.GetItemAt(n)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            out.push(name.to_string().unwrap_or_default());
            CoTaskMemFree(Some(name.0 as *const _));
        }
        Ok(out)
    }
}
