//! One Windows recogniser that listens to sound from memory. Everything stays on this PC.
//!
//! Windows 11 has two of them. The newer one is a small neural model that ships with the system for its
//! own voice commands. It is much better, but only knows sentences from a list. The older one knows
//! free text. Both speak the same old SAPI interface, and neither needs the internet or a setting.

use std::ptr::{null, null_mut};

use windows::Win32::Media::Audio::{WAVE_FORMAT_PCM, WAVEFORMATEX};
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::core::{GUID, HSTRING, IUnknown, Interface, PWSTR, Result, w};

use crate::pipe::Pipe;

const NEWER: windows::core::PCWSTR =
    w!(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech_OneCore\Recognizers\Tokens\MS-1033-110-WINMO-DNN");
/// The newer engine only works with its own copy of the SAPI classes. Their interfaces are the same.
const NEWER_RECOGNIZER: GUID = GUID::from_u128(0x8a44ffb7_8140_432f_bec5_1b5ff725bac8);
const NEWER_TOKEN: GUID = GUID::from_u128(0x9ff65b15_f7b4_4858_bfe6_db2083dedf68);
const NEWER_STREAM: GUID = GUID::from_u128(0x0dd1b55e_2eb8_42e2_b8d0_f11594a29477);
const WAVE: GUID = GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);
const ENGLISH: u16 = 0x409;

/// Special states of a grammar, from the SAPI header.
const ANY_TEXT: SPSTATEHANDLE = SPSTATEHANDLE(-3isize as _);
const ANY_SOUND: SPSTATEHANDLE = SPSTATEHANDLE(-2isize as _);

/// The newer runtime fills in longer records than the public ones: the same fields first, then some more.
/// Without this room behind them it would overwrite whatever lies there.
#[repr(C)]
#[derive(Default)]
struct Roomy<T> {
    it: T,
    _more: [u64; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Make {
    /// The neural model of Windows 11. Lists only.
    Newer,
    /// The desktop recogniser. Lists and free text.
    Older,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Word {
    pub text: String,
    /// 0 to 1, as the engine sees it.
    pub sure: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    /// Which sentence list it came from. 0 = free text.
    pub list: u64,
    pub text: String,
    pub sure: f32,
    pub words: Vec<Word>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum News {
    /// It may still change.
    SoFar(Found),
    /// One piece of speech is finished.
    Piece(Found),
    /// Speech that fits nothing. It carries the best try, which is usually wrong.
    NoFit(Option<Found>),
    /// It found the beginning of a sentence. `Piece` or `NoFit` follows.
    Began,
}

pub(crate) struct Engine {
    make: Make,
    recognizer: ISpRecognizer,
    context: ISpRecoContext,
    pipe: Pipe,
}

const fn interest(events: &[SPEVENTENUM]) -> u64 {
    // The two extra bits are the check that SAPI wants in every such mask.
    let mut mask = (1 << 30) | (1 << 33);
    let mut i = 0;
    while i < events.len() {
        mask |= 1 << events[i].0;
        i += 1;
    }
    mask
}

impl Engine {
    /// The calling thread must have COM started.
    pub fn open(make: Make) -> Result<Engine> {
        unsafe {
            let class = if make == Make::Newer { NEWER_RECOGNIZER } else { SpInprocRecognizer };
            let recognizer: ISpRecognizer = CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?;
            if make == Make::Newer {
                let token: ISpObjectToken = CoCreateInstance(&NEWER_TOKEN, None, CLSCTX_INPROC_SERVER)?;
                token.SetId(None, NEWER, false)?;
                recognizer.SetRecognizer(&token)?;
            }
            // What it learns about a voice would be written into the user's Windows profile. Do not.
            if let Ok(p) = recognizer.cast::<ISpProperties>() {
                let _ = p.SetPropertyNum(w!("PersistedBackgroundAdaptation"), 0);
            }
            let context = recognizer.CreateRecoContext()?;
            let mask = interest(&[SPEI_RECOGNITION, SPEI_HYPOTHESIS, SPEI_FALSE_RECOGNITION, SPEI_PHRASE_START]);
            context.SetInterest(mask, mask)?;
            Ok(Engine { make, recognizer, context, pipe: Pipe::default() })
        }
    }

    /// An empty list of sentences with this number (not 0).
    pub fn list(&self, number: u64) -> Result<List> {
        List::new(unsafe { self.context.CreateGrammar(number)? })
    }

    /// Free text. Only the older engine has it.
    pub fn free_text(&self) -> Result<FreeText> {
        unsafe {
            let grammar = self.context.CreateGrammar(0)?;
            grammar.LoadDictation(None, SPLO_STATIC)?;
            Ok(FreeText(grammar))
        }
    }

    /// Begins to listen: 16 kHz, one channel. Takes up to a second, so it is done once, not for every
    /// sentence. Between sentences the engine waits for sound and costs nothing.
    pub fn start(&mut self) -> Result<()> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: 16_000,
            nAvgBytesPerSec: 32_000,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        self.pipe.flow(true);
        let class = if self.make == Make::Newer { NEWER_STREAM } else { SpStream };
        let done = unsafe {
            let stream: ISpStream = CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?;
            stream.SetBaseStream(&self.pipe.reader(), &WAVE, &format)?;
            self.recognizer.SetRecoState(SPRST_ACTIVE)?;
            self.recognizer.SetInput(&stream, true)
        };
        self.pipe.flow(false);
        done
    }

    pub fn pipe(&self) -> &Pipe {
        &self.pipe
    }

    /// How far into the stream the engine has understood. Only while the pipe flows, or this waits for sound.
    pub fn place(&self) -> Option<u64> {
        let mut status = Roomy::<SPRECOGNIZERSTATUS>::default();
        unsafe { self.recognizer.GetStatus(&mut status.it).ok()? };
        Some(status.it.ullRecognitionStreamPos)
    }

    /// Runs something that changes the word lists while the engine listens.
    pub fn change<T>(&self, how: impl FnOnce() -> T) -> T {
        self.pipe.flow(true);
        let out = how();
        self.pipe.flow(false);
        out
    }

    /// Waits up to so many milliseconds for something to report.
    pub fn wait(&self, ms: u32) {
        unsafe {
            let _ = self.context.WaitForNotifyEvent(ms);
        }
    }

    pub fn next(&self) -> Option<News> {
        loop {
            let mut roomy = Roomy::<SPEVENT>::default();
            let mut got = 0;
            unsafe { self.context.GetEvents(1, &mut roomy.it, &mut got).ok()? };
            let event = &roomy.it;
            if got == 0 {
                return None;
            }
            let id = SPEVENTENUM(event._bitfield & 0xffff);
            let has_object = (event._bitfield >> 16) == SPET_LPARAM_IS_OBJECT.0;
            // SAFETY: SAPI says that lParam is a result which now belongs to us.
            let result = (has_object && event.lParam.0 != 0)
                .then(|| unsafe { IUnknown::from_raw(event.lParam.0 as *mut _) })
                .and_then(|u| u.cast::<ISpRecoResult>().ok());
            let found = result.as_ref().and_then(|r| read(r).ok());
            match (id, found) {
                (SPEI_HYPOTHESIS, Some(f)) => return Some(News::SoFar(f)),
                (SPEI_RECOGNITION, Some(f)) => return Some(News::Piece(f)),
                (SPEI_PHRASE_START, _) => return Some(News::Began),
                (SPEI_FALSE_RECOGNITION, f) => return Some(News::NoFit(f)),
                _ => {}
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // The end of the stream frees the engine from waiting. Only then can it be let go.
        self.pipe.cut();
        unsafe {
            _ = self.recognizer.SetRecoState(SPRST_INACTIVE_WITH_PURGE);
            _ = self.recognizer.SetInput(None::<&IUnknown>, true);
        }
        while self.next().is_some() {}
    }
}

fn read(result: &ISpRecoResult) -> Result<Found> {
    const WHOLE: u32 = u32::MAX;
    unsafe {
        let mut text = PWSTR::null();
        result.GetText(WHOLE, WHOLE, true, &mut text, None)?;
        // Speech without words has no text at all.
        let whole = if text.is_null() { String::new() } else { text.to_string().unwrap_or_default() };
        CoTaskMemFree(Some(text.0 as _));

        let phrase = result.GetPhrase()?;
        let base = &(*phrase).Base;
        let count = if base.pElements.is_null() { 0 } else { base.Rule.ulCountOfElements as usize };
        let words = (0..count)
            .map(|i| {
                let e = &*base.pElements.add(i);
                let text = if e.pszDisplayText.is_null() { String::new() } else { e.pszDisplayText.to_string().unwrap_or_default() };
                Word { text, sure: e.SREngineConfidence }
            })
            .collect();
        let found = Found { list: base.ullGrammarID, text: whole.trim().to_string(), sure: base.Rule.SREngineConfidence, words };
        CoTaskMemFree(Some(phrase as _));
        Ok(found)
    }
}

/// Free text with the engine's own word list.
pub(crate) struct FreeText(ISpRecoGrammar);

impl FreeText {
    pub fn on(&self, on: bool) -> Result<()> {
        unsafe { self.0.SetDictationState(if on { SPRS_ACTIVE } else { SPRS_INACTIVE }) }
    }
}

/// A place inside a sentence.
pub(crate) type At = SPSTATEHANDLE;
/// The end of a sentence.
pub(crate) const END: At = SPSTATEHANDLE(0 as _);

/// Whole sentences that may be said.
pub(crate) struct List {
    grammar: ISpRecoGrammar,
    builder: ISpGrammarBuilder,
}

impl List {
    fn new(grammar: ISpRecoGrammar) -> Result<List> {
        let builder: ISpGrammarBuilder = grammar.cast()?;
        unsafe { builder.ResetGrammar(ENGLISH)? };
        Ok(List { grammar, builder })
    }

    /// The start of a named part. Parts marked `whole` can be said on their own.
    pub fn part(&self, name: &str, whole: bool) -> Result<At> {
        let kind = if whole { SPRAF_TopLevel.0 | SPRAF_Active.0 } else { 0 } | SPRAF_Dynamic.0;
        let mut start = SPSTATEHANDLE::default();
        unsafe { self.builder.GetRule(&HSTRING::from(name), 0, kind as u32, true, &mut start)? };
        Ok(start)
    }

    pub fn place(&self, near: At) -> Result<At> {
        let mut new = SPSTATEHANDLE::default();
        unsafe { self.builder.CreateNewState(near, &mut new)? };
        Ok(new)
    }

    /// These words lead from one place to another. No words = the step may be left out.
    pub fn words(&self, from: At, to: At, words: &str, weight: f32) -> Result<()> {
        unsafe {
            if words.is_empty() {
                return self.builder.AddWordTransition(from, to, None, None, SPWT_LEXICAL, weight, null());
            }
            self.builder.AddWordTransition(from, to, &HSTRING::from(words), w!(" "), SPWT_LEXICAL, weight, null())
        }
    }

    /// The words of another part lead from one place to another.
    pub fn via(&self, from: At, to: At, part: At, weight: f32) -> Result<()> {
        unsafe { self.builder.AddRuleTransition(from, to, part, weight, null()) }
    }

    /// Any text leads from one place to another. Only for the older engine.
    pub fn any_text(&self, from: At, to: At, weight: f32) -> Result<()> {
        self.via(from, to, ANY_TEXT, weight)
    }

    /// Anything at all leads from one place to another. It is not written down.
    pub fn anything(&self, from: At, to: At, weight: f32) -> Result<()> {
        self.via(from, to, ANY_SOUND, weight)
    }

    /// Makes the sentences count.
    pub fn ready(&self) -> Result<()> {
        unsafe {
            self.builder.Commit(0)?;
            self.grammar.SetGrammarState(SPGS_ENABLED)?;
            self.grammar.SetRuleState(None, null_mut(), SPRS_ACTIVE)
        }
    }
}
