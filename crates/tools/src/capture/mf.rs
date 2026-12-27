//! Windows' own film machine. It is asked for by name when it is needed: some editions of Windows come without it, and
//! Glider has to start there as well.

use std::ffi::c_void;

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{HRESULT, Interface, PCSTR, PCWSTR, Result, s, w};

use crate::win::Com;

type Out = *mut *mut c_void;

/// While this lives, films can be read and written on this thread.
pub struct Films {
    _com: Com,
}

fn find(library: PCWSTR, name: PCSTR) -> Result<unsafe extern "system" fn() -> isize> {
    // SAFETY: both names are constants, and only the folder of Windows is searched. The library stays loaded.
    unsafe {
        let library = LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        GetProcAddress(library, name).ok_or_else(windows::core::Error::from_thread)
    }
}

/// Calls a function that makes something. `$kind` is its true shape in the documentation of Windows.
macro_rules! make {
    ($library:expr, $name:expr, fn($($kind:ty),*), $($value:expr),*) => {{
        let f = find($library, $name)?;
        let mut out: *mut c_void = std::ptr::null_mut();
        // SAFETY: the shape is the one from the headers, and `out` lives until the call is over.
        unsafe {
            let f: unsafe extern "system" fn($($kind,)* Out) -> HRESULT = std::mem::transmute(f);
            f($($value,)* &mut out).ok()?;
            Interface::from_raw(out)
        }
    }};
}

impl Films {
    pub fn start() -> Result<Films> {
        let _com = Com::free_threaded();
        let f = find(w!("mfplat.dll"), s!("MFStartup"))?;
        // SAFETY: the shape from the headers.
        unsafe {
            let f: unsafe extern "system" fn(u32, u32) -> HRESULT = std::mem::transmute(f);
            f(MF_VERSION, MFSTARTUP_LITE).ok()?;
        }
        Ok(Films { _com })
    }

    pub fn kind(&self) -> Result<IMFMediaType> {
        Ok(make!(w!("mfplat.dll"), s!("MFCreateMediaType"), fn(),))
    }
    pub fn sample(&self) -> Result<IMFSample> {
        Ok(make!(w!("mfplat.dll"), s!("MFCreateSample"), fn(),))
    }
    pub fn memory(&self, bytes: u32) -> Result<IMFMediaBuffer> {
        Ok(make!(w!("mfplat.dll"), s!("MFCreateMemoryBuffer"), fn(u32), bytes))
    }
    pub fn notes(&self) -> Result<IMFAttributes> {
        let f = find(w!("mfplat.dll"), s!("MFCreateAttributes"))?;
        let mut out: *mut c_void = std::ptr::null_mut();
        // SAFETY: the shape from the headers. Here the result comes first.
        unsafe {
            let f: unsafe extern "system" fn(Out, u32) -> HRESULT = std::mem::transmute(f);
            f(&mut out, 4).ok()?;
            Ok(Interface::from_raw(out))
        }
    }
    pub fn writer(&self, file: &[u16]) -> Result<IMFSinkWriter> {
        let nothing = std::ptr::null_mut();
        Ok(make!(w!("mfreadwrite.dll"), s!("MFCreateSinkWriterFromURL"), fn(*const u16, *mut c_void, *mut c_void), file.as_ptr(), nothing, nothing))
    }
    #[cfg(test)]
    pub fn reader(&self, file: &[u16]) -> Result<IMFSourceReader> {
        Ok(make!(w!("mfreadwrite.dll"), s!("MFCreateSourceReaderFromURL"), fn(*const u16, *mut c_void), file.as_ptr(), std::ptr::null_mut()))
    }
    pub fn reader_of(&self, source: &IMFMediaSource, how: &IMFAttributes) -> Result<IMFSourceReader> {
        Ok(make!(w!("mfreadwrite.dll"), s!("MFCreateSourceReaderFromMediaSource"), fn(*mut c_void, *mut c_void), source.as_raw(), how.as_raw()))
    }

    /// The cameras of this PC, the first one first.
    pub fn cameras(&self) -> Result<Vec<IMFActivate>> {
        let how = self.notes()?;
        let f = find(w!("mf.dll"), s!("MFEnumDeviceSources"))?;
        let (mut list, mut count): (*mut Option<IMFActivate>, u32) = (std::ptr::null_mut(), 0);
        // SAFETY: the shape from the headers. The list is ours: every entry is taken out, then its memory is freed.
        unsafe {
            how.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
            let f: unsafe extern "system" fn(*mut c_void, *mut *mut Option<IMFActivate>, *mut u32) -> HRESULT = std::mem::transmute(f);
            f(how.as_raw(), &mut list, &mut count).ok()?;
            let all = (0..count as usize).filter_map(|n| (*list.add(n)).take()).collect();
            windows::Win32::System::Com::CoTaskMemFree(Some(list.cast()));
            Ok(all)
        }
    }
}

/// Two numbers in one, the way sizes and speeds are written down here.
pub fn pair(a: u32, b: u32) -> u64 {
    u64::from(a) << 32 | u64::from(b)
}
