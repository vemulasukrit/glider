//! Music and videos, whichever program plays them.

use std::fmt;
use std::time::{Duration, Instant};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Sessions,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE,
    VK_MEDIA_PREV_TRACK,
};
use windows::core::HSTRING;

use crate::Answer;
use crate::win::Com;

/// Marks input that comes from Glider, so that its own helpers do not take it for the
/// user's. The same number is used in every part of Glider.
const OUR_TAG: usize = 0x676C_6964;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
}

/// What is playing, or paused.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    title: String,
    artist: String,
    app: String,
    is_playing: bool,
}

impl fmt::Display for Track {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: ", if self.is_playing { "Playing" } else { "Paused" })?;
        f.write_str(if self.title.is_empty() { "something without a name" } else { &self.title })?;
        if !self.artist.is_empty() {
            write!(f, " – {}", self.artist)?;
        }
        if self.app.is_empty() { Ok(()) } else { write!(f, " ({})", self.app) }
    }
}

pub fn playing() -> Option<Track> {
    let _com = Com::free_threaded();
    track(&session()?)
}

/// Asks the program that plays. If none is known, presses the media key instead, the
/// way a keyboard with such keys would.
pub fn press(what: Press) -> Answer {
    let _com = Com::free_threaded();
    let Some(session) = session() else { return press_key(what) };
    let before = track(&session);
    let done = match what {
        Press::Play => session.TryPlayAsync(),
        Press::Pause => session.TryPauseAsync(),
        Press::Toggle => session.TryTogglePlayPauseAsync(),
        Press::Next => session.TrySkipNextAsync(),
        Press::Previous => session.TrySkipPreviousAsync(),
    };
    if !done.and_then(|answer| answer.join()).unwrap_or(false) {
        return press_key(what);
    }
    // The program needs a moment to say what it plays now.
    let until = Instant::now() + Duration::from_millis(1500);
    loop {
        let now = track(&session);
        let is_done = match what {
            Press::Play => now.as_ref().is_some_and(|t| t.is_playing),
            Press::Pause => now.as_ref().is_some_and(|t| !t.is_playing),
            _ => now != before,
        };
        if is_done || Instant::now() > until {
            return Ok(now.map_or("Done.".into(), |track| format!("{track}.")));
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

/// The program that Windows would control with the media keys.
fn session() -> Option<Session> {
    Sessions::RequestAsync().ok()?.join().ok()?.GetCurrentSession().ok()
}

fn track(session: &Session) -> Option<Track> {
    let state = session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()?;
    if state == Status::Closed || state == Status::Stopped {
        return None;
    }
    let about = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let text = |found: windows::core::Result<HSTRING>| found.map(|t| t.to_string_lossy()).unwrap_or_default();
    Some(Track {
        title: text(about.Title()),
        artist: text(about.Artist()),
        app: app_name(&text(session.SourceAppUserModelId())),
        is_playing: state == Status::Playing,
    })
}

/// "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify" and "Spotify.exe" are both Spotify.
fn app_name(id: &str) -> String {
    let name = id.rsplit('!').next().unwrap_or(id);
    let name = name.strip_suffix(".exe").unwrap_or(name);
    let name = name.rsplit(['.', '\\']).next().unwrap_or(name);
    // Firefox only gives a long number.
    let is_number = name.len() >= 12 && name.chars().all(|c| c.is_ascii_hexdigit());
    if is_number { String::new() } else { name.to_string() }
}

fn press_key(what: Press) -> Answer {
    let key = match what {
        Press::Play | Press::Pause | Press::Toggle => VK_MEDIA_PLAY_PAUSE,
        Press::Next => VK_MEDIA_NEXT_TRACK,
        Press::Previous => VK_MEDIA_PREV_TRACK,
    };
    // This key switches between both, so with nothing playing it could start something.
    if what == Press::Pause {
        return Ok("Nothing is playing that Windows knows of.".into());
    }
    let stroke = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, dwFlags: flags, dwExtraInfo: OUR_TAG, ..Default::default() } } };
    let strokes: [INPUT; 2] = [stroke(KEYBD_EVENT_FLAGS(0)), stroke(KEYEVENTF_KEYUP)];
    // SAFETY: both entries are complete, and the size is the real one.
    let sent = unsafe { SendInput(&strokes, size_of::<INPUT>() as i32) };
    if sent == 2 {
        Ok("Pressed the media key. No program says that it is playing anything, so open the music or video first if nothing is heard.".into())
    } else {
        Err("Windows did not take the media key.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_get_their_names() {
        assert_eq!(app_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "Spotify");
        assert_eq!(app_name("Spotify.exe"), "Spotify");
        assert_eq!(app_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), "ZuneMusic");
        assert_eq!(app_name("MSEdge"), "MSEdge");
        assert_eq!(app_name("308046B0AF4A39CB"), "");
    }

    #[test]
    fn tracks_read_well() {
        let mut track = Track { title: "Kesariya".into(), artist: "Arijit Singh".into(), app: "Spotify".into(), is_playing: true };
        assert_eq!(track.to_string(), "Playing: Kesariya – Arijit Singh (Spotify)");
        track = Track { title: "Lecture 4".into(), artist: String::new(), app: String::new(), is_playing: false };
        assert_eq!(track.to_string(), "Paused: Lecture 4");
    }

    #[test]
    fn pausing_nothing_presses_nothing() {
        assert_eq!(press_key(Press::Pause), Ok("Nothing is playing that Windows knows of.".into()));
    }
}
