//! A stream that Windows' recogniser reads while we are still filling it.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use windows::Win32::Foundation::{E_NOTIMPL, S_OK};
use windows::Win32::System::Com::{
    ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC, STREAM_SEEK, STREAM_SEEK_CUR,
    STREAM_SEEK_SET,
};
use windows::core::{HRESULT, Ref, Result, implement};

/// A very soft hiss, 1 of 32768. Perfect silence does not exist in a room and confuses a recogniser.
const HISS: [u8; 8] = [1, 0, 0, 0, 255, 255, 0, 0];

#[derive(Default)]
struct Inside {
    bytes: VecDeque<u8>,
    read: u64,
    /// All bytes that ever went in.
    written: u64,
    closed: bool,
    /// Give quiet instead of waiting. See `Pipe::flow`.
    flow: bool,
}

/// The writing end. Clones share one stream.
#[derive(Clone, Default)]
pub(crate) struct Pipe(Arc<(Mutex<Inside>, Condvar)>);

impl Pipe {
    fn lock(&self) -> MutexGuard<'_, Inside> {
        self.0.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn write(&self, sound: &[i16]) {
        let mut inside = self.lock();
        inside.bytes.extend(sound.iter().flat_map(|s| s.to_le_bytes()));
        inside.written += sound.len() as u64 * 2;
        drop(inside);
        self.0.1.notify_all();
    }

    /// Quiet after speech, so the recogniser knows that a sentence is over without waiting for real time.
    pub fn write_quiet(&self, seconds: f32) {
        let bytes = (seconds * 4_000.0) as usize * 8;
        let mut inside = self.lock();
        inside.bytes.extend(HISS.iter().cycle().take(bytes));
        inside.written += bytes as u64;
        drop(inside);
        self.0.1.notify_all();
    }

    /// The place in the stream after everything written so far.
    pub fn end(&self) -> u64 {
        self.lock().written
    }

    /// While this is on, the reader never waits. Windows' recogniser cannot change its word list while it
    /// waits for sound, so it gets quiet for that moment.
    pub fn flow(&self, on: bool) {
        self.lock().flow = on;
        self.0.1.notify_all();
    }

    /// Ends at once and throws away what was not read yet.
    pub fn cut(&self) {
        let mut inside = self.lock();
        inside.bytes.clear();
        inside.closed = true;
        drop(inside);
        self.0.1.notify_all();
    }

    pub fn reader(&self) -> IStream {
        Reader(self.clone()).into()
    }
}

#[implement(IStream)]
struct Reader(Pipe);

impl ISequentialStream_Impl for Reader_Impl {
    /// Waits until all the wanted bytes are there. Fewer bytes would mean the end of the stream.
    fn Read(&self, to: *mut c_void, wanted: u32, got: *mut u32) -> HRESULT {
        let wanted = wanted as usize;
        let mut inside = self.0.lock();
        while inside.bytes.len() < wanted && !inside.closed {
            if inside.flow {
                let missing = wanted - inside.bytes.len();
                inside.bytes.extend(HISS.iter().cycle().take(missing));
                inside.written += missing as u64;
                break;
            }
            inside = self.0.0.1.wait(inside).unwrap_or_else(|e| e.into_inner());
        }
        let n = wanted.min(inside.bytes.len());
        for (i, b) in inside.bytes.drain(..n).enumerate() {
            // SAFETY: Windows gives room for `wanted` bytes, and i < n <= wanted.
            unsafe { to.cast::<u8>().add(i).write(b) };
        }
        inside.read += n as u64;
        if !got.is_null() {
            // SAFETY: checked for null, and Windows owns the place.
            unsafe { got.write(n as u32) };
        }
        S_OK
    }

    fn Write(&self, _: *const c_void, _: u32, _: *mut u32) -> HRESULT {
        E_NOTIMPL
    }
}

impl IStream_Impl for Reader_Impl {
    /// Only answers "where are we". Sound that was read is gone, so nobody can go back.
    fn Seek(&self, by: i64, from: STREAM_SEEK, now: *mut u64) -> Result<()> {
        let at = self.0.lock().read;
        let same = (from == STREAM_SEEK_CUR && by == 0) || (from == STREAM_SEEK_SET && by == at as i64);
        if !same {
            return Err(E_NOTIMPL.into());
        }
        if !now.is_null() {
            // SAFETY: checked for null, and Windows owns the place.
            unsafe { now.write(at) };
        }
        Ok(())
    }
    fn SetSize(&self, _: u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Commit(&self, _: &STGC) -> Result<()> {
        Ok(())
    }
    fn Revert(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Stat(&self, _: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Clone(&self) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}
