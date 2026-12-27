//! The exact ear through Claude's own dictation. The engine of the user's Claude app runs out of sight, with its
//! voice typing on, and `addon/glider/ear` hands over what appears in its message box. It listens to the microphone by
//! itself, under the user's own sign-in, and dictation counts against no limit. Nothing is ever sent as a message.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use glider_link::console::{Console, Hidden};
use serde::Deserialize;

use crate::call::News;
use crate::hold;

const LOOK: Duration = Duration::from_millis(15);
/// It starts in about three seconds. On a PC that is completely busy twenty were measured.
const START: Duration = Duration::from_secs(90);
/// From the key to the recording.
const TAP: Duration = Duration::from_secs(5);
/// So long after a key that was lost it is pressed again.
const AGAIN: Duration = Duration::from_millis(400);
/// The last words come so long after the end at most.
const WRITE_UP: Duration = Duration::from_millis(1500);
/// By itself it stops after 60 s without a word and after ten minutes. A new start just before that, in a pause, loses
/// nothing, because it keeps the sound while it connects.
const SILENT: Duration = Duration::from_secs(50);
const LONG: Duration = Duration::from_secs(540);
/// Quiet, and no new word for so long: this part is complete.
const CALM: Duration = Duration::from_millis(450);
/// The same if the check for speech on this side has noticed nothing, so that it cannot say when the sentence ends.
const CALM_ALONE: Duration = Duration::from_millis(1100);
/// While the PC plays something, words are only the user's if somebody spoke close to the microphone so shortly before.
const NEAR: Duration = Duration::from_millis(3500);
/// The words of a video come so long after its last sound at most.
const PLAYED: Duration = Duration::from_secs(5);
/// On a busy PC words come late. Then they belong to what was said since the words before them.
const LATE: Duration = Duration::from_secs(1);
/// After so many failed starts in a row it gives up until it is asked again.
const FAILS: u32 = 3;
/// Then the next words may try again.
const AGAIN_S: f64 = 8.0;

const UNKNOWN: &str = "I can't hear you: Claude's dictation did not start. Please check the internet and the microphone.";
const SIGN_IN: &str = "I can't hear you yet: Claude Code needs you to sign in once. Open a terminal, type claude and follow it.";
const TRUST: &str = "I can't hear you yet: please open Claude in a folder that you trust, then start me again.";

/// Where the parts of it are.
#[derive(Clone, Debug)]
pub struct ByClaude {
    /// The engine of the user's Claude app.
    pub engine: PathBuf,
    /// The folder with the add-on's ear.
    pub addon: PathBuf,
    /// A folder that the user trusts already. Claude asks about every other one.
    pub folder: PathBuf,
}

impl ByClaude {
    fn hidden(&self, paper: &std::path::Path) -> Hidden {
        // It understands one language at a time. This is Claude's own setting for it.
        let voice = serde_json::json!({"voice": {"enabled": true, "mode": "tap", "autoSubmit": false}, "language": glider_core::settings::spoken().code}).to_string();
        let args = ["--model", "haiku", "--tools", "", "--strict-mcp-config", "--setting-sources", "", "--settings", &voice, "--plugin-dir"];
        Hidden {
            path: self.engine.clone(),
            args: args.map(String::from).into_iter().chain([self.addon.to_string_lossy().into_owned()]).collect(),
            env: vec![("GLIDER_EAR".into(), paper.to_string_lossy().into_owned())],
            without: "CLAUDE",
            folder: self.folder.clone(),
        }
    }
}

/// The engine, started before anybody needs it: that takes seconds, and after a press nobody wants to wait for them.
/// The microphone stays closed until the line is opened.
#[derive(Clone)]
pub struct Warm(Arc<Mutex<Option<(Line, Receiver<(u64, News)>)>>>);

impl ByClaude {
    pub fn warm(self) -> std::io::Result<Warm> {
        let (tell, news) = channel();
        let line = Line::new(self, tell)?;
        line.prepare();
        Ok(Warm(Arc::new(Mutex::new(Some((line, news))))))
    }
}

impl Warm {
    /// Only one can listen with it.
    pub(crate) fn take(&self) -> Option<(Line, Receiver<(u64, News)>)> {
        hold(&self.0).take()
    }
}

enum Order {
    Prepare,
    Open(u64),
    Close,
    /// Begin again, with the settings as they are now.
    Renew,
}

/// What the listening thread and the one here both look at.
#[derive(Default)]
struct Near {
    /// When somebody last spoke to Glider.
    spoke: Option<Instant>,
    /// The sentence ends here.
    ended: bool,
    /// When the PC last played a sound.
    played: Option<Instant>,
}

/// Are these words the user's, and not those of a video? The times are how long ago something was.
/// Nobody may be ignored in silence: without a sound from the PC every word comes from a person in the room, also if
/// our own check for speech has missed them.
fn is_theirs(spoke: Option<Duration>, played: Option<Duration>, before: Duration) -> bool {
    played.is_none_or(|p| p > PLAYED) || spoke.is_some_and(|s| s < NEAR || s < before + LATE)
}

/// The listening thread's side. Nothing here waits.
pub(crate) struct Line {
    orders: Sender<Order>,
    near: Arc<Mutex<Near>>,
    number: u64,
    is_on: bool,
    tell: Sender<(u64, News)>,
}

impl Line {
    pub fn new(by: ByClaude, tell: Sender<(u64, News)>) -> std::io::Result<Line> {
        let (orders, from) = channel();
        let near = Arc::<Mutex<Near>>::default();
        let paper = std::env::temp_dir().join(format!("glider-ear-{}.json", std::process::id()));
        let work = Work { by, paper, from, near: near.clone(), tell: tell.clone(), want: None, why: UNKNOWN, fails: 0, renew: false, has_told: false };
        std::thread::Builder::new().name("glider claude ear".into()).spawn(move || work.run())?;
        Ok(Line { orders, near, number: 0, is_on: false, tell })
    }

    pub fn prepare(&self) {
        _ = self.orders.send(Order::Prepare);
    }
    pub fn renew(&self) {
        _ = self.orders.send(Order::Renew);
    }
    pub fn is_on(&self) -> bool {
        self.is_on
    }
    pub fn number(&self) -> u64 {
        self.number
    }
    pub fn open(&mut self) {
        self.number += 1;
        self.is_on = true;
        self.feed();
        _ = self.orders.send(Order::Open(self.number));
    }
    pub fn close(&mut self) {
        if std::mem::take(&mut self.is_on) {
            _ = self.orders.send(Order::Close);
        }
    }
    /// It has its own microphone. That somebody speaks to Glider is all it has to know.
    pub fn feed(&self) {
        let mut near = hold(&self.near);
        (near.spoke, near.ended) = (Some(Instant::now()), false);
    }
    /// The PC plays something.
    pub fn played(&self) {
        hold(&self.near).played = Some(Instant::now());
    }
    pub fn mark(&self) {
        hold(&self.near).ended = true;
        _ = self.tell.send((self.number, News::Sent));
    }
}

/// What the add-on wrote down last.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
struct Paper {
    n: u64,
    text: String,
    wholes: u64,
    /// So often it had to empty the box, because the engine had put old words back.
    #[serde(default)]
    cleared: u64,
}

/// Turns the text of the box, which grows and is corrected, into pieces.
#[derive(Default)]
struct Reader {
    /// Everything that was handed on.
    told: String,
    /// The part up to here is finished.
    part: usize,
}

impl Reader {
    /// `mine` = false: the words are somebody else's and only passed over.
    fn read(&mut self, text: &str, mine: bool) -> Option<News> {
        if text == self.told {
            return None;
        }
        let news = match text.strip_prefix(self.told.as_str()) {
            Some(more) if self.part == self.told.len() => News::Piece(more.trim_start().into()),
            Some(more) => News::Piece(more.into()),
            // Earlier words were changed. The unfinished part is told as a whole.
            None => {
                let done = self.told[..self.part].split_whitespace().count();
                let part = after_words(text, done);
                self.part = text.len() - part.len();
                News::Done(part.trim().into())
            }
        };
        self.told = text.into();
        if !mine {
            self.part = self.told.len();
            return None;
        }
        if matches!(news, News::Done(_)) {
            self.part = self.told.len();
        }
        match &news {
            News::Piece(t) | News::Done(t) if t.is_empty() => None,
            _ => Some(news),
        }
    }

    /// The part that is being written is complete.
    fn finish(&mut self) -> Option<News> {
        let part = self.told[self.part..].trim().to_string();
        self.part = self.told.len();
        (!part.is_empty()).then_some(News::Done(part))
    }
}

/// What stands behind so many words.
fn after_words(text: &str, words: usize) -> &str {
    let mut rest = text;
    for _ in 0..words {
        rest = rest.trim_start();
        rest = &rest[rest.find(char::is_whitespace).unwrap_or(rest.len())..];
    }
    rest
}

struct Work {
    by: ByClaude,
    paper: PathBuf,
    from: Receiver<Order>,
    near: Arc<Mutex<Near>>,
    tell: Sender<(u64, News)>,
    /// The call that should be open.
    want: Option<u64>,
    /// The likely reason if it does not work.
    why: &'static str,
    fails: u32,
    renew: bool,
    /// The user was told what is wrong.
    has_told: bool,
}

/// Why one run of the engine ended.
enum End {
    /// Glider is over.
    Over,
    Broken,
}

impl Work {
    fn run(mut self) {
        while let Ok(order) = self.from.recv() {
            self.take(order);
            // It has not begun yet, so it begins with the new settings anyway.
            self.renew = false;
            while self.fails < FAILS {
                match self.listen() {
                    End::Over if std::mem::take(&mut self.renew) => {
                        glider_core::trail::note("  the ear starts again for another language");
                        continue;
                    }
                    End::Over => {
                        _ = std::fs::remove_file(&self.paper);
                        return;
                    }
                    End::Broken => self.fails += 1,
                }
                _ = std::fs::remove_file(&self.paper);
                // It begins anew by itself. Nobody has to hear of it, and nobody has to speak first.
                if self.fails < FAILS {
                    glider_core::trail::note("  the ear starts again");
                    continue;
                }
                if let Some(call) = self.want.take() {
                    if !std::mem::replace(&mut self.has_told, true) {
                        _ = self.tell.send((call, News::Trouble(self.why.into())));
                    }
                    _ = self.tell.send((call, News::Refused { reset: Some(AGAIN_S) }));
                }
            }
            self.fails = 0;
        }
    }

    fn take(&mut self, order: Order) {
        match order {
            Order::Prepare => {}
            Order::Open(n) => self.want = Some(n),
            Order::Close => self.want = None,
            Order::Renew => self.renew = true,
        }
    }

    /// Waits a moment, with an open ear for orders. False = Glider is over.
    fn rest(&mut self) -> bool {
        self.rest_for(LOOK)
    }

    fn rest_for(&mut self, long: Duration) -> bool {
        match self.from.recv_timeout(long) {
            Ok(order) => {
                self.take(order);
                !self.renew
            }
            Err(RecvTimeoutError::Timeout) => true,
            Err(RecvTimeoutError::Disconnected) => false,
        }
    }

    fn look(&self) -> Option<Paper> {
        // Half a paper is no paper. The next look sees all of it.
        serde_json::from_slice(&std::fs::read(&self.paper).ok()?).ok()
    }

    fn listen(&mut self) -> End {
        _ = std::fs::remove_file(&self.paper);
        let Ok(mut console) = self.by.hidden(&self.paper).start() else { return End::Broken };
        let (began, mut seen) = (Instant::now(), String::new());
        self.why = UNKNOWN;
        while self.look().is_none() {
            seen += &console.drawn();
            // Only the user may answer these.
            for (sign, why) in [("Trust this folder", TRUST), ("Select login method", SIGN_IN), ("Choose the text style", SIGN_IN)] {
                if seen.contains(sign) {
                    (self.why, self.fails) = (why, FAILS);
                    return End::Broken;
                }
            }
            if !self.rest() {
                return End::Over;
            }
            if console.is_gone() || began.elapsed() > START {
                return End::Broken;
            }
        }
        // The box appears a moment after the session.
        let ready = Instant::now();
        while ready.elapsed() < Duration::from_millis(400) {
            if !self.rest() {
                return End::Over;
            }
        }
        loop {
            // It may stand by for hours. An order wakes it at once.
            if self.want.is_none() && !self.rest_for(Duration::from_millis(500)) {
                return End::Over;
            }
            if console.is_gone() {
                return End::Broken;
            }
            if self.want.is_some()
                && let Err(end) = self.record(&mut console)
            {
                return end;
            }
        }
    }

    /// From the first key to the second.
    fn record(&mut self, console: &mut Console) -> Result<(), End> {
        let mut told = None;
        loop {
            let Some(call) = self.want else { return Ok(()) };
            self.start(console)?;
            if told != Some(call) {
                told = Some(call);
                _ = self.tell.send((call, News::Opened));
            }
            (self.fails, self.has_told) = (0, false);
            let (began, mut changed, mut reader, mut n) = (Instant::now(), Instant::now(), Reader::default(), 0);
            // Until the call changes, or it has to begin anew.
            while self.want == Some(call) {
                if !self.rest() {
                    return Err(End::Over);
                }
                if console.is_gone() {
                    return Err(End::Broken);
                }
                let (spoke, played, ended) = {
                    let near = hold(&self.near);
                    (near.spoke.map(|t| t.elapsed()), near.played.map(|t| t.elapsed()), near.ended)
                };
                if let Some(paper) = self.look().filter(|p| p.n != n) {
                    n = paper.n;
                    let mine = is_theirs(spoke, played, changed.elapsed());
                    if !mine && paper.text != reader.told {
                        glider_core::trail::note("  the ear: words while the PC plays something and nobody speaks here");
                    }
                    if paper.text != reader.told {
                        changed = Instant::now();
                    }
                    if let Some(news) = reader.read(&paper.text, mine) {
                        _ = self.tell.send((call, news));
                    }
                }
                let calm = changed.elapsed() > CALM && (ended || (changed.elapsed() > CALM_ALONE && spoke.is_none_or(|s| s > CALM_ALONE)));
                if calm && let Some(news) = reader.finish() {
                    _ = self.tell.send((call, news));
                }
                let is_old = changed.elapsed() > SILENT || began.elapsed() > LONG;
                if is_old && (ended || spoke.is_none_or(|s| s > NEAR)) {
                    break;
                }
            }
            self.end(console)?;
        }
    }

    fn start(&mut self, console: &mut Console) -> Result<(), End> {
        console.drawn();
        console.press(" ").map_err(|_| End::Broken)?;
        let (began, mut seen) = (Instant::now(), String::new());
        let (mut cleared, mut pressed) = (self.look().unwrap_or_default().cleared, Instant::now());
        while !seen.contains("REC") {
            if !self.rest() {
                return Err(End::Over);
            }
            if console.is_gone() || began.elapsed() > TAP {
                return Err(End::Broken);
            }
            seen += &console.drawn();
            // The key only counts in an empty box. If something stood in it, the key was a letter like any other.
            let paper = self.look().unwrap_or_default();
            if pressed.elapsed() > AGAIN && !seen.contains("REC") && (paper.cleared != cleared || !paper.text.is_empty()) {
                let empty = if paper.text.is_empty() { "" } else { "\x15" };
                console.press(empty).map_err(|_| End::Broken)?;
                std::thread::sleep(Duration::from_millis(60));
                console.press(" ").map_err(|_| End::Broken)?;
                (cleared, pressed) = (paper.cleared, Instant::now());
            }
        }
        Ok(())
    }

    /// The second key, and an empty box for the next time.
    fn end(&mut self, console: &mut Console) -> Result<(), End> {
        let before = self.look().map_or(0, |p| p.wholes);
        console.press(" ").map_err(|_| End::Broken)?;
        let (began, mut asked) = (Instant::now(), false);
        loop {
            if !self.rest() {
                return Err(End::Over);
            }
            let paper = self.look().unwrap_or_default();
            // It tries to send what was said, which the add-on refuses. One or two words it leaves standing.
            if paper.wholes > before && paper.text.is_empty() && began.elapsed() > Duration::from_millis(300) {
                return Ok(());
            }
            if began.elapsed() > WRITE_UP {
                if paper.text.is_empty() {
                    return Ok(());
                }
                if !std::mem::replace(&mut asked, true) {
                    console.press("\r").map_err(|_| End::Broken)?;
                }
            }
            if console.is_gone() || began.elapsed() > WRITE_UP * 3 {
                return Err(End::Broken);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(steps: &[&str]) -> Vec<News> {
        let mut r = Reader::default();
        steps.iter().filter_map(|t| if *t == "." { r.finish() } else { r.read(t, true) }).collect()
    }

    #[test]
    fn nobody_is_ignored_unless_a_video_plays() {
        let s = |n: f32| Some(Duration::from_secs_f32(n));
        let ago = Duration::from_secs_f32;
        // The PC is silent: every word counts, also if nobody was noticed.
        assert!(is_theirs(None, None, ago(1.0)) && is_theirs(s(60.0), s(9.0), ago(1.0)));
        // A video plays and nobody speaks.
        assert!(!is_theirs(None, s(0.1), ago(0.4)) && !is_theirs(s(20.0), s(0.1), ago(0.4)));
        // The user speaks over it.
        assert!(is_theirs(s(0.3), s(0.1), ago(0.4)));
        // The PC is so busy that the words come eight seconds later.
        assert!(is_theirs(s(8.0), s(0.1), ago(11.0)));
    }

    #[test]
    fn words_come_one_by_one() {
        let piece = |t: &str| News::Piece(t.into());
        assert_eq!(
            all(&["open", "open Gmail", "open Gmail", ".", "open Gmail and", "open Gmail and write", "."]),
            [piece("open"), piece(" Gmail"), News::Done("open Gmail".into()), piece("and"), piece(" write"), News::Done("and write".into())]
        );
    }

    #[test]
    fn a_corrected_word_replaces_only_the_open_part() {
        let mut r = Reader::default();
        r.read("open g mail", true);
        assert_eq!(r.read("open Gmail", true), Some(News::Done("open Gmail".into())));
        r.read("open Gmail right a", true);
        assert_eq!(r.read("open Gmail. Write a mail", true), Some(News::Done("Write a mail".into())));
        assert_eq!(r.read("open Gmail. Write a mail now", true), Some(News::Piece("now".into())));
    }

    #[test]
    fn words_of_a_video_are_passed_over() {
        let mut r = Reader::default();
        assert_eq!(r.read("welcome back to the show", false), None);
        assert_eq!(r.finish(), None);
        assert_eq!(r.read("welcome back to the show stop", true), Some(News::Piece("stop".into())));
        assert_eq!(r.finish(), Some(News::Done("stop".into())));
    }

    #[test]
    fn an_emptied_box_begins_anew() {
        let mut r = Reader::default();
        r.read("one two", true);
        r.finish();
        assert_eq!(r.read("", true), None);
        assert_eq!(r.read("three", true), Some(News::Piece("three".into())));
    }
}
