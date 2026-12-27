//! Windows' own voices, written into memory. Makes no sound by itself.

use anyhow::{Context, Result};
use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation};
use windows::Storage::Streams::DataReader;
use windows::core::HSTRING;

/// Sound in memory, one channel.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub rate: u32,
    pub sound: Vec<i16>,
}

/// Windows ends the whole program (0xC0000409) when many of its voices are opened and speak at the same time, so
/// they take turns.
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// One Windows voice. Opening it is slow (some 100 ms), speaking is not, so keep it.
pub struct Renderer {
    synth: SpeechSynthesizer,
}

/// The names of the voices on this PC, best first.
pub fn voices() -> Vec<String> {
    let mut list: Vec<String> = SpeechSynthesizer::AllVoices()
        .map(|all| all.into_iter().filter_map(|v| v.DisplayName().ok()).map(|n| n.to_string_lossy()).collect())
        .unwrap_or_default();
    list.sort_by_key(|n| rank(n));
    list
}

/// Smaller is better. The "natural" voices are far better than the rest, where a PC has them.
/// Of the plain ones Mark sounds least like a machine.
fn rank(name: &str) -> usize {
    ["Natural", "Neural", "Mark", "Zira"].iter().position(|w| name.contains(w)).unwrap_or(9)
}

fn find(name: &str) -> Option<VoiceInformation> {
    SpeechSynthesizer::AllVoices().ok()?.into_iter().find(|v| v.DisplayName().is_ok_and(|n| n.to_string_lossy() == name))
}

impl Renderer {
    /// None = the best voice there is.
    pub fn new(voice: Option<&str>) -> Result<Renderer> {
        let _turn = turn();
        let synth = SpeechSynthesizer::new()?;
        let name = voice.map(str::to_string).or_else(|| voices().into_iter().next());
        if let Some(v) = name.as_deref().and_then(find) {
            synth.SetVoice(&v)?;
        }
        Ok(Renderer { synth })
    }

    /// 1.0 is the voice's own speed.
    pub fn speed(&self, times: f64) -> Result<()> {
        self.synth.Options()?.SetSpeakingRate(times.clamp(0.5, 3.0))?;
        Ok(())
    }

    pub fn render(&self, text: &str) -> Result<Clip> {
        let _turn = turn();
        let stream = self.synth.SynthesizeTextToStreamAsync(&HSTRING::from(text))?.join()?;
        let size = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.join()?;
        let mut bytes = vec![0; size as usize];
        reader.ReadBytes(&mut bytes)?;
        read_wave(&bytes).context("Windows' voice gave a sound that Glider cannot read")
    }
}

/// Reads 16-bit sound from a WAVE file in memory. Several channels become one.
pub fn read_wave(bytes: &[u8]) -> Option<Clip> {
    let number = |at: usize, len: usize| -> Option<u32> {
        Some(bytes.get(at..at + len)?.iter().rev().fold(0, |sum, b| (sum << 8) | u32::from(*b)))
    };
    if bytes.get(..4)? != b"RIFF" {
        return None;
    }
    let (mut at, mut channels, mut rate) = (12, 0, 0);
    loop {
        let (name, size) = (bytes.get(at..at + 4)?, number(at + 4, 4)? as usize);
        let body = at + 8;
        if name == b"fmt " {
            (channels, rate) = (number(body + 2, 2)? as usize, number(body + 4, 4)?);
            if number(body + 14, 2)? != 16 {
                return None;
            }
        } else if name == b"data" && channels > 0 {
            let data = &bytes[body..(body.saturating_add(size)).min(bytes.len())];
            let sound = data
                .chunks_exact(2 * channels)
                .map(|f| {
                    let sum: i32 = f.chunks_exact(2).map(|s| i32::from(i16::from_le_bytes([s[0], s[1]]))).sum();
                    (sum / channels as i32) as i16
                })
                .collect();
            return Some(Clip { rate, sound });
        }
        at = body.checked_add(size)?.checked_add(size % 2)?;
    }
}
