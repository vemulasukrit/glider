//! Measurements with the real recognisers of this PC and Windows' own voices, all in memory: no sound is
//! played, no microphone is opened. Run them one by one, they take a while:
//! `cargo test -p glider-voice measure -- --ignored --nocapture --test-threads 1`
//!
//! The speakers are synthetic, American and clean. A real voice in a real room will do worse, and an
//! Indian accent was not measured at all.

use std::time::{Duration, Instant};

use glider_core::Hint;

use crate::render::{Renderer, voices};
use crate::sound::power;
use crate::takes::{plain, word_distance};
use crate::{Guess, Local, PHRASES};

const COMMANDS: &[&str] = &[
    "stop", "wait", "undo", "scroll down", "scroll up", "next tab", "close tab", "go back", "copy that", "paste", "yes", "no",
    "send it", "page down", "select all", "press enter", "louder", "stay with me", "that's all", "zoom in", "go ahead", "cancel",
];

const NAMES: &[&str] = &[
    "Save As...", "File", "Edit", "Compose", "Inbox", "Priya Sharma", "KiCad", "Blender", "Settings", "Downloads", "Google Chrome",
    "Reply", "Forward", "Attach files", "Rahul", "Spotify", "Print", "Bookmarks", "Excalidraw", "Notepad", "Send", "Cancel", "Search",
];

const WITH_NAMES: &[(&str, &str)] = &[
    ("click compose", "click compose"),
    ("open the inbox", "open the inbox"),
    ("click on save as", "click on save as"),
    ("open Google Chrome", "open google chrome"),
    ("please open settings", "open settings"),
    ("open Priya Sharma", "open priya sharma"),
    ("select Rahul", "select rahul"),
    ("open kai cad", "open kicad"),
    ("open Blender", "open blender"),
    ("click attach files", "click attach files"),
    ("go to downloads", "go to downloads"),
    ("show me the bookmarks", "show me the bookmarks"),
    ("hey glider, open notepad", "open notepad"),
    ("open spotify", "open spotify"),
    ("press the print button", "press the print button"),
];

const SENTENCES: &[&str] = &[
    "please make the track four millimeters wide and then save the file",
    "write an email to priya sharma that the meeting is on thursday at five",
    "open the second mail and tell me what it says",
    "can you draw a small house with a red roof",
    "what is wrong with this circuit",
    "move this window to the left side of the screen",
    "find the cheapest flight from delhi to london next friday",
    "explain how this formula works step by step",
    "rename all the files in this folder by date",
    "no i meant the other button on the right",
    "remind me when the download is finished",
    "make the text bigger and change the color to blue",
];

/// Like the lists, but not in them. Nothing of this may count as a sure phrase.
const OTHERS: &[&str] = &[
    "open firefox", "delete everything", "click remove", "open excel", "scroll left", "close the door", "next song", "copy the second line",
    "send the report", "go to the kitchen", "open the first mail", "click submit", "stop the music", "press the green button", "show me the weather",
    "open calculator", "select the blue one", "undo the last three steps",
];

/// Adds noise of a given distance to the speech in decibels. The same noise every time.
fn with_noise(sound: &[i16], below: f32) -> Vec<i16> {
    let level = (power(sound) * 10f32.powf(-below / 10.0)).sqrt() * 32768.0 * 1.73;
    let mut seed = 0x1234_5678_u32;
    let mut soft = 0.0f32;
    sound
        .iter()
        .map(|s| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            // A fan: noise with less of the high tones.
            soft += 0.4 * ((seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * 2.0 - soft);
            (f32::from(*s) + soft * level).clamp(-32768.0, 32767.0) as i16
        })
        .collect()
}

/// What the listening thread does to sound before the recogniser gets it. A second of noise comes first.
fn calmed(sound: &[i16], noise: &[i16]) -> Vec<i16> {
    use crate::echo::BLOCK;
    let mut calm = crate::calm::Calm::new();
    for b in noise.chunks_exact(2 * BLOCK) {
        calm.learn(b[..BLOCK].try_into().unwrap(), b[BLOCK..].try_into().unwrap());
    }
    sound.chunks_exact(BLOCK).flat_map(|b| calm.run(b.try_into().unwrap())).collect()
}

struct Answer {
    text: String,
    phrase: Option<(String, f32)>,
    took: Duration,
}

fn ask(local: &mut dyn Local, piece: u64, sound: &[i16]) -> Answer {
    local.begin(piece);
    local.feed(sound);
    local.end(false);
    let start = Instant::now();
    let mut phrase = None;
    loop {
        for g in local.news() {
            match g {
                Guess::Phrase { piece: p, text, sure } if p == piece => phrase = Some((text, sure)),
                Guess::Done { piece: p, text, .. } if p == piece => return Answer { text, phrase, took: start.elapsed() },
                _ => {}
            }
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no answer");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
#[ignore = "takes some minutes and needs Windows' English recogniser"]
fn words() {
    let mut local = crate::local::Windows::open().unwrap();
    let hint = Hint { names: NAMES.iter().map(|s| s.to_string()).collect(), phrases: Vec::new() };
    local.hint(PHRASES, &hint);
    // `choose` was set with speech at the normal speed, so another speed is the fairer question.
    let speed = std::env::var("GLIDER_SPEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    println!("speed {speed}");
    let mut piece = 0;
    for (kind, all) in [
        ("commands", COMMANDS.iter().map(|c| (*c, *c)).collect::<Vec<_>>()),
        ("with names", WITH_NAMES.to_vec()),
        ("others", OTHERS.iter().map(|c| (*c, *c)).collect()),
        ("sentences", SENTENCES.iter().map(|c| (*c, *c)).collect()),
    ] {
        for (noise, calm) in [(None, true), (Some(20.0), false), (Some(20.0), true), (Some(10.0), true)] {
            let (mut wrong, mut words, mut right, mut count, mut sure_right, mut sure_wrong) = (0, 0, 0, 0, 0, 0);
            let mut slow = Vec::new();
            let mut bad = Vec::new();
            for voice in voices() {
                let r = Renderer::new(Some(&voice)).unwrap();
                r.speed(speed).unwrap();
                for (say, want) in &all {
                    let clip = r.render(say).unwrap();
                    assert_eq!(clip.rate, 16_000);
                    let mut sound = noise.map_or(clip.sound.clone(), |n| with_noise(&clip.sound, n));
                    if calm {
                        // The quiet end of the clip, a few times: only noise.
                        let end = &sound[sound.len() - 3_200..];
                        sound = calmed(&sound, &end.repeat(8));
                    }
                    piece += 1;
                    let a = ask(&mut local, piece, &sound);
                    slow.push(a.took);
                    let (got, want) = (plain(&a.text), plain(want));
                    let d = word_distance(&got, &want);
                    wrong += d;
                    words += want.len();
                    count += 1;
                    right += usize::from(d == 0);
                    if d > 0 {
                        bad.push(format!("{}: \"{}\" -> \"{}\" {:?}", voice.split(' ').next_back().unwrap(), want.join(" "), a.text, a.phrase));
                    }
                    if let Some((p, s)) = &a.phrase
                        && *s >= 0.8
                    {
                        if plain(p) == want { sure_right += 1 } else { sure_wrong += 1 }
                    }
                }
            }
            slow.sort();
            println!(
                "{kind}, noise {noise:?}, calmed {calm}: {right} of {count} exactly right, {:.1}% wrong words; surely a phrase: {sure_right} right, {sure_wrong} wrong; answer after {:?} middle, {:?} slowest",
                100.0 * wrong as f32 / words as f32,
                slow[slow.len() / 2],
                slow[slow.len() - 1]
            );
            for b in bad.iter().take(12) {
                println!("    {b}");
            }
        }
    }
}

/// Processor time and memory of this whole program.
fn cost() -> (f64, u64) {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut t = [FILETIME::default(); 4];
    let [a, b, kernel, user] = &mut t;
    let mut memory = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    unsafe {
        GetProcessTimes(GetCurrentProcess(), a, b, kernel, user).unwrap();
        GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(), memory.cb).unwrap();
    }
    let seconds = |f: &FILETIME| ((u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)) as f64 / 1e7;
    (seconds(&t[2]) + seconds(&t[3]), memory.PrivateUsage as u64 >> 20)
}

/// How far the listening thread was behind life at the worst moment, in ms, and in how many frames by more
/// than 50 ms. On a busy PC that is the processor time it did not get.
static LATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static VERY_LATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Plays sound at the speed of life, like a microphone.
struct Life {
    /// As the real microphone does.
    _on_time: Option<crate::device::OnTime>,
    sound: Vec<i16>,
    at: usize,
    start: Instant,
}

// SAFETY: it stays on the listening thread that made it.
unsafe impl Send for Life {}

impl crate::Source for Life {
    fn next(&mut self) -> Option<(crate::Frame, crate::Frame)> {
        let mut f = [0; 480];
        if let Some(p) = self.sound.get(self.at..self.at + 480) {
            f.copy_from_slice(p);
        }
        self.at += 480;
        // A frame is there when its last sample was spoken.
        let due = self.start + Duration::from_micros(self.at as u64 * 1000 / 48);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        let late = due.elapsed().as_millis() as u64;
        LATE.fetch_max(late, std::sync::atomic::Ordering::Relaxed);
        VERY_LATE.fetch_add(u64::from(late > 50), std::sync::atomic::Ordering::Relaxed);
        Some((f, [0; 480]))
    }
    fn shared(&self) -> bool {
        false
    }
}

#[test]
#[ignore = "takes two minutes and needs Windows' English recogniser"]
fn delays() {
    use crate::tests::{fan, speech};
    use glider_core::{Heard, Mic, Talk};
    use std::sync::{Arc, Mutex};

    println!("at the start: {} MB", cost().1);
    let mut sound = fan(48_000 * 34, 90.0);
    let mut said = Vec::new();
    for voice in voices() {
        for text in ["scroll down", "stop", "next tab", "click compose", "open the second mail and tell me what it says", "yes", "can you draw a small house with a red roof"] {
            let from = sound.len();
            sound.extend(speech(&voice, text));
            said.push((text, from as f64 / 48_000.0, sound.len() as f64 / 48_000.0));
            sound.extend(fan(48_000 * 2, 90.0));
        }
    }
    let all = sound.len() as f64 / 48_000.0;
    let zero = Instant::now();
    let life = Arc::new(Mutex::new(None));
    let (heard, l) = (Arc::new(Mutex::new(Vec::new())), life.clone());
    let sound = Arc::new(sound);
    let mut o = crate::real(Mic::Open, Arc::new(move || zero.elapsed().as_secs_f64()));
    o.sound_in = Arc::new(move || {
        let start = Instant::now();
        *l.lock().unwrap() = Some(start);
        Ok(Box::new(Life { _on_time: crate::device::OnTime::new(), sound: sound.to_vec(), at: 0, start }))
    });
    let h = heard.clone();
    let v = crate::Voice::start(o, Arc::new(move |x| h.lock().unwrap().push((Instant::now(), x)))).unwrap();
    v.hint(Hint { names: NAMES.iter().map(|s| s.to_string()).collect(), phrases: Vec::new() });
    let start = loop {
        if let Some(s) = *life.lock().unwrap() {
            break s;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    println!("ready to listen after {:?}", start - zero);
    std::thread::sleep(Duration::from_secs(3));
    let (a, _) = cost();
    std::thread::sleep(Duration::from_secs(30));
    let (b, memory) = cost();
    println!("listening while nobody speaks: {:.2}% of one core, {memory} MB", (b - a) / 30.0 * 100.0);
    v.wake();
    std::thread::sleep(Duration::from_secs_f64(all - 32.0));
    let (c, memory) = cost();
    println!("while speech is worked on: {:.0}% of one core on average, {memory} MB", (c - b) / (all - 32.0) * 100.0);
    drop(v);
    let read = |a: &std::sync::atomic::AtomicU64| a.load(std::sync::atomic::Ordering::Relaxed);
    println!("the listening thread was up to {} ms late, more than 50 ms in {} of {} frames", read(&LATE), read(&VERY_LATE), (all * 100.0) as u64);

    let heard = heard.lock().unwrap();
    let when = |from: f64, to: f64, what: &dyn Fn(&Heard) -> bool| {
        heard.iter().map(|(t, h)| ((*t - start).as_secs_f64(), h)).find(|(t, h)| *t > from && *t < to && what(h)).map(|(t, h)| (t, h.clone()))
    };
    let mut lists: [Vec<f64>; 5] = Default::default();
    for (text, from, to) in &said {
        let next = to + 1.95;
        let began = when(*from, next, &|h| matches!(h, Heard::Began { .. })).map(|x| x.0 - from);
        let draft = when(*from, next, &|h| matches!(h, Heard::Draft { .. })).map(|x| x.0 - from);
        let phrase = when(*from, next, &|h| matches!(h, Heard::Phrase { .. }));
        let last = when(*from, next, &|h| matches!(h, Heard::Final { .. }));
        println!("  {from:.2} to {to:.2} {text}: began +{began:.3?}, draft +{draft:.3?}, phrase {:?}, final {:?}", phrase.as_ref().map(|p| (p.0 - to, &p.1)), last.as_ref().map(|p| (p.0 - to, &p.1)));
        let phrase = phrase.map(|p| p.0 - to);
        let last = last.map(|p| p.0 - to);
        for (list, value) in lists.iter_mut().zip([began, draft, if *text == "stop" { None } else { phrase }, if *text == "stop" { phrase } else { None }, last]) {
            list.extend(value);
        }
    }
    for (name, list) in ["first sound to Began", "first sound to first Draft", "last sound to Phrase", "last sound to Phrase \"stop\"", "last sound to Final"].iter().zip(&mut lists) {
        list.sort_by(f64::total_cmp);
        if let (Some(m), Some(l)) = (list.get(list.len() / 2), list.last()) {
            println!("{name}: {:.0} ms middle, {:.0} ms slowest, {} of {}", m * 1e3, l * 1e3, list.len(), said.len());
        }
    }
}
