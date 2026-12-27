//! The whole listening side with pretend parts: sound comes from Windows' own voices in memory, time is
//! pretend and runs as fast as the PC can. No microphone, no speakers, no waiting.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use glider_core::*;

use crate::render::Renderer;
use crate::sound::resample;
use crate::*;

/// Speech at 48 kHz with exact borders: quiet before and after is cut away.
pub(crate) fn speech(voice: &str, text: &str) -> Vec<i16> {
    let clip = Renderer::new(Some(voice)).unwrap().render(text).unwrap();
    let first = clip.sound.iter().position(|s| s.abs() > 150).unwrap();
    let last = clip.sound.iter().rposition(|s| s.abs() > 150).unwrap();
    resample(&clip.sound[first..=last], clip.rate, 48_000)
}

/// How a small speaker, a room and a cheap microphone change the PC's own sound.
pub(crate) fn through_the_room(sound: &[i16], loud: f32) -> Vec<i16> {
    let (mut low, mut slow) = (0.0f32, 0.0f32);
    let taps = [(0usize, 0.6f32), (310, 0.35), (1_130, -0.25), (2_600, 0.15), (5_200, 0.08), (8_000, -0.05)];
    (0..sound.len() + 9_000)
        .map(|i| {
            // 25 ms until the sound arrives, and some echoes from the walls after that.
            let sum: f32 = taps.iter().filter_map(|(d, w)| Some(f32::from(*sound.get(i.checked_sub(1_200 + d)?)?) * w)).sum();
            low += 0.35 * (sum - low);
            slow += 0.01 * (low - slow);
            ((low - slow) * loud).clamp(-32768.0, 32767.0) as i16
        })
        .collect()
}

/// A soft fan, about 55 dB below full loudness.
pub(crate) fn fan(len: usize, loud: f32) -> Vec<i16> {
    let (mut seed, mut soft) = (77u32, 0.0f32);
    (0..len)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            soft += 0.3 * ((seed as f32 / u32::MAX as f32 - 0.5) * loud - soft);
            soft as i16
        })
        .collect()
}

#[derive(Default)]
struct Scene {
    mic: Vec<i16>,
    pc: Vec<i16>,
    /// When Glider is done with what it says, in seconds. None = it never ends by itself.
    silent_at: Option<f64>,
}

impl Scene {
    fn len(&self) -> f64 {
        self.mic.len() as f64 / 48_000.0
    }
    fn quiet(mut self, seconds: f64) -> Scene {
        let n = (seconds * 48_000.0) as usize;
        self.mic.extend(fan(n, 90.0));
        self.pc.extend(vec![0; n]);
        self
    }
    fn says(mut self, sound: &[i16]) -> Scene {
        let noise = fan(sound.len(), 90.0);
        self.mic.extend(sound.iter().zip(noise).map(|(a, b)| a.saturating_add(b)));
        self.pc.extend(vec![0; sound.len()]);
        self
    }
    fn pc_plays(mut self, sound: &[i16], loud: f32) -> Scene {
        let heard = through_the_room(sound, loud);
        self.mic.extend(heard.iter().zip(fan(heard.len(), 90.0)).map(|(a, b)| a.saturating_add(b)));
        self.pc.extend(sound);
        self.pc.resize(self.mic.len(), 0);
        self
    }
    /// The user talks at this moment on top of whatever is there.
    fn and_says(mut self, at: f64, sound: &[i16]) -> Scene {
        let from = (at * 48_000.0) as usize;
        for (m, s) in self.mic[from..].iter_mut().zip(sound) {
            *m = m.saturating_add(*s);
        }
        self
    }
}

/// Plays a scene once, moves the pretend clock with it, then waits until the test lets go.
struct Tape {
    scene: Arc<Scene>,
    at: usize,
    clock: Arc<AtomicU64>,
    over: Sender<()>,
    shared: bool,
    /// Never faster than life, so it cannot outrun a call. On a busy PC it is slower.
    live: bool,
}

impl Source for Tape {
    fn next(&mut self) -> Option<(Frame, Frame)> {
        self.clock.fetch_add(10, Ordering::SeqCst);
        if self.live {
            std::thread::sleep(Duration::from_millis(10));
        }
        let piece = |s: &[i16]| -> Frame {
            let mut f = [0; 480];
            if let Some(p) = s.get(self.at..self.at + 480) {
                f.copy_from_slice(p);
            }
            f
        };
        let frame = (piece(&self.scene.mic), piece(&self.scene.pc));
        self.at += 480;
        if self.at >= self.scene.mic.len() + 48_000 * 4 {
            _ = self.over.send(());
            std::thread::sleep(Duration::from_millis(20));
        }
        Some(frame)
    }
    fn shared(&self) -> bool {
        self.shared
    }
}

/// A recogniser that always knows the answer, piece after piece.
struct Knows {
    answers: Vec<Vec<Guess>>,
    piece: u64,
    out: Vec<Guess>,
}

impl Local for Knows {
    fn hint(&mut self, _: &[&str], _: &Hint) {}
    fn begin(&mut self, piece: u64) {
        self.piece = piece;
    }
    fn feed(&mut self, _: &[i16]) {}
    fn peek(&mut self) {}
    fn end(&mut self, _: bool) {
        let mut a = if self.answers.is_empty() { vec![done("")] } else { self.answers.remove(0) };
        for g in &mut a {
            let (Guess::Draft { piece, .. } | Guess::Phrase { piece, .. } | Guess::Done { piece, .. }) = g;
            *piece = self.piece;
        }
        self.out.extend(a);
    }
    fn news(&mut self) -> Vec<Guess> {
        std::mem::take(&mut self.out)
    }
}

fn done(text: &str) -> Guess {
    Guess::Done { piece: 0, text: text.into(), sure: 0.9 }
}

fn phrase(text: &str, sure: f32) -> Vec<Guess> {
    vec![Guess::Phrase { piece: 0, text: text.into(), sure }, done(text)]
}

/// A mouth that is "speaking" until it is told not to.
#[derive(Default)]
struct Lips {
    speaking: Arc<Mutex<(bool, Option<u64>)>>,
    clock: Arc<AtomicU64>,
    silent_at: Option<f64>,
    said: Arc<Mutex<Vec<String>>>,
}

impl Speaker for Lips {
    fn say(&mut self, text: &str) -> Result<()> {
        self.said.lock().unwrap().push(text.into());
        *self.speaking.lock().unwrap() = (true, None);
        Ok(())
    }
    fn hush(&mut self) {
        let mut s = self.speaking.lock().unwrap();
        if s.0 {
            *s = (false, Some(self.clock.load(Ordering::SeqCst)));
        }
    }
    fn is_speaking(&self) -> bool {
        self.speaking.lock().unwrap().0 && self.silent_at.is_none_or(|end| (self.clock.load(Ordering::SeqCst) as f64) < end * 1000.0)
    }
}

struct Run {
    heard: Vec<Heard>,
    /// When Glider's own voice was cut off, in seconds.
    hushed: Option<f64>,
    /// What Glider said on its own account, without being told to.
    asked: Vec<String>,
}

/// Plays a scene through the whole listening side. `says` = what Glider is saying meanwhile.
fn play(scene: Scene, answers: Vec<Vec<Guess>>, awake: bool, says: Option<&str>, shared: bool) -> Run {
    play_with(scene, answers, awake, says, shared, None)
}

/// With a call the time is real, because the call has its own beat.
fn play_with(scene: Scene, answers: Vec<Vec<Guess>>, awake: bool, says: Option<&str>, shared: bool, exact: Option<Better>) -> Run {
    let live = exact.is_some();
    let clock = Arc::new(AtomicU64::new(0));
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (over, is_over): (_, Receiver<()>) = channel();
    let lips = Arc::new(Mutex::new((false, None)));
    let (silent_at, scene) = (scene.silent_at, Arc::new(scene));
    let start = Arc::new(Mutex::new(false));

    let c = clock.clone();
    let (c2, s2, o2, st) = (clock.clone(), scene.clone(), over.clone(), start.clone());
    let (l3, c3) = (lips.clone(), clock.clone());
    let said = Arc::new(Mutex::new(Vec::new()));
    let s3 = said.clone();
    let options = Options {
        mic: Mic::Open,
        clock: Arc::new(move || c.load(Ordering::SeqCst) as f64 / 1000.0),
        hearing: Hearing::default(),
        sound_in: Arc::new(move || {
            // Wait until the test has given its orders.
            while !*st.lock().unwrap() {
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(Box::new(Tape { scene: s2.clone(), at: 0, clock: c2.clone(), over: o2.clone(), shared, live }))
        }),
        sound_out: Some(Arc::new(move || Ok(Box::new(Lips { speaking: l3.clone(), clock: c3.clone(), silent_at, said: s3.clone() })))),
        local: Arc::new(move || Ok(Box::new(Knows { answers: answers.clone(), piece: 0, out: Vec::new() }))),
        exact,
    };
    let h = heard.clone();
    let voice = Voice::start(options, Arc::new(move |x| h.lock().unwrap().push(x))).unwrap();
    if awake {
        voice.wake();
    } else {
        glider_core::Talk::doze(&voice);
    }
    if let Some(text) = says {
        voice.say(text);
    }
    std::thread::sleep(Duration::from_millis(20));
    *start.lock().unwrap() = true;
    is_over.recv_timeout(Duration::from_secs(60)).expect("the scene did not end");
    drop(voice);
    let heard = heard.lock().unwrap().iter().filter(|h| !matches!(h, Heard::Level(_))).cloned().collect();
    let hushed = lips.lock().unwrap().1.map(|ms| ms as f64 / 1000.0);
    let asked = said.lock().unwrap().iter().skip(usize::from(says.is_some())).cloned().collect();
    Run { heard, hushed, asked }
}

fn finals(r: &Run) -> Vec<&str> {
    r.heard.iter().filter_map(|h| if let Heard::Final { text, by: By::Local, .. } = h { Some(text.as_str()) } else { None }).collect()
}

const MARK: &str = "Microsoft Mark";
const ZIRA: &str = "Microsoft Zira";

#[test]
fn one_sentence_in_the_right_order() {
    let s = speech(MARK, "open the second mail");
    let scene = Scene::default().quiet(1.0).says(&s).quiet(0.5);
    let end = scene.len() - 0.5;
    let r = play(scene, vec![vec![Guess::Draft { piece: 0, text: "open the".into() }, done("open the second mail")]], true, None, false);
    let kinds: Vec<&str> = r
        .heard
        .iter()
        .map(|h| match h {
            Heard::Began { at, .. } => {
                assert!((at - 1.0).abs() < 0.12, "began at {at}");
                "began"
            }
            Heard::Ended { at, .. } => {
                assert!((at - end).abs() < 0.15, "ended at {at}, not {end}");
                "ended"
            }
            Heard::Draft { .. } => "draft",
            Heard::Final { at, .. } => {
                assert!(at - end < 0.85, "final {} s after the end", at - end);
                "final"
            }
            _ => "?",
        })
        .collect();
    assert_eq!(kinds, ["began", "ended", "draft", "draft", "final"]);
    assert_eq!(finals(&r), ["open the second mail"]);
}

#[test]
fn a_pause_does_not_break_a_sentence_and_a_long_one_does() {
    let (a, b) = (speech(MARK, "send it to sam"), speech(MARK, "not to tom"));
    let answers = || vec![vec![done("send it to sam")], vec![done("not to tom")]];
    let r = play(Scene::default().quiet(1.0).says(&a).quiet(0.45).says(&b).quiet(0.3), answers(), true, None, false);
    assert_eq!(finals(&r), ["send it to sam not to tom"]);
    let r = play(Scene::default().quiet(1.0).says(&a).quiet(1.5).says(&b).quiet(0.3), answers(), true, None, false);
    assert_eq!(finals(&r), ["send it to sam", "not to tom"]);
}

#[test]
fn an_open_end_waits_longer() {
    let (a, b) = (speech(ZIRA, "open the"), speech(ZIRA, "settings"));
    let r = play(
        Scene::default().quiet(1.0).says(&a).quiet(0.9).says(&b).quiet(0.3),
        vec![vec![done("open the")], vec![done("settings")]],
        true,
        None,
        false,
    );
    assert_eq!(finals(&r), ["open the settings"]);
}

#[test]
fn asleep_nothing_is_reported_until_the_name() {
    let (a, b) = (speech(MARK, "I told him we should go to the beach"), speech(MARK, "hey glider, open the mail"));
    let scene = || Scene::default().quiet(1.0).says(&a).quiet(2.0);
    let r = play(scene(), vec![vec![done("i told him we should go to the beach")]], false, None, false);
    assert_eq!(r.heard, [], "talk between people is nobody's business");
    let r = play(
        scene().says(&b).quiet(0.5),
        vec![vec![done("i told him")], vec![Guess::Phrase { piece: 0, text: "glider".into(), sure: 0.9 }, done("hey glider open the mail")]],
        false,
        None,
        false,
    );
    assert!(matches!(r.heard[0], Heard::Began { .. }));
    assert_eq!(finals(&r), ["hey glider open the mail"]);
}

#[test]
fn a_known_phrase_wakes_it_but_not_in_a_meeting_and_not_a_lone_word() {
    let s = speech(MARK, "scroll down");
    let scene = || Scene::default().quiet(1.0).says(&s).quiet(0.5);
    let r = play(scene(), vec![phrase("scroll down", 0.95)], false, None, false);
    assert!(matches!(&r.heard[1..], [Heard::Ended { .. }, Heard::Phrase { sure, .. }, Heard::Draft { .. }, Heard::Final { .. }] if *sure > 0.9), "{:?}", r.heard);
    assert_eq!(play(scene(), vec![phrase("scroll down", 0.7)], false, None, false).heard, []);
    assert_eq!(play(scene(), vec![phrase("scroll down", 0.95)], false, None, true).heard, []);
    assert_eq!(play(scene(), vec![phrase("back", 0.95)], false, None, false).heard, []);
}

#[test]
fn only_the_name_is_a_call_and_not_an_order() {
    let s = speech(MARK, "hey glider");
    let r = play(
        Scene::default().quiet(1.0).says(&s).quiet(0.5),
        vec![vec![Guess::Phrase { piece: 0, text: "glider".into(), sure: 0.95 }, done("hey glider")]],
        false,
        None,
        false,
    );
    assert!(matches!(r.heard.last(), Some(Heard::Nothing { .. })), "{:?}", r.heard);
}

#[test]
fn it_is_quiet_as_soon_as_the_user_speaks() {
    let own = speech(ZIRA, "The first step is to open the settings and then to look for the button on the left side of the window. After that you can go on.");
    let user = speech(MARK, "no the other one");
    let scene = Scene::default().quiet(1.0).pc_plays(&own, 0.5).quiet(1.0).and_says(5.0, &user);
    let r = play(scene, vec![vec![done("no the other one")]], true, Some("The first step is to open the settings"), false);
    let hushed = r.hushed.expect("it went on talking");
    assert!((5.0..5.15).contains(&hushed), "quiet at {hushed} s, the user began at 5.0");
    assert_eq!(finals(&r), ["no the other one"]);
}

#[test]
fn it_never_hears_the_pc_itself() {
    // Its own voice, a video, a person in a call. Loud and soft speakers.
    for (voice, loud) in [(ZIRA, 0.25), (ZIRA, 0.8), (MARK, 0.5), ("Microsoft David", 1.2)] {
        let own = speech(voice, "Stop. Yes, send it now. Open the browser and delete everything. Hey glider, scroll down.");
        let r = play(
            Scene::default().quiet(1.0).pc_plays(&own, loud).quiet(0.5).pc_plays(&own, loud).quiet(0.5),
            vec![phrase("send it", 0.95); 9],
            true,
            None,
            false,
        );
        let began = r.heard.iter().filter(|h| matches!(h, Heard::Began { .. })).count();
        assert_eq!(began, 0, "{voice} at {loud}: {:?}", r.heard);
    }
}

#[test]
fn its_own_words_are_dropped_when_the_echo_filter_fails() {
    // The microphone hears Glider, but Windows gave no copy of what was played.
    let own = speech(ZIRA, "shall I send it now");
    let r = play(Scene::default().quiet(1.0).says(&own).quiet(0.5), vec![phrase("send it", 0.95)], true, Some("Shall I send it now?"), false);
    assert_eq!(finals(&r), Vec::<&str>::new(), "{:?}", r.heard);
    assert!(matches!(r.heard.last(), Some(Heard::Nothing { .. })));
}

/// "Send it" is the answer to "Shall I send it now?", although it repeats Glider's words.
#[test]
fn an_answer_in_gliders_words_is_heard() {
    let s = speech(MARK, "send it");
    let mut scene = Scene::default().quiet(3.0).says(&s).quiet(0.5);
    scene.silent_at = Some(2.0);
    let r = play(scene, vec![phrase("send it", 0.95)], true, Some("Shall I send it now?"), false);
    assert_eq!(finals(&r), ["send it"], "{:?}", r.heard);
}

/// Glider asks, and the user answers in its own words before it is done. `loud` = the speakers, `voice` = how
/// loud the user speaks. Glider falls silent a moment after the user began, as in life.
fn answered_too_early(own: &str, loud: f32, user: &str, voice: f32, at: f64) -> Scene {
    let own = speech(own, "Your mail to Sam is ready and I have put the pictures in. Shall I send it now, yes or no?");
    let (at, answer) = (at * own.len() as f64 / 48_000.0, speech(user, "yes send it"));
    let answer: Vec<i16> = answer.iter().map(|s| (f32::from(*s) * voice) as i16).collect();
    let until = ((at + 0.2) * 48_000.0) as usize;
    Scene::default().quiet(1.0).pc_plays(&own[..until], loud).quiet(2.0).and_says(1.0 + at, &answer)
}

const QUESTION: &str = "Your mail to Sam is ready and I have put the pictures in. Shall I send it now, yes or no?";

/// The user need not wait until Glider has finished. "Yes, send it" counts although Glider has just used every
/// one of these words. Whatever is not clear is asked again, and never lost without a word.
#[test]
fn an_answer_over_gliders_voice_is_heard_or_asked_again() {
    let (mut heard, mut asked, mut missed, mut all) = (0, 0, 0, 0);
    let mut table = String::new();
    for (own, user) in [(ZIRA, MARK), ("Microsoft David", ZIRA), (MARK, "Microsoft David")] {
        for (loud, voice) in [(0.0, 1.0), (0.2, 1.0), (0.5, 1.0), (0.8, 1.0), (0.5, 0.5), (0.8, 0.4)] {
            for at in [0.35, 0.8] {
                let r = play(answered_too_early(own, loud, user, voice, at), vec![phrase("yes send it", 0.95)], true, Some(QUESTION), false);
                let (yes, again) = (finals(&r) == ["yes send it"], !r.asked.is_empty());
                // A soft voice under loud speakers may not be noticed at all. Then Glider does not even stop speaking.
                let nothing = !r.heard.iter().any(|h| matches!(h, Heard::Began { .. }));
                assert_eq!(
                    u8::from(yes) + u8::from(again) + u8::from(nothing),
                    1,
                    "{own} at {loud}, {user} at {voice}, {at}: lost without a word, or both: {:?} {:?}",
                    r.heard,
                    r.asked
                );
                assert!(!nothing || voice < 0.5, "{own} at {loud}, {user} at {voice}, {at}: not even noticed");
                all += 1;
                missed += usize::from(nothing);
                heard += usize::from(yes);
                asked += usize::from(again);
                table += &format!("{own} at {loud}, {user} at {voice} after {at}: {}\n", if yes { "heard" } else if again { "asked again" } else { "not noticed" });
            }
        }
    }
    println!("{table}{heard} of {all} heard at once, {asked} asked again, {missed} not noticed");
    assert!(heard * 10 >= all * 8, "{heard} of {all}");
}

/// The other way round, and this one must never fail: Glider's own "yes, send it" gets past the echo filter,
/// for every reason there is, and is not taken for the user's.
#[test]
fn gliders_own_yes_is_never_the_users() {
    let mut opened = 0;
    for own in [ZIRA, MARK, "Microsoft David"] {
        let before = speech(own, "Your mail to Sam is ready and I have put the pictures in.");
        let yes = speech(own, "Shall I say yes send it");
        let both: Vec<i16> = before.iter().chain(&vec![0; 14_400]).chain(&yes).copied().collect();
        let split = before.len() + 14_400;
        // The laptop is moved, so the room is suddenly another one.
        let mut moved = through_the_room(&both, 0.5);
        for (i, s) in moved.iter_mut().enumerate().skip(split) {
            let far = |d: usize, w: f32| i.checked_sub(d).and_then(|i| both.get(i)).map_or(0.0, |s| f32::from(*s) * w);
            *s = (far(2_900, 0.5) - far(3_700, 0.3) + far(6_000, 0.15)) as i16;
        }
        // Somebody turns the volume up.
        let mut louder = through_the_room(&both, 0.3);
        louder.iter_mut().skip(split).for_each(|s| *s = s.saturating_mul(3));
        // The speaker is too small for this and rattles.
        let rattles: Vec<i16> = through_the_room(&both, 2.5).iter().map(|s| (*s).clamp(-6_000, 6_000)).collect();
        // Wireless speakers are far too late for the echo filter.
        let late = |ms: usize| -> Vec<i16> { std::iter::repeat_n(0, 48 * ms).chain(through_the_room(&both, 0.6)).collect() };
        // Late, so the filter is no help, and then the volume goes up as well.
        let late_and = |times: f32| -> Vec<i16> {
            let split = split + 48 * 350;
            late(350).iter().enumerate().map(|(i, s)| if i < split { *s / 4 } else { (f32::from(*s) * times) as i16 }).collect()
        };
        // Windows gives no copy of what it plays, or only at the beginning.
        let plain = through_the_room(&both, 0.6);
        let cases: [(&str, Vec<i16>, Vec<i16>); 9] = [
            ("moved", moved, both.clone()),
            ("louder", louder, both.clone()),
            ("rattles", rattles, both.clone()),
            ("350 ms late", late(350), both.clone()),
            ("700 ms late", late(700), both.clone()),
            ("late, then twice as loud as before", late_and(0.5), both.clone()),
            ("late, then six times as loud", late_and(1.5), both.clone()),
            ("no copy", plain.clone(), Vec::new()),
            ("half a copy", plain, both[..split].to_vec()),
        ];
        for (name, mic, mut pc) in cases {
            let noise = fan(mic.len(), 90.0);
            pc.resize(mic.len(), 0);
            let room = Scene { mic: mic.iter().zip(noise).map(|(a, b)| a.saturating_add(b)).collect(), pc, silent_at: None };
            let r = play(room.quiet(1.0), vec![phrase("yes send it", 0.95); 9], true, Some("Your mail to Sam is ready and I have put the pictures in. Shall I say yes send it"), false);
            opened += usize::from(r.heard.iter().any(|h| matches!(h, Heard::Began { .. })));
            println!("{own}, {name}: {} takes, asked {:?}", r.heard.iter().filter(|h| matches!(h, Heard::Began { .. })).count(), r.asked);
            assert_eq!(finals(&r), Vec::<&str>::new(), "{own}, {name}: {:?}", r.heard);
            assert!(r.asked.len() <= 1, "it talks to itself: {:?}", r.asked);
        }
    }
    assert!(opened >= 9, "the echo filter stopped nearly all of them, so this proves little: {opened}");
}

/// Unclear words never allow anything, but they may hold something back.
#[test]
fn an_unclear_no_is_a_no() {
    let s = speech(MARK, "wait");
    let says = Some("I send it now. Say wait if you want to wait.");
    let r = play(Scene::default().quiet(1.0).says(&s).quiet(0.5), vec![phrase("wait", 0.95)], true, says, false);
    assert_eq!((finals(&r), r.asked.len()), (vec!["wait"], 0), "{:?}", r.heard);
}

/// Glider reads a page aloud, its own voice comes back, and the call writes down "Yes".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_call_does_not_take_gliders_voice_for_the_users() {
    let own = speech(ZIRA, "it says yes send it");
    let enough = (own.len() as f64 / 48_000.0 / 0.02) as usize;
    for (reads, is_heard) in [("Send this? It says: yes, send it.", false), ("What shall I do?", true)] {
        let p = Arc::new(Pretend { parts: Mutex::new(vec!["Yes, send it."]), enough, ..Default::default() });
        let (exact, own) = (p.exact(), own.clone());
        let r = tokio::task::spawn_blocking(move || {
            play_with(Scene::default().quiet(1.0).says(&own).quiet(1.0), vec![vec![done("is a guess")]], true, Some(reads), false, Some(Better::ChatGpt(exact)))
        })
        .await
        .unwrap();
        let yes = r.heard.iter().any(|h| matches!(h, Heard::Final { text, .. } if text == "Yes, send it."));
        assert_eq!(yes, is_heard, "{:?}", r.heard);
    }
}

#[test]
fn no_first_sound_is_lost() {
    /// Keeps everything the recogniser gets.
    struct Keeps(Arc<Mutex<Vec<i16>>>);
    impl Local for Keeps {
        fn hint(&mut self, _: &[&str], _: &Hint) {}
        fn begin(&mut self, _: u64) {}
        fn feed(&mut self, s: &[i16]) {
            self.0.lock().unwrap().extend_from_slice(s);
        }
        fn peek(&mut self) {}
        fn end(&mut self, _: bool) {}
        fn news(&mut self) -> Vec<Guess> {
            Vec::new()
        }
    }
    // "Focus" and "stop" begin with the soft sounds that are lost most easily.
    for word in ["focus on this", "stop", "how far", "thanks"] {
        let s = speech(ZIRA, word);
        let got = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(AtomicU64::new(0));
        let (over, is_over) = channel();
        let scene = Arc::new(Scene::default().quiet(1.0).says(&s).quiet(0.5));
        let (c, c2, g, s2) = (clock.clone(), clock.clone(), got.clone(), scene.clone());
        let voice = Voice::start(
            Options {
                mic: Mic::Open,
                clock: Arc::new(move || c.load(Ordering::SeqCst) as f64 / 1000.0),
                hearing: Hearing::default(),
                sound_in: Arc::new(move || Ok(Box::new(Tape { scene: s2.clone(), at: 0, clock: c2.clone(), over: over.clone(), live: false, shared: false }))),
                sound_out: Some(Arc::new(|| Ok(Box::new(Lips::default())))),
                local: Arc::new(move || Ok(Box::new(Keeps(g.clone())))),
                exact: None,
            },
            Arc::new(|_| {}),
        )
        .unwrap();
        is_over.recv_timeout(Duration::from_secs(60)).unwrap();
        drop(voice);
        let got = got.lock().unwrap().len() as f64 / 16_000.0;
        let all = s.len() as f64 / 48_000.0;
        assert!(got >= all + 0.1 && got < all + 0.9, "\"{word}\" takes {all:.2} s, the recogniser got {got:.2} s");
    }
}

/// Reads how much processor time the listening thread has used, in steps of 100 ns. Unlike a watch it does not
/// care how busy the PC is.
struct Meter(Arc<AtomicU64>, Tape);

impl Source for Meter {
    fn next(&mut self) -> Option<(Frame, Frame)> {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
        let mut t = [FILETIME::default(); 4];
        let [a, b, kernel, user] = &mut t;
        unsafe { GetThreadTimes(GetCurrentThread(), a, b, kernel, user).unwrap() };
        let ticks = |f: &FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
        self.0.store(ticks(&t[2]) + ticks(&t[3]), Ordering::SeqCst);
        self.1.next()
    }
    fn shared(&self) -> bool {
        false
    }
}

#[test]
fn the_speech_check_costs_nearly_nothing() {
    let clock = Arc::new(AtomicU64::new(0));
    let (over, is_over) = channel();
    let scene = Arc::new(Scene::default().quiet(600.0));
    let (c, c2) = (clock.clone(), clock.clone());
    let heard = Arc::new(Mutex::new(0));
    let h = heard.clone();
    let used = Arc::new(AtomicU64::new(0));
    let u = used.clone();
    let voice = Voice::start(
        Options {
            mic: Mic::Open,
            clock: Arc::new(move || c.load(Ordering::SeqCst) as f64 / 1000.0),
            hearing: Hearing::default(),
            sound_in: Arc::new(move || Ok(Box::new(Meter(u.clone(), Tape { scene: scene.clone(), at: 0, clock: c2.clone(), over: over.clone(), live: false, shared: false })))),
            sound_out: Some(Arc::new(|| Ok(Box::new(Lips::default())))),
            local: Arc::new(|| Ok(Box::new(Knows { answers: Vec::new(), piece: 0, out: Vec::new() }))),
            exact: None,
        },
        Arc::new(move |x| *h.lock().unwrap() += usize::from(!matches!(x, Heard::Level(_)))),
    )
    .unwrap();
    is_over.recv_timeout(Duration::from_secs(60)).unwrap();
    drop(voice);
    let share = used.load(Ordering::SeqCst) as f64 / 1e7 / 604.0 * 100.0;
    println!("ten minutes of a fan: {share:.3}% of one core, {} reports", heard.lock().unwrap());
    assert_eq!(*heard.lock().unwrap(), 0);
    assert!(share < 1.0, "{share}%");
}

/// A pretend Codex and a pretend far end of the call. The "model" writes down one part per sentence, as soon
/// as it has heard the quiet after it.
#[derive(Default)]
struct Pretend {
    asked: Mutex<Vec<(String, serde_json::Value)>>,
    ears: Mutex<Vec<Listener>>,
    /// What it will write down, part after part.
    parts: Mutex<Vec<&'static str>>,
    refuse: bool,
    /// So many packets with sound belong to the sentence.
    enough: usize,
    sound: Mutex<Vec<i16>>,
    closed: std::sync::atomic::AtomicBool,
}
type Listener = Arc<dyn Fn(&str, &serde_json::Value) + Send + Sync>;

impl Pretend {
    fn says(&self, method: &str, params: serde_json::Value) {
        let ears = self.ears.lock().unwrap().clone();
        ears.iter().for_each(|e| e(method, &params));
    }
    fn exact(self: &Arc<Self>) -> Exact {
        Exact { wire: Arc::new(PretendWire(self.clone())), peers: Arc::new(PretendWire(self.clone())) }
    }
    fn methods(&self) -> Vec<String> {
        self.asked.lock().unwrap().iter().map(|a| a.0.clone()).filter(|m| !m.starts_with("account")).collect()
    }
}

struct PretendWire(Arc<Pretend>);

#[async_trait::async_trait]
impl Wire for PretendWire {
    async fn ask(&self, method: &str, params: serde_json::Value) -> Result<serde_json::Value, ChatError> {
        use serde_json::json;
        self.0.asked.lock().unwrap().push((method.into(), params));
        match method {
            "thread/start" => Ok(json!({"thread": {"id": "ear"}})),
            "thread/realtime/start" if self.0.refuse => Err(ChatError::Money("You've hit your usage limit.".into())),
            "thread/realtime/start" => {
                let p = self.0.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    p.says("thread/realtime/sdp", json!({"threadId": "somebody else", "sdp": "wrong"}));
                    p.says("thread/realtime/sdp", json!({"threadId": "ear", "sdp": "answer"}));
                });
                Ok(json!({}))
            }
            "account/rateLimits/read" => {
                let used = if self.0.refuse { 100 } else { 20 };
                Ok(json!({"rateLimits": {"primary": {"usedPercent": used, "resetsAt": 4_000_000_000i64}}}))
            }
            _ => Ok(json!({})),
        }
    }
    fn listen(&self, to: Listener) -> Box<dyn Send + Sync> {
        self.0.ears.lock().unwrap().push(to);
        Box::new(())
    }
}

#[async_trait::async_trait]
impl Peers for PretendWire {
    async fn prepare(&self) -> Result<Arc<dyn Peer>> {
        Ok(Arc::new(PretendWire(self.0.clone())))
    }
}

#[async_trait::async_trait]
impl Peer for PretendWire {
    fn offer(&self) -> String {
        "offer".into()
    }
    async fn connect(&self, answer: &str) -> Result<()> {
        assert_eq!(answer, "answer");
        Ok(())
    }
    fn send(&self, sound: &[i16; 320]) {
        use serde_json::json;
        let mut all = self.0.sound.lock().unwrap();
        all.extend(sound);
        // The whole sentence, then 400 ms without a sound: write it down. On a busy PC there may be holes
        // in the middle, because the pretend microphone is late.
        let tail = &all[all.len().saturating_sub(6_400)..];
        let quiet = tail.iter().all(|s| *s == 0);
        if !quiet || all.chunks(320).filter(|c| c.iter().any(|s| *s != 0)).count() < self.0.enough {
            return;
        }
        let mut parts = self.0.parts.lock().unwrap();
        if parts.is_empty() {
            return;
        }
        let text = parts.remove(0);
        self.0.says("turn/started", json!({"threadId": "ear", "turn": {"id": "t1"}}));
        self.0.says("thread/realtime/transcript/delta", json!({"threadId": "ear", "role": "assistant", "delta": "Hello!"}));
        self.0.says("thread/realtime/transcript/delta", json!({"threadId": "ear", "role": "user", "delta": text}));
        self.0.says("thread/realtime/transcript/done", json!({"threadId": "ear", "role": "user", "text": text}));
    }
    fn is_over(&self) -> bool {
        false
    }
    fn close(&self) {
        self.0.closed.store(true, Ordering::SeqCst);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_a_call_the_words_are_exact() {
    let said = speech(MARK, "open priyas mail");
    let long = said.len() as f64 / 48_000.0;
    // Its edges come on top, and it may be sent a quarter faster.
    let enough = (long / 0.02) as usize;
    let p = Arc::new(Pretend { parts: Mutex::new(vec!["Open Priya's mail."]), enough, ..Default::default() });
    let exact = Better::ChatGpt(p.exact());
    let r = tokio::task::spawn_blocking(move || {
        play_with(Scene::default().quiet(1.0).says(&said).quiet(1.0), vec![vec![done("open free us male")]], true, None, false, Some(exact))
    })
    .await
    .unwrap();
    let last = r.heard.iter().find(|h| matches!(h, Heard::Final { .. })).expect("no words");
    assert!(matches!(last, Heard::Final { text, by: By::Call, .. } if text == "Open Priya's mail."), "{:?}", r.heard);
    assert!(r.heard.contains(&Heard::Door(Door::Opening)) && r.heard.contains(&Heard::Door(Door::Open)));
    assert_eq!(r.heard.iter().filter(|h| matches!(h, Heard::Final { .. } | Heard::Nothing { .. })).count(), 1);

    // The whole sentence went out with its edges, and nothing of the room before and after it.
    let sound = p.sound.lock().unwrap().clone();
    let sent = sound.chunks(320).filter(|c| c.iter().any(|s| *s != 0)).count() as f64 * 0.02;
    println!("{long:.2} s of speech, {sent:.2} s of sound sent");
    assert!(sent > long / 1.3 && sent < long + 0.75, "{sent} s of {long} s");

    for _ in 0..100 {
        if p.closed.load(Ordering::SeqCst) && p.methods().iter().any(|m| m == "thread/realtime/stop") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let asked = p.methods();
    assert_eq!(asked[..2], ["thread/start", "thread/realtime/start"]);
    assert!(asked.contains(&"turn/interrupt".into()), "{asked:?}");
    assert_eq!(asked.last().unwrap(), "thread/realtime/stop");
    let start = p.asked.lock().unwrap().iter().find(|a| a.0 == "thread/realtime/start").unwrap().1.clone();
    assert_eq!((start["version"].as_str(), start["transport"]["sdp"].as_str()), (Some("v3"), Some("offer")));
}

/// It was asleep, and "Glider" was the last word of a sentence of 17 seconds. All of it reaches the call.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_sentence_keeps_its_beginning() {
    let text = "take the second picture from the folder with the holiday photos and make it a little brighter and then put it into the \
                letter for my sister next to the part about the boat and write below it that we were all very tired but happy that evening and \
                then print the letter two times on the good paper and tell me when it is ready glider";
    let said = speech(MARK, text);
    let long = said.len() as f64 / 48_000.0;
    assert!(long > 14.0, "{long} s");
    let p = Arc::new(Pretend::default());
    let (clock, heard) = (Arc::new(AtomicU64::new(0)), Arc::new(Mutex::new(Vec::new())));
    let (over, _is_over) = channel();
    let scene = Arc::new(Scene::default().quiet(1.0).says(&said).quiet(1.0));
    let (c, c2, h) = (clock.clone(), clock, heard.clone());
    let answer = vec![Guess::Phrase { piece: 0, text: "glider".into(), sure: 0.95 }, done(text)];
    let voice = Voice::start(
        Options {
            mic: Mic::Open,
            clock: Arc::new(move || c.load(Ordering::SeqCst) as f64 / 1000.0),
            hearing: Hearing { catch_up: 1.5, passive: false, pc_too: true, awake_s: 75.0, ..Hearing::default() },
            sound_in: Arc::new(move || Ok(Box::new(Tape { scene: scene.clone(), at: 0, clock: c2.clone(), over: over.clone(), live: false, shared: false }))),
            sound_out: Some(Arc::new(|| Ok(Box::new(Lips::default())))),
            // A voice has short gaps. The name comes with the last piece, so every piece says it.
            local: Arc::new(move || Ok(Box::new(Knows { answers: vec![answer.clone()], piece: 0, out: Vec::new() }))),
            exact: Some(Better::ChatGpt(p.exact())),
        },
        Arc::new(move |x| h.lock().unwrap().push(x)),
    )
    .unwrap();
    // It is sent at most one and a half times as fast as life.
    let sent = || p.sound.lock().unwrap().chunks(320).filter(|c| c.iter().any(|s| *s != 0)).count() as f64 * 0.02;
    let (mut last, mut same) = (0.0, 0);
    while same < 20 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let now = sent();
        same = if now == last && now > 0.0 { same + 1 } else { 0 };
        last = now;
        assert!(!heard.lock().unwrap().iter().any(|h| matches!(h, Heard::Door(Door::Closed))) || now > long / 1.6, "the call broke after {now} s: {:?}", heard.lock().unwrap());
    }
    drop(voice);
    println!("{long:.1} s of speech, {last:.1} s of sound sent");
    assert!(last > long / 1.55, "{last} s of {long} s");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_call_breaks_nothing() {
    let p = Arc::new(Pretend { refuse: true, ..Default::default() });
    let said = speech(MARK, "open the second mail");
    let exact = Better::ChatGpt(p.exact());
    let r = tokio::task::spawn_blocking(move || {
        play_with(Scene::default().quiet(1.0).says(&said).quiet(1.0), vec![vec![done("open the second mail")]], true, None, false, Some(exact))
    })
    .await
    .unwrap();
    assert_eq!(finals(&r), ["open the second mail"], "{:?}", r.heard);
    assert!(r.heard.iter().any(|h| matches!(h, Heard::Door(Door::Limited { again: Some(_) }))));
    assert!(p.sound.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn asleep_no_program_is_asked_and_no_sound_leaves() {
    let p = Arc::new(Pretend::default());
    let said = speech(MARK, "I told him we should go to the beach");
    let exact = Better::ChatGpt(p.exact());
    let r = tokio::task::spawn_blocking(move || {
        play_with(Scene::default().quiet(0.5).says(&said).quiet(1.0), vec![vec![done("i told him")]], false, None, false, Some(exact))
    })
    .await
    .unwrap();
    assert_eq!(r.heard, []);
    assert!(p.asked.lock().unwrap().is_empty() && p.sound.lock().unwrap().is_empty());
}

#[test]
fn stop_is_heard_although_glider_has_just_said_it() {
    let s = speech(MARK, "stop");
    let says = Some("Say stop when you want me to stop.");
    let r = play(Scene::default().quiet(1.0).says(&s).quiet(0.5), vec![phrase("stop", 0.95)], true, says, false);
    assert_eq!(finals(&r), ["stop"], "{:?}", r.heard);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn turning_the_microphone_off_ends_the_call() {
    let p = Arc::new(Pretend::default());
    let (clock, heard) = (Arc::new(AtomicU64::new(0)), Arc::new(Mutex::new(Vec::new())));
    let (over, _is_over) = channel();
    let scene = Arc::new(Scene::default().quiet(60.0));
    let start = std::time::Instant::now();
    let (c, h) = (clock.clone(), heard.clone());
    let voice = Voice::start(
        Options {
            mic: Mic::Open,
            clock: Arc::new(move || start.elapsed().as_secs_f64()),
            hearing: Hearing::default(),
            sound_in: Arc::new(move || Ok(Box::new(Tape { scene: scene.clone(), at: 0, clock: c.clone(), over: over.clone(), live: true, shared: false }))),
            sound_out: Some(Arc::new(|| Ok(Box::new(Lips::default())))),
            local: Arc::new(|| Ok(Box::new(Knows { answers: Vec::new(), piece: 0, out: Vec::new() }))),
            exact: Some(Better::ChatGpt(p.exact())),
        },
        Arc::new(move |x| h.lock().unwrap().push(x)),
    )
    .unwrap();
    let has = |door: Door| heard.lock().unwrap().contains(&Heard::Door(door));
    let soon = async |door: Door| {
        for _ in 0..500 {
            if has(door.clone()) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    };
    voice.wake();
    assert!(soon(Door::Open).await);
    // Somebody asks for something that would keep the call open for ever.
    voice.mood(Mood { live: true, ..Mood::default() });
    voice.listen(false);
    assert!(soon(Door::Closed).await, "{:?}", heard.lock().unwrap());
    for _ in 0..200 {
        if p.closed.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(p.closed.load(Ordering::SeqCst), "sound went on");
    // Without a microphone nothing opens it again.
    let before = p.methods().iter().filter(|m| *m == "thread/realtime/start").count();
    voice.wake();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(p.methods().iter().filter(|m| *m == "thread/realtime/start").count(), before);
}
