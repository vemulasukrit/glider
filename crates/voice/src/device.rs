//! The real microphone and speakers, through Windows' own sound system (WASAPI, shared mode).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, GetCurrentProcessId, WaitForSingleObject,
};
use windows::core::{Interface, PWSTR, w};

use crate::{Frame, Source};

const RATE: u32 = 48_000;
/// Windows counts time in steps of 100 ns.
const SECOND: i64 = 10_000_000;
const FRAME_TIME: i64 = SECOND / 100;
/// If this thread is held up, Windows keeps so much sound for us.
const KEEP: i64 = 2 * SECOND;
/// What the PC plays needs at least so long to come out of the speaker and into the microphone.
const PLAY_DELAY: i64 = SECOND / 100;
/// A living microphone always hisses a little. So many frames of nothing at all: its own switch is off.
const DEAD: u32 = 600;

/// 48 kHz, 16 bits, one channel. Windows converts from whatever the device uses.
const FORMAT: WAVEFORMATEX = WAVEFORMATEX {
    wFormatTag: WAVE_FORMAT_PCM as u16,
    nChannels: 1,
    nSamplesPerSec: RATE,
    nAvgBytesPerSec: RATE * 2,
    nBlockAlign: 2,
    wBitsPerSample: 16,
    cbSize: 0,
};
const CONVERT: u32 = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | AUDCLNT_STREAMFLAGS_NOPERSIST;

pub(crate) fn start_com() {
    // Fails only when this thread already has COM in another form. That one works too.
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
}

/// An event that Windows signals when there is sound to fetch or to bring.
struct Bell(HANDLE);

impl Bell {
    fn new() -> Result<Bell> {
        Ok(Bell(unsafe { CreateEventW(None, false, false, None)? }))
    }
    fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        unsafe { _ = CloseHandle(self.0) };
    }
}

/// Asks Windows to run this thread on time, for as long as this lives.
pub(crate) struct OnTime(HANDLE);

impl OnTime {
    pub fn new() -> Option<OnTime> {
        let mut index = 0;
        unsafe { AvSetMmThreadCharacteristicsW(w!("Audio"), &mut index).ok().map(OnTime) }
    }
}

impl Drop for OnTime {
    fn drop(&mut self) {
        unsafe { _ = AvRevertMmThreadCharacteristics(self.0) };
    }
}

fn devices() -> Result<IMMDeviceEnumerator> {
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
}

fn name(device: &IMMDevice) -> String {
    unsafe {
        let Ok(id) = device.GetId() else { return String::new() };
        take_text(id)
    }
}

/// Copies a text that Windows made and gives its memory back.
unsafe fn take_text(text: PWSTR) -> String {
    unsafe {
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as _));
        copy
    }
}

/// `role` is the plain default device, never the "communications" one: opening that would make Windows
/// turn down the user's music for as long as Glider listens.
fn default_device(all: &IMMDeviceEnumerator, flow: EDataFlow) -> windows::core::Result<IMMDevice> {
    unsafe { all.GetDefaultAudioEndpoint(flow, eConsole) }
}

fn client(device: &IMMDevice) -> Result<IAudioClient2> {
    let client: IAudioClient2 = unsafe { device.Activate(CLSCTX_ALL, None)? };
    let speech = AudioClientProperties {
        cbSize: size_of::<AudioClientProperties>() as u32,
        eCategory: AudioCategory_Speech,
        ..Default::default()
    };
    // Asks for the driver's own treatment for speech. A driver without one says no, and that is fine.
    unsafe { _ = client.SetClientProperties(&speech) };
    Ok(client)
}

/// One stream that records.
struct Capture {
    client: IAudioClient2,
    sound: IAudioCaptureClient,
    /// Recorded and not used yet.
    ready: VecDeque<i16>,
    /// The time of the first sample in `ready`.
    from: i64,
}

fn length(samples: usize) -> i64 {
    samples as i64 * SECOND / i64::from(RATE)
}

impl Capture {
    fn new(device: &IMMDevice, flags: u32, bell: Option<&Bell>) -> Result<Capture> {
        let client = client(device)?;
        unsafe {
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, CONVERT | flags, KEEP, 0, &FORMAT, None)?;
            if let Some(b) = bell {
                client.SetEventHandle(b.0)?;
            }
            let sound = client.GetService()?;
            client.Start()?;
            Ok(Capture { client, sound, ready: VecDeque::with_capacity(RATE as usize * 3), from: 0 })
        }
    }

    /// Fetches everything Windows has. True = there was something.
    fn fetch(&mut self) -> Result<bool> {
        let mut any = false;
        unsafe {
            while self.sound.GetNextPacketSize()? > 0 {
                let (mut data, mut count, mut flags, mut time) = (std::ptr::null_mut(), 0, 0, 0u64);
                self.sound.GetBuffer(&mut data, &mut count, &mut flags, None, Some(&mut time))?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                let bad_time = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0;
                self.fill_gap(time as i64, bad_time);
                if silent {
                    self.ready.extend(std::iter::repeat_n(0, count as usize));
                } else {
                    self.ready.extend(std::slice::from_raw_parts(data.cast::<i16>(), count as usize));
                }
                self.sound.ReleaseBuffer(count)?;
                any = true;
            }
        }
        Ok(any)
    }

    /// While nothing plays, Windows sends nothing at all. The missing time becomes silence, so that both
    /// streams keep the same clock.
    fn fill_gap(&mut self, time: i64, bad_time: bool) {
        if bad_time {
            return;
        }
        let gap = time - (self.from + length(self.ready.len()));
        if self.ready.is_empty() || gap.abs() > SECOND {
            self.ready.clear();
            self.from = time;
        } else if gap > SECOND / 200 {
            let missing = (gap * i64::from(RATE) / SECOND) as usize;
            self.ready.extend(std::iter::repeat_n(0, missing));
        }
    }

    /// The next 10 ms and its time.
    fn take(&mut self) -> Option<(Frame, i64)> {
        if self.ready.len() < 480 {
            return None;
        }
        let mut frame = [0; 480];
        for (to, s) in frame.iter_mut().zip(self.ready.drain(..480)) {
            *to = s;
        }
        let at = self.from;
        self.from += FRAME_TIME;
        Some((frame, at))
    }

    /// The 10 ms that begin at this time. What is missing is silence.
    fn take_at(&mut self, at: i64) -> Frame {
        let mut frame = [0; 480];
        let old = ((at - self.from) * i64::from(RATE) / SECOND).clamp(0, self.ready.len() as i64) as usize;
        self.ready.drain(..old);
        self.from += length(old);
        let late = ((self.from - at) * i64::from(RATE) / SECOND).clamp(0, 480) as usize;
        let have = self.ready.len().min(480 - late);
        for (to, s) in frame[late..].iter_mut().zip(self.ready.drain(..have)) {
            *to = s;
        }
        self.from += length(have);
        frame
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe { _ = self.client.Stop() };
    }
}

/// The default microphone together with what the PC plays. Ends when the default device changes, so the
/// caller opens the new one.
pub(crate) struct Microphone {
    all: IMMDeviceEnumerator,
    mic: Capture,
    mic_name: String,
    speakers: Option<Capture>,
    speakers_name: String,
    sessions: Option<IAudioSessionManager2>,
    volume: Option<IAudioEndpointVolume>,
    is_muted: bool,
    nothing: u32,
    bell: Bell,
    looked: Instant,
    shared: bool,
    _on_time: Option<OnTime>,
}

// SAFETY: it is made, used and dropped on the one thread that listens. All its parts are free-threaded.
unsafe impl Send for Microphone {}

impl Microphone {
    pub fn open() -> Result<Microphone> {
        start_com();
        let all = devices()?;
        let device = default_device(&all, eCapture).context("There is no microphone")?;
        let bell = Bell::new()?;
        let mic = Capture::new(&device, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, Some(&bell))
            .context("The microphone cannot be opened. Look in Windows Settings, Privacy, Microphone")?;
        // Without speakers there is no echo, so this may fail.
        let output = default_device(&all, eRender).ok();
        let speakers = output.as_ref().and_then(|d| Capture::new(d, AUDCLNT_STREAMFLAGS_LOOPBACK, None).ok());
        let sessions = unsafe { device.Activate(CLSCTX_ALL, None).ok() };
        let mut m = Microphone {
            mic_name: name(&device),
            speakers_name: output.as_ref().map(name).unwrap_or_default(),
            all,
            mic,
            speakers,
            sessions,
            is_muted: false,
            volume: unsafe { device.Activate(CLSCTX_ALL, None).ok() },
            nothing: 0,
            bell,
            looked: Instant::now(),
            shared: false,
            _on_time: OnTime::new(),
        };
        m.shared = m.someone_else_records();
        m.is_muted = m.muted();
        Ok(m)
    }

    fn muted(&self) -> bool {
        self.volume.as_ref().is_some_and(|v| unsafe { v.GetMute().is_ok_and(|m| m.as_bool()) })
    }

    fn same_devices(&self) -> bool {
        let now = |flow| default_device(&self.all, flow).map(|d| name(&d)).unwrap_or_default();
        now(eCapture) == self.mic_name && now(eRender) == self.speakers_name
    }

    fn someone_else_records(&self) -> bool {
        let Some(sessions) = &self.sessions else { return false };
        let me = unsafe { GetCurrentProcessId() };
        let count = || -> windows::core::Result<usize> {
            unsafe {
                let list = sessions.GetSessionEnumerator()?;
                let mut others = 0;
                for i in 0..list.GetCount()? {
                    let one = list.GetSession(i)?;
                    let active = one.GetState()? == AudioSessionStateActive;
                    // Claude's ear records as well, but it is our own.
                    others += usize::from(active && !is_ours(one.cast::<IAudioSessionControl2>()?.GetProcessId()?, me));
                }
                Ok(others)
            }
        };
        count().is_ok_and(|n| n > 0)
    }

    fn step(&mut self) -> Result<(Frame, Frame)> {
        if self.looked.elapsed() > Duration::from_secs(2) {
            self.looked = Instant::now();
            if !self.same_devices() {
                bail!("another device is the default now");
            }
            self.shared = self.someone_else_records();
            self.is_muted = self.muted();
        }
        let since = Instant::now();
        loop {
            if let Some((frame, at)) = self.mic.take() {
                let pc = match &mut self.speakers {
                    Some(s) => {
                        // A lost loudspeaker is no reason to stop listening. The next look notices it.
                        _ = s.fetch();
                        s.take_at(at - PLAY_DELAY)
                    }
                    None => [0; 480],
                };
                self.nothing = if frame.iter().all(|s| *s == 0) { self.nothing.saturating_add(1) } else { 0 };
                return Ok((frame, pc));
            }
            if !self.mic.fetch()? {
                self.bell.wait(100);
            }
            if since.elapsed() > Duration::from_secs(3) {
                bail!("the microphone gives nothing");
            }
        }
    }
}

/// One line of Windows' list of processes. Only for this the library would have to be built with another part.
#[repr(C)]
struct Entry {
    size: u32,
    usage: u32,
    id: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    file: [u16; 260],
}

windows::core::link!("kernel32.dll" "system" fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> HANDLE);
windows::core::link!("kernel32.dll" "system" fn Process32FirstW(list: HANDLE, entry: *mut Entry) -> i32);
windows::core::link!("kernel32.dll" "system" fn Process32NextW(list: HANDLE, entry: *mut Entry) -> i32);

/// This process, or one that it has started, or one that those have started.
fn is_ours(process: u32, me: u32) -> bool {
    const PROCESSES: u32 = 2;
    const DEEP: usize = 5;
    if process == me {
        return true;
    }
    let mut parents = std::collections::HashMap::new();
    // SAFETY: the entry says its own size, and the list is closed at the end.
    unsafe {
        let list = CreateToolhelp32Snapshot(PROCESSES, 0);
        if list.is_invalid() {
            return false;
        }
        let mut entry: Entry = std::mem::zeroed();
        entry.size = size_of::<Entry>() as u32;
        let mut more = Process32FirstW(list, &mut entry);
        while more != 0 {
            parents.insert(entry.id, entry.parent);
            more = Process32NextW(list, &mut entry);
        }
        let _ = CloseHandle(list);
    }
    std::iter::successors(Some(process), |p| parents.get(p).copied()).skip(1).take(DEEP).any(|p| p == me)
}

impl Source for Microphone {
    fn next(&mut self) -> Option<(Frame, Frame)> {
        self.step().ok()
    }
    fn shared(&self) -> bool {
        self.shared
    }
    fn trouble(&self) -> Option<&'static str> {
        if self.is_muted {
            Some("Your microphone is muted in Windows")
        } else if self.nothing >= DEAD {
            Some("No sound comes from your microphone. Is its mute button on?")
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_program_that_we_started_is_ours() {
        let me = std::process::id();
        let mut child = std::process::Command::new("ping").args(["-n", "4", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert!(super::is_ours(child.id(), me) && super::is_ours(me, me));
        assert!(!super::is_ours(me, child.id()));
        let _ = child.kill();
        let _ = child.wait();
    }
}
