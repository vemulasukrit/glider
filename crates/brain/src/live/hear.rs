//! What the user says: when a sentence may start something, when it answers a question, when it
//! changes the task, and when everything must hold still.

use glider_core::{By, Heard, Placed, Show, Status, Take};
use tokio::time::Duration;

use super::{From, Handled, Job, Live, Msg, Much, Phase, Speech, Sure, Task, Undone, Words};
use crate::consent::{Answer, Words as Said};
use crate::instant::{Known, first_order, is_dangling, is_stop, known, may_start_early, wants_clear, wants_rest};
use crate::lines::{Line, Reach};
use crate::meant::{Around, Meant, State, meant};
use crate::mind::{Over, Seen};
use crate::named;
use crate::signs::Signs;
use crate::talk::Letter;
use crate::times;
use crate::words::plain;

/// Said at the end of a wish these words change nothing about it.
/// Not "to me": "send it" and "send it to me" are two wishes.
const FILLER: [&str; 9] = ["please", "now", "okay", "ok", "thanks", "glider", "yeah", "um", "uh"];
/// More letters than this at once were not typed by hand.
pub(super) const PASTED: usize = 400;
/// If nobody understood the words after so long, a held step is not done but asked about.
const UNHEARD: Duration = Duration::from_secs(3);
/// A list of controls this old is read again before a new task begins, in seconds.
const STALE: f64 = 0.7;
/// Nobody waits longer than this for the screen to be read, if he is still in the same window.
const READING: Duration = Duration::from_millis(250);
/// A list older than this, in seconds, is no help even then.
const STILL_GOOD: f64 = 20.0;
/// Who stops in the middle of a sentence gets so long to go on.
const HALF: Duration = Duration::from_millis(1800);
/// What was said longer ago than this has nothing to do with the words now, in seconds.
const NEARBY: f64 = 20.0;
/// People talk in this room. For so long only clear words count, or every sentence would cost a question.
const COMPANY: f64 = 180.0;
/// Who has just said something to Glider and goes on so soon still speaks to it, in seconds.
const GOES_ON: f64 = 5.0;
/// Unused for so long it goes to sleep, whatever else is said in the room.
const UNUSED: Duration = Duration::from_secs(300);

/// The ear writes a full stop only behind a whole sentence, so nobody has to wait for silence as well.
fn is_closed(text: &str) -> bool {
    let end = text.trim_end();
    end.ends_with(['.', '!', '?', '।']) && !end.ends_with("..") && !is_dangling_end(end)
}

/// "Send it to Dr." and "open the ." are no ends.
fn is_dangling_end(text: &str) -> bool {
    const SHORT: [&str; 14] = ["dr", "mr", "mrs", "ms", "st", "vs", "etc", "e.g", "i.e", "no", "the", "a", "to", "and"];
    plain(text).split(' ').next_back().is_none_or(|w| SHORT.contains(&w))
}

impl Live {
    pub(super) fn heard(&mut self, h: Heard) {
        match h {
            Heard::Began { take, at } => {
                // Asleep it reports nothing, so somebody has called it.
                if std::mem::take(&mut self.dozing) || self.used == f64::MIN {
                    self.body().face.dozing(false);
                    self.is_used();
                }
                // From here on nothing lasting begins until these words are understood.
                self.speech = Some(Speech { take, at, ended: false, beat: 0, clear_yes: false, lost: false });
                self.get_ready();
            }
            Heard::Ended { take, .. } => {
                if let Some(speech) = self.speech.as_mut().filter(|s| s.take == take) {
                    speech.ended = true;
                }
                self.still_speaking(take);
            }
            // It has done its work already. Only its end can bring anything new.
            Heard::Draft { take, .. } | Heard::Phrase { take, .. } | Heard::Words { take, .. } if self.handled.as_ref().is_some_and(|h| h.take == take) => {
                self.still_speaking(take);
            }
            Heard::Draft { take, text, agreed, .. } => {
                self.still_speaking(take);
                self.show_words(&text, false);
                if agreed && may_start_early(&text) {
                    self.early(take, text, Sure::Draft);
                }
            }
            Heard::Phrase { take, text, sure, .. } => {
                self.still_speaking(take);
                self.phrase(take, text, sure);
            }
            Heard::Words { take, text, calm, .. } => {
                self.still_speaking(take);
                self.show_words(&text, false);
                if is_stop(&text) {
                    self.stop_by(Some(take));
                } else if calm || is_closed(&text) {
                    self.early(take, text, Sure::Calm);
                } else if self.task.is_none() && may_start_early(&format!("please please {text}")) && crate::reflex::is_quick(&text, &self.scene, self.has_pc()) {
                    self.early(take, text, Sure::Loose);
                } else if may_start_early(&text) && !self.first_step(take, &text) {
                    let is_known = matches!(known(&text, &self.scene, self.has_pc()), Some(Known::Lines(_)));
                    if is_known || self.task.is_some() || !is_dangling(&text) {
                        self.early(take, text, Sure::Loose);
                    }
                }
            }
            Heard::Final { take, text, by, .. } => {
                self.show_words(&text, false);
                self.by_voice = true;
                let sure = if by == By::Local { Sure::Local } else { Sure::Exact };
                // A clear yes only counts together with the sentence it belongs to.
                let speech = self.speech.take_if(|s| s.take <= take).filter(|s| s.take == take);
                (self.clear_yes, self.spoken_at) = (speech.as_ref().is_some_and(|s| s.clear_yes), speech.map(|s| s.at));
                match self.what_is_new(take, text.clone()) {
                    Some(text) => self.listen(text, sure, take),
                    // It is done already.
                    None => self.body().face.heard(&text, true),
                }
                (self.clear_yes, self.spoken_at) = (false, None);
                self.release();
            }
            Heard::Nothing { take } => {
                self.speech.take_if(|s| s.take <= take);
                self.pending.retain(|p| p.take != Some(take));
                // It was noise after all, so nobody asked for what was started early.
                if self.task.as_ref().is_some_and(|t| t.take == Some(take) && t.sure < Sure::Local) {
                    self.halt();
                    self.end(Over::Stopped);
                    self.status(Status::Idle);
                }
                self.release();
            }
            Heard::Sound { what, .. } => {
                // Nobody listens if there is no rule for it.
                let _ = self.runner.sounds.send(what);
            }
            Heard::Used { seconds } => self.runner.mind.talked(seconds),
            Heard::Trouble(what) => {
                if self.task.is_none() {
                    self.status(Status::Trouble { what, fix: String::new() });
                } else {
                    self.body().face.saying(&what);
                }
            }
            Heard::Level(_) | Heard::Door(_) => {}
        }
    }

    /// A whole sentence. Not everything that is said in a room is meant for Glider.
    fn listen(&mut self, text: String, sure: Sure, take: Take) {
        let now = self.now();
        let half = self.half.take().filter(|(_, _, at)| now - at <= HALF.as_secs_f64() + 1.0);
        let text = half.map_or(text.clone(), |(_, half, _)| format!("{} {text}", half.trim_end_matches(['.', '…', ',', ' '])));
        if is_stop(&text) {
            self.body().face.heard(&text, true);
            return self.words(Words { text, sure, take: Some(take), unsure: false });
        }
        // "I'm done with you" sounds like talk with somebody else, and is not.
        let judged = match self.judge(&text) {
            _ if wants_rest(&text) => Meant::Clear,
            _ if self.task.is_none() && self.notice.answer(&text, now).is_some() => Meant::Clear,
            // It sounds unfinished, but the ear has put a full stop behind it: the model decides.
            Meant::Unfinished if is_closed(&text) && text.split_whitespace().count() >= 6 => Meant::Unsure,
            other => other,
        };
        // Talk with somebody else does not belong into the chat.
        self.unshown = (judged != Meant::Others).then(|| text.clone());
        if judged == Meant::Clear {
            self.show_late();
        }
        self.talk_nearby.retain(|(_, _, at)| now - at <= NEARBY);
        // The ear begins a new sentence with a capital, and ends a whole one with a full stop.
        let is_rest = text.starts_with(char::is_lowercase) && !self.talk_nearby.last().is_some_and(|(before, ..)| is_closed(before));
        self.talk_nearby.push((text.clone(), judged, now));
        self.not_for_us.retain(|at| now - at <= COMPANY);
        if judged == Meant::Clear {
            self.not_for_us.clear();
            self.body().talk.for_us(take);
        }
        // While it works, or when people talk here, the smallest model listens first. Else the one that does the work
        // hears it at once, because most who speak alone near their PC speak to it.
        let is_own_take = self.task.as_ref().is_some_and(|t| t.take == Some(take));
        let goes_on = is_rest && now - self.ours_at <= GOES_ON;
        let asks_first = !self.not_for_us.is_empty() || self.task.is_some() && !goes_on;
        if !matches!(judged, Meant::Others | Meant::Unfinished) && !(judged == Meant::Unsure && asks_first) {
            self.ours_at = now;
        }
        match judged {
            Meant::Unsure if asks_first && !is_own_take && !self.is_asking() => self.ask_whom(Words { text, sure, take: Some(take), unsure: true }),
            Meant::Clear => self.words(Words { text, sure, take: Some(take), unsure: false }),
            Meant::Unsure => self.words(Words { text, sure, take: Some(take), unsure: true }),
            Meant::Unfinished => {
                // It allows nothing yet, but a "no" in it counts already.
                self.weigh(&Words { text: text.clone(), sure: Sure::Local, take: None, unsure: true }, false, false);
                let id = self.next();
                self.half = Some((id, text, now));
                self.drop_early(take);
                self.beside(async move {
                    tokio::time::sleep(HALF).await;
                    Msg::GoesOn { id }
                });
            }
            Meant::Others => self.not_ours(take, &text, "code"),
        }
    }

    /// These words were for somebody else, so nothing comes of them.
    fn not_ours(&mut self, take: Take, text: &str, by: &str) {
        // What was heard stands in the line before this one.
        glider_core::trail::note(&format!("for somebody else, says {by} ({} words)", text.split_whitespace().count()));
        let now = self.now();
        self.not_for_us.push(now);
        self.warm_judge();
        if let Some(last) = self.talk_nearby.iter_mut().rev().find(|(t, _, _)| t == text) {
            last.1 = Meant::Others;
        }
        self.unshown = None;
        self.body().face.heard("", true);
        self.body().talk.not_for_us(take);
        self.drop_early(take);
        self.release();
    }

    /// Its program needs most of a second to start, so it starts as soon as it may be needed.
    pub(super) fn warm_judge(&mut self) {
        if self.judge.as_ref().is_none_or(crate::whom::Judge::is_long) {
            self.judge = crate::whom::Judge::open(&self.open_chat, &self.quick_lane());
        }
    }

    /// The work goes on meanwhile. A "don't" in it holds back what cannot be undone at once.
    fn ask_whom(&mut self, words: Words) {
        self.weigh(&words, false, false);
        if let Some(take) = words.take {
            self.drop_early(take);
        }
        self.warm_judge();
        let Some(judge) = &self.judge else { return self.whom(words, None) };
        let now = self.now();
        let glider = match &self.task {
            Some(task) => format!("is working on: {}{}", task.said.join(" / "), if task.told.is_empty() { String::new() } else { format!(". It said: {}", task.told) }),
            None => self.diary.last().filter(|p| now - p.at < 60.0).map(|p| format!("has just done, {:.0} s ago: {}{}", now - p.at, p.said, if p.told.is_empty() { String::new() } else { format!(". It said: {}", p.told) })).unwrap_or_default(),
        };
        let who = |m: Meant| match m {
            Meant::Clear => Some(true),
            Meant::Others => Some(false),
            _ => None,
        };
        let old = self.talk_nearby.len().saturating_sub(1);
        let before = self.talk_nearby[old.saturating_sub(5)..old].iter().map(|(t, m, at)| (t.clone(), who(*m), now - at)).collect();
        let window = self.scene.window.as_ref().map(|w| w.title.clone()).unwrap_or_default();
        let asked = judge.ask(crate::whom::Moment { glider, window, before }, words.text.clone());
        self.beside(async move { Msg::Whom { for_us: asked.await, words } });
    }

    pub(super) fn whom(&mut self, words: Words, for_us: Option<bool>) {
        let take = words.take.unwrap_or_default();
        match for_us {
            Some(true) => {
                glider_core::trail::note("for Glider, says the small model");
                self.body().talk.for_us(take);
                self.not_for_us.clear();
                self.ours_at = self.now();
                if let Some(last) = self.talk_nearby.iter_mut().rev().find(|(t, _, _)| *t == words.text) {
                    last.1 = Meant::Clear;
                }
                self.unshown = Some(words.text.clone());
                self.show_late();
                self.words(words);
            }
            Some(false) => self.not_ours(take, &words.text, "the small model"),
            // The small model did not answer. Without a task the one that does the work decides, and nothing is lost.
            None if self.task.is_none() => self.words(words),
            // Else the work goes on, and the model hears of it with the next message.
            None => {
                glider_core::trail::note("nobody could tell whom that was for");
                if let Some(task) = &mut self.task {
                    task.letter.words.push(("HEARD", words.text));
                }
                self.release();
            }
        }
    }

    /// Nobody asked Glider for what it began while this was being said.
    fn drop_early(&mut self, take: Take) {
        self.pending.retain(|p| p.take != Some(take));
        if self.task.as_ref().is_some_and(|t| t.take == Some(take) && t.sure < Sure::Local) {
            self.halt();
            self.end(Over::Stopped);
            self.status(Status::Idle);
        }
    }

    /// The user has said nothing more. Perhaps it was all that he wanted to say, so the model hears it.
    pub(super) fn goes_on(&mut self, id: u64) {
        let Some((_, text, _)) = self.half.take_if(|h| h.0 == id) else { return };
        // A question that is open goes on waiting for its answer.
        if !self.is_asking() && text.split_whitespace().count() > 2 {
            self.words(Words { text, sure: Sure::Local, take: None, unsure: true });
        }
        self.release();
    }

    fn is_asking(&self) -> bool {
        self.step.as_ref().is_some_and(|s| matches!(s.phase, Phase::Asking { .. } | Phase::Question { .. }))
    }

    fn judge(&self, text: &str) -> Meant {
        let now = self.now();
        let question = self.step.as_ref().filter(|_| self.is_asking()).map(|s| match &s.job.line {
            Line::Ask { text, choices } => format!("{text} {}", choices.join(" ")),
            line => format!("{} {line}", self.consent.asks_about()),
        });
        let (state, about) = match (question, &self.task) {
            (Some(question), _) => (State::Asking, question),
            (None, Some(task)) => (State::Working, task.said.join(" ")),
            _ if now - self.ended_at <= NEARBY => (State::Answered, self.diary.last().map(|p| format!("{} {}", p.said, p.told)).unwrap_or_default()),
            _ if self.paused || !self.rules.is_empty() => (State::Working, String::new()),
            _ => (State::Idle, String::new()),
        };
        let before: Vec<(String, Meant)> = self.talk_nearby.iter().filter(|(_, _, at)| now - at <= NEARBY).map(|(t, m, _)| (t.clone(), *m)).collect();
        // Whatever answers the question is meant for it, unless somebody else has just asked something.
        let said = Said::spoken(text, now);
        let answer = match self.step.as_ref().map(|s| (&s.phase, &s.job.line)) {
            Some((Phase::Question { .. }, Line::Ask { text, .. })) => self.consent.peek_answer(text, &said),
            Some((Phase::Asking { .. }, _)) => self.consent.peek(&said),
            _ => Answer::Unclear,
        };
        let judged = meant(text, &Around { state, about: &about, before: &before });
        if answer != Answer::Unclear && judged != Meant::Others && !crate::meant::is_talk_nearby(text, &before) {
            return Meant::Clear;
        }
        // "Scroll down", "louder", "open Chrome": code knows what to do, so it is clear.
        let is_known = matches!(known(text, &self.scene, self.has_pc()), Some(k) if k != Known::Nothing);
        // A new order while an open question waits: whoever asks for something is not talking to the room. A card that
        // waits for a yes stays strict.
        let is_open_question = self.step.as_ref().is_some_and(|s| matches!(s.phase, Phase::Question { .. }));
        // "Don't save any of those", while a window asks just that.
        let is_known = is_known || self.is_about_a_button(text);
        // "Save it or discard it?" - "Discard all of it."
        let takes_up = is_open_question && judged == Meant::Unsure && state == State::Asking && takes_up(text, &about);
        let is_known = is_known || takes_up || is_open_question && crate::reflex::beginning(text, &self.scene, self.has_pc()).is_some();
        if judged == Meant::Unsure && is_known && (state != State::Asking || is_open_question) && !crate::meant::is_talk_nearby(text, &before) { Meant::Clear } else { judged }
    }

    /// Voice says "ended" at every pause, and the user may go on in the same take: "send it to
    /// Maya ... no wait, don't". So the time without understanding begins anew with every report.
    fn still_speaking(&mut self, take: Take) {
        let Some(speech) = self.speech.as_mut().filter(|s| s.take == take) else { return };
        speech.beat += 1;
        let beat = speech.beat;
        if speech.ended {
            self.beside(async move {
                tokio::time::sleep(UNHEARD).await;
                Msg::Unheard { take, beat }
            });
        }
    }

    /// "Stop" by voice. The same word is reported once more at the end of the sentence, and must not
    /// count twice: a second stop also ends the rules.
    fn stop_by(&mut self, take: Option<Take>) {
        if take.is_some() {
            self.by_voice = true;
        }
        self.stop_all();
        self.handled = take.map(|take| Handled { take, words: None });
    }

    /// The whole sentence is there, but a part of it may have done its work already. Gives back what is
    /// still to be done.
    fn what_is_new(&mut self, take: Take, text: String) -> Option<String> {
        let Some(handled) = self.handled.take_if(|h| h.take <= take).filter(|h| h.take == take) else { return Some(text) };
        match handled.words {
            // "Undo" and "undo that" are the same wish.
            Some(old) => {
                let has_pc = self.has_pc();
                (known(&old, &self.scene, has_pc) != known(&text, &self.scene, has_pc)).then_some(text)
            }
            // "Stop the music" is a wish of its own.
            None if known(&text, &self.scene, self.has_pc()).is_some_and(|k| k != Known::Nothing) => Some(text),
            None => behind_stop(&text),
        }
    }

    /// Now it is clear that these words were for Glider.
    pub(super) fn show_late(&mut self) {
        if let Some(text) = self.unshown.take() {
            self.body().face.heard(&text, true);
        }
    }

    fn show_words(&self, text: &str, finished: bool) {
        self.body().face.heard(text, finished);
        // The user speaks, so Glider is quiet.
        if !text.is_empty() && self.body().talk.is_speaking() {
            self.body().talk.hush();
        }
    }

    fn phrase(&mut self, take: Take, text: String, sure: f32) {
        if is_stop(&text) && sure >= 0.5 {
            self.stop_by(Some(take));
            return;
        }
        if sure < 0.8 {
            return;
        }
        let is_yes = self.consent.peek(&Said::spoken(&text, self.now())) == Answer::Yes;
        if let Some(speech) = self.speech.as_mut().filter(|s| s.take == take && is_yes) {
            speech.clear_yes = true;
        }
        let asks = self.step.as_ref().is_some_and(|s| matches!(s.phase, Phase::Asking { .. } | Phase::Question { .. }));
        let is_command = matches!(known(&text, &self.scene, self.has_pc()), Some(k) if k != Known::Nothing);
        if !asks && is_command {
            self.early(take, text, Sure::Calm);
        }
    }

    /// Begins before the sentence is over. Only for a new task: a running one waits for the end.
    fn early(&mut self, take: Take, text: String, sure: Sure) {
        // "Open photo": it may be "open photo shop" in a moment, and "search for red" goes on as well.
        // "Can you scroll" would go down, and "up" is on its way.
        let grows = match known(&text, &self.scene, self.has_pc()) {
            Some(Known::Lines(l)) => l.iter().any(|l| matches!(l, Line::Open { .. } | Line::Set { .. } | Line::Type { .. } | Line::Scroll { .. })) && !crate::reflex::is_quick(&text, &self.scene, self.has_pc()),
            Some(_) => true,
            // "Play blinding lights on": code knows how it may go on, and no model has to guess.
            None => self.task.is_none() && crate::reflex::may_be_known(&text),
        };
        if grows && sure < Sure::Calm {
            return;
        }
        if wants_rest(&text) {
            // Only the whole sentence tells who shall sleep.
            return;
        }
        let judged = self.judge(&text);
        // "Make it, you know": he is only looking for the word.
        let sure = if judged == Meant::Unfinished { sure.min(Sure::Loose) } else { sure };
        match &self.task {
            None if !text.trim().is_empty() && self.pending.is_empty() => {
                self.by_voice = true;
                // A short word like "yes" is no reason to begin anything, and neither is talk with others.
                // "I want you to" is no order yet, and a model that hears it can only guess.
                let is_alone = self.not_for_us.is_empty() && self.now() - self.ended_at > NEARBY;
                // Right after an answer half a sentence like "okay so anyway" may still turn to anybody. Only what is an
                // order by itself begins then.
                let before: Vec<(String, Meant)> = self.talk_nearby.iter().map(|(t, m, _)| (t.clone(), *m)).collect();
                let is_plain = || known(&text, &self.scene, self.has_pc()).is_some() || meant(&text, &Around { state: State::Idle, about: "", before: &before }) == Meant::Clear;
                let is_order = if is_alone { sure > Sure::Loose || judged == Meant::Clear } else { judged == Meant::Clear && is_plain() };
                // The model has already said that this sentence is not for it. Only the whole of it may be worth another question.
                let is_passed = self.passed == Some(take) && known(&text, &self.scene, self.has_pc()).is_none();
                if is_order && !is_passed && known(&text, &self.scene, self.has_pc()) != Some(Known::Nothing) && judged != Meant::Others && self.half.is_none() {
                    self.words(Words { text, sure, take: Some(take), unsure: judged == Meant::Unsure });
                }
            }
            Some(task) if task.take == Some(take) => self.same_take(Words { text, sure, take: Some(take), unsure: false }),
            _ => {}
        }
    }

    /// "Open gmail and write ...": gmail opens while the rest is still being said. No model is needed for that,
    /// and the model finds it open when it gets the whole sentence.
    fn first_step(&mut self, take: Take, text: &str) -> bool {
        if self.task.is_some() || !self.pending.is_empty() || self.half.is_some() || self.is_asking() || self.paused {
            return false;
        }
        let opened = first_order(text).and_then(|first| known(first, &self.scene, self.has_pc()));
        let lines = match opened {
            Some(Known::Lines(lines)) if matches!(lines[..], [Line::Open { .. }]) => lines,
            _ => match crate::reflex::beginning(text, &self.scene, self.has_pc()) {
                Some(lines) => lines,
                None => return false,
            },
        };
        if self.judge(text) == Meant::Others {
            return false;
        }
        self.by_voice = true;
        self.new_task(Words { text: text.into(), sure: Sure::Loose, take: Some(take), unsure: false }, Some(Known::Lines(lines)), true);
        if let Some(task) = &mut self.task {
            // It is only the beginning. What comes behind it is for the model.
            task.known = false;
            task.waits = true;
        }
        self.pump();
        true
    }

    pub(super) fn has_pc(&self) -> bool {
        self.cards.has_tool("pc")
    }

    /// New words. If the list of controls is old, it is read first: "click Save" needs to know
    /// what is there.
    pub(super) fn words(&mut self, words: Words) {
        if words.text.trim().is_empty() {
            return;
        }
        if is_stop(&words.text) {
            // This is the last report of a sentence, or it was typed.
            self.stop_by(None);
            return;
        }
        // A better version of words that still wait for the screen.
        self.pending.retain(|p| p.take.is_none() || p.take != words.take);
        let is_new = self.task.is_none();
        if is_new && (self.scene_stale || self.now() - self.scene_at > STALE || self.may_be_offered(&words.text)) && !crate::reflex::needs_no_look(&words.text, &self.scene, self.has_pc()) {
            self.pending.push(words);
            self.glance();
            self.beside(async {
                tokio::time::sleep(READING).await;
                Msg::ReadsSlowly
            });
        } else {
            self.understand(words);
        }
    }

    /// The user is in the same window as a moment ago, so the list from then will do: every step looks for its own
    /// control again anyway.
    pub(super) fn go_without_reading(&mut self) {
        if self.pending.is_empty() || self.now() - self.scene_at > STILL_GOOD || !self.is_same_window() {
            return;
        }
        // To take something back needs to see what is there now.
        let (wait, go): (Vec<Words>, Vec<Words>) = std::mem::take(&mut self.pending).into_iter().partition(|w| self.may_be_offered(&w.text));
        self.pending = wait;
        for words in go {
            self.understand(words);
        }
    }

    pub(super) fn understand(&mut self, words: Words) {
        if words.unsure && self.is_asking() {
            return self.overhear(words);
        }
        if self.answers_question(&words) {
            return;
        }
        if self.task.as_ref().is_some_and(|t| t.take.is_some() && t.take == words.take) {
            self.same_take(words);
            return;
        }
        if self.paused && self.answers_pause(&words.text) {
            return;
        }
        if self.task.is_none()
            && let Some(taken) = self.notice.answer(&words.text, self.now())
        {
            let now = self.now();
            self.notice.close(&taken, now);
            self.body().face.saying("");
            self.handled = words.take.map(|take| Handled { take, words: Some(words.text.clone()) });
            if taken == crate::notice::Taken::Yes {
                // He agreed to a look and to nothing more, so the text on the screen is no wish of his.
                self.new_task(Words { text: "Look into the problem that is on the screen now".into(), take: None, ..words }, None, true);
                self.pump();
            }
            return;
        }
        if self.drawn && wants_clear(&words.text) {
            self.handled = words.take.map(|take| Handled { take, words: Some(words.text) });
            return self.clear_drawings();
        }
        let mut what = known(&words.text, &self.scene, self.has_pc());
        if let Some((better, lines)) = what.is_none().then(|| crate::instant::known_by_sound(&words.text, &self.scene, self.has_pc())).flatten() {
            glider_core::trail::note(&format!("heard \"{}\", takes it for \"{better}\"", words.text));
            self.body().face.heard(&better, true);
            what = Some(lines);
        }
        if crate::back::turns_back(&crate::instant::bare(&words.text)).is_some_and(|to| self.was_switched(to)) {
            what = Some(Known::Undo);
        }
        let much = match what {
            Some(Known::Undo) => Some(Much::Step),
            Some(Known::UndoAll) => Some(Much::Wish),
            _ => None,
        };
        if much.is_some() && (self.is_doing() || self.taking_back) {
            self.handled = words.take.map(|take| Handled { take, words: Some(words.text.clone()) });
            return self.undo_after_step(words);
        }
        if let Some(much) = much {
            let note = match self.undo(much, &words.text) {
                Undone::Yes => {
                    self.handled = words.take.map(|take| Handled { take, words: Some(words.text) });
                    return;
                }
                Undone::By(lines, note) if self.task.is_none() => {
                    (what, self.undoing) = (Some(Known::Lines(lines)), true);
                    Some(note)
                }
                Undone::By(_, note) | Undone::Ask(note) => {
                    (what, self.undoing) = (None, self.task.is_none());
                    Some(note)
                }
                Undone::Nothing => {
                    // "Put it back" may be about anything. "Undo" is for the program, if there is nothing of Glider's own.
                    let words = crate::words::plain(&words.text);
                    if !["undo", "take that back", "take it back", "revert"].iter().any(|w| words.contains(w)) {
                        what = None;
                    }
                    None
                }
            };
            match (&mut self.task, note) {
                (Some(task), Some(note)) => task.letter.facts.push(note),
                (None, Some(note)) => _ = self.tell_later(note),
                _ => {}
            }
        } else if let Some(what) = &what
            && self.at_once(what)
        {
            self.handled = words.take.map(|take| Handled { take, words: Some(words.text) });
            return;
        }
        if self.task.is_some() {
            self.hear_wish(&words);
            self.add_to_task(words);
        } else {
            // "Search for flights and tell me the cheapest": the search runs while nobody has thought yet.
            let begins = if what.is_none() { crate::reflex::beginning(&words.text, &self.scene, self.has_pc()) } else { None };
            let goes_on = begins.is_some();
            self.new_task(words, begins.map(Known::Lines).or(what), true);
            if let Some(task) = self.task.as_mut().filter(|_| goes_on) {
                task.known = false;
            }
            self.pump();
        }
    }

    /// Words during a question that are perhaps for somebody else: the question stays open, and the model
    /// hears of them with the answer.
    fn overhear(&mut self, words: Words) {
        self.weigh(&words, false, false);
        if let Some(task) = &mut self.task {
            task.letter.words.push(("HEARD", words.text));
        }
    }

    /// Only words that were heard exactly may count as a wish for something lasting. A long text that
    /// was pasted in is somebody else's.
    fn hear_wish(&mut self, words: &Words) {
        let (exact, pasted) = (words.sure == Sure::Exact && !words.unsure, words.take.is_none() && words.text.chars().count() > PASTED);
        self.runner.mind.said(self.goal(), &crate::mind::Said { text: &words.text, exact, pasted });
        self.weigh(words, exact, pasted);
    }

    /// What the words allow, and what they forbid. Only the user's own and exact words can allow.
    pub(super) fn weigh(&mut self, words: &Words, exact: bool, pasted: bool) {
        let said = Said::spoken(&words.text, self.now());
        if exact && !pasted {
            self.consent.hear(&said);
            if let Some(task) = &mut self.task {
                task.own.push(words.text.clone());
            }
        } else if !pasted {
            self.consent.hear_badly(&said);
        }
        // "Don't" is stronger than an earlier "yes, and don't ask again".
        let consent = &self.consent;
        if let Some(task) = &mut self.task {
            task.free.retain(|risk| !consent.forbids(*risk));
        }
    }

    /// The answer to a question of the model. A clear yes is worth as much as the words of the question:
    /// they were read out to him. So is a no, even if it was heard badly.
    pub(super) fn weigh_answer(&mut self, question: &str, words: &Words, pasted: bool) {
        if words.sure != Sure::Exact || pasted {
            let said = Said::spoken(&words.text, self.now());
            if !pasted && self.consent.peek_answer(question, &said) == Answer::No {
                self.consent.hear_answer(question, &said);
            }
            return self.weigh(words, false, pasted);
        }
        let answer = self.consent.hear_answer(question, &Said::spoken(&words.text, self.now()));
        let consent = &self.consent;
        if let Some(task) = &mut self.task {
            task.own.push(words.text.clone());
            task.free.retain(|risk| !consent.forbids(*risk));
            if answer == Answer::Yes {
                task.agreed.push(question.to_string());
            }
        }
    }

    /// Wishes about Glider itself. True if there is nothing more to do.
    fn at_once(&mut self, what: &Known) -> bool {
        match what {
            Known::Nothing => {}
            Known::Rest => {
                // A question that waits is answered with that as well.
                if self.is_asking() {
                    self.stop_all();
                }
                self.go_to_sleep();
            }
            Known::Hurry(times) => self.body().face.hurry(*times),
            Known::Changes => self.tell_changes(),
            Known::Watching => self.tell_rules(),
            Known::StopWatching => {
                self.rules.drain(..).for_each(|r| r.stop.cancel());
                // Neither may what they wanted just now still happen.
                self.jobs.retain(|j| !matches!(j.from, From::Rule { .. }));
                self.speak("I am not waiting for anything now.");
            }
            Known::Resume if self.paused => self.resume(),
            // "Carry on" with nothing to carry on is for the model: it knows what went before.
            Known::Resume => return false,
            Known::MyTurn => self.pause("the user does something himself now, look at what changed before you go on"),
            Known::Fresh => self.forget_all(),
            Known::Time => self.speak(&format!("It is {}.", (self.runner.senses.local)().time())),
            Known::Date => self.speak(&format!("It is {}.", (self.runner.senses.local)().text())),
            Known::Clock(question) => {
                let Some(answer) = times::answer(question, &(self.runner.senses.local)(), &(self.runner.senses.utc)()) else { return false };
                self.speak(&answer);
            }
            Known::Again | Known::Lines(_) | Known::Undo | Known::UndoAll => return false,
        }
        true
    }

    /// At once, and what is still being drawn ends too. Nobody has to say it the right way.
    fn clear_drawings(&mut self) {
        let is_drawing = self.step.as_ref().is_some_and(|s| matches!(s.job.line, Line::Draw { .. })) || self.jobs.iter().any(|j| matches!(j.line, Line::Draw { .. }));
        if is_drawing {
            self.stop_all();
        }
        self.drawn = false;
        self.marks.clear();
        self.body().face.show(Placed { show: Show::Clear, area: None, key: 0 });
        if self.task.is_none() {
            self.status(Status::Idle);
        }
    }

    /// Work that goes on comes to its end. Only the ear rests.
    pub(super) fn go_to_sleep(&mut self) {
        // Not with its own name in it: that would wake it again.
        self.speak("Okay, going to sleep.");
        if self.task.is_none() {
            self.status(Status::Idle);
        }
        self.doze();
    }

    fn doze(&mut self) {
        // Notes that are still on the screen are looked after.
        self.awake.send_replace(!self.marks.is_empty());
        self.lately.clear();
        self.dozing = true;
        self.half = None;
        self.not_for_us.clear();
        self.body().talk.doze();
        self.body().face.dozing(true);
    }

    /// The user wants something, or has just got it.
    pub(super) fn is_used(&mut self) {
        self.awake.send_replace(true);
        let now = self.now();
        self.used = now;
        self.beside(async move {
            tokio::time::sleep(UNUSED).await;
            Msg::Quiet(now)
        });
    }

    /// Nobody has wanted anything for minutes. It goes to sleep by itself, without a word.
    pub(super) fn rest_if_unused(&mut self, since: f64) {
        if self.used == since && !self.dozing && self.task.is_none() {
            self.doze();
        }
    }

    fn tell_rules(&self) {
        if self.rules.is_empty() {
            return self.speak("Nothing.");
        }
        let all: Vec<String> = self.rules.iter().map(|r| r.cond.to_string()).collect();
        self.speak(&format!("I am waiting for: {}.", all.join(", ")));
    }

    /// `wish` = the user says this right now, so it counts as a wish.
    pub(super) fn new_task(&mut self, words: Words, what: Option<Known>, wish: bool) {
        self.end_outside("The user wants something else from Glider now. Try again in a moment.");
        self.consent.forget();
        let goal = self.next();
        let lines = match what {
            Some(Known::Lines(lines)) => lines,
            Some(Known::Again) => self.last_known.clone(),
            // Nothing of Glider's own to take back: the program may have something.
            Some(Known::Undo | Known::UndoAll) => vec![Line::Key { combo: "ctrl+z".into(), times: 1 }],
            _ => Vec::new(),
        };
        let mut letter = Letter::default();
        letter.words.push((who(words.sure, words.unsure), words.text.clone()));
        self.is_used();
        self.task = Some(Task {
            goal,
            said: vec![words.text.clone()],
            meant: None,
            said_at: self.now(),
            own: Vec::new(),
            agreed: Vec::new(),
            sure: words.sure,
            take: words.take,
            began: self.now(),
            tried: Vec::new(),
            letter,
            signs: Signs::default(),
            turns: 0,
            usage: Default::default(),
            known: !lines.is_empty(),
            code: lines.clone(),
            refused_done: false,
            last: None,
            failed_on: None,
            awaited: None,
            untouched: true,
            told: String::new(),
            answered: false,
            goes_on: false,
            waits: false,
            was_told: false,
            typed: String::new(),
            free: Vec::new(),
            retries: 0,
            stirred: false,
            resting: false,
            recipe: false,
            undoes: std::mem::take(&mut self.undoing),
            advice: None,
            overheard: false,
            asked_words: false,
            helper: None,
        });
        if wish {
            self.hear_wish(&words);
        }
        self.paused = false;
        if !lines.is_empty() {
            self.last_known = lines.clone();
        }
        self.jobs.extend(lines.into_iter().map(|line| Job { line, from: From::Known, it: None }));
    }

    /// The same stretch of speech went on, or was heard better.
    fn same_take(&mut self, words: Words) {
        let Words { text, sure, unsure, .. } = words;
        let Some(task) = &mut self.task else { return };
        let old = task.said.last().cloned().unwrap_or_default();
        // Now the sentence is over, or as good as.
        task.waits &= sure < Sure::Calm;
        if plain(&old) == plain(&text) {
            let is_better = sure > task.sure;
            task.sure = task.sure.max(sure);
            let voice = Words { text, sure, take: Some(0), unsure };
            if is_better {
                self.hear_wish(&voice);
                self.release();
                // Everything may be done already, and only waited for the end of the sentence.
                self.pump();
            }
            return;
        }
        // The same words and some more. While they come in, the last word may have been only half there.
        let (was, is) = (plain(&old), plain(&text));
        let whole = if task.sure > Sure::Loose { was.as_str() } else { was.rsplit_once(' ').map_or(was.as_str(), |(first, _)| first) };
        let more = is.strip_prefix(whole).filter(|more| task.sure <= Sure::Loose || more.is_empty() || more.starts_with(' '));
        // "Tom, no, sorry, Maya" goes on as well, and takes back what was said.
        let turns = |more: &str| more.split(' ').any(|w| ["not", "no", "nahi", "instead", "actually", "sorry", "wait", "rather", "don't", "dont", "mean"].contains(&w));
        let goes_on = more.is_some_and(|more| !turns(more));
        if goes_on && self.by_code(&text, sure, unsure) {
            return;
        }
        let Some(task) = &mut self.task else { return };
        // "... now please" changes nothing, and an answer that is on its way is worth more than a second question.
        let is_filler = more.is_some_and(|m| !m.trim().is_empty() && m.split_whitespace().all(|w| FILLER.contains(&w)));
        if is_filler && task.sure >= Sure::Calm && self.turn.as_ref().is_some_and(|t| t.sent) {
            let is_better = sure > task.sure;
            task.sure = task.sure.max(sure);
            if let Some(last) = task.said.last_mut() {
                last.clone_from(&text);
            }
            if is_better {
                self.hear_wish(&Words { text, sure, take: Some(0), unsure });
                self.release();
                self.pump();
            }
            return;
        }
        // Half a sentence more is no reason to begin again. Its end is, and so is one more whole part of it
        // when all that could be done for the first ones is done.
        if sure < Sure::Calm || sure < task.sure {
            let is_idle = self.turn.is_none() && self.jobs.is_empty() && self.step.as_ref().is_none_or(|s| matches!(s.phase, Phase::Held));
            let new = text.get(old.len()..).unwrap_or_default();
            let is_part = [" and ", " then ", ", ", ". "].iter().any(|m| new.contains(m)) && new.split_whitespace().count() >= 4;
            if !(sure == task.sure && goes_on && is_idle && is_part) {
                return;
            }
        }
        if let Some(last) = task.said.last_mut() {
            last.clone_from(&text);
        }
        task.sure = sure;
        if !goes_on {
            // Values that were filled in on the first words may be wrong now.
            let early = task.tried.iter().filter(|t| t.reach == Reach::Undoable && t.seen == Seen::Confirmed).count();
            let undos = self.newest_undos(early);
            self.take_back(undos);
        }
        self.hear_wish(&Words { text: text.clone(), sure, take: Some(0), unsure });
        self.replan(if goes_on { Change::GoesOn } else { Change::Same }, text, who(sure, unsure));
        self.release();
        self.pump();
    }

    /// The sentence went on, and code alone still knows all of it: what ran already stays, only the rest is new.
    /// "Go to the third" was asked of a model perhaps, "go to the third tab" needs none.
    fn by_code(&mut self, text: &str, sure: Sure, unsure: bool) -> bool {
        let is_running = self.step.as_ref().is_some_and(|s| matches!(s.phase, Phase::Doing { .. }));
        let open = self.open_code();
        let Some(task) = &self.task else { return false };
        let ran = task.code.len().saturating_sub(open);
        // Something of the model, or something that went wrong: then the model goes on with it.
        if task.tried.len() + usize::from(is_running) > ran || task.tried.iter().any(|t| matches!(t.seen, Seen::Nothing | Seen::Failed | Seen::Refused)) || task.recipe {
            return false;
        }
        let (lines, is_all) = match known(text, &self.scene, self.has_pc()) {
            Some(Known::Lines(lines)) => (lines, true),
            Some(_) => return false,
            None => match crate::reflex::beginning(text, &self.scene, self.has_pc()) {
                Some(lines) if ran == 0 => (lines, false),
                _ => return false,
            },
        };
        // "Scroll down" has moved the page, and "a bit" came behind it.
        let moved = if ran == 1 && lines[..1] != task.code[..1] { crate::reflex::after_scroll(&task.code[0], &lines) } else { None };
        // "Open YouTube and" has opened it, and now it is a search there: one page more.
        let is_page = |l: &Line| matches!(l, Line::Open { what } if what.contains("://"));
        let ran = if ran == 1 && lines.len() == 1 && lines != task.code && is_page(&task.code[0]) && is_page(&lines[0]) { 0 } else { ran };
        if moved.is_none() && (lines.is_empty() || lines.len() < ran || lines[..ran] != task.code[..ran]) {
            return false;
        }
        self.drop_turn();
        self.jobs.retain(|j| matches!(j.from, From::Rule { .. } | From::Outside));
        if !is_running && self.step.as_ref().is_some_and(|s| !matches!(s.job.from, From::Rule { .. } | From::Outside)) {
            self.step = None;
        }
        let Some(task) = &mut self.task else { return false };
        (task.known, task.sure) = (is_all, sure);
        task.letter.words = vec![(who(sure, unsure), text.to_string())];
        if let Some(last) = task.said.last_mut() {
            *last = text.to_string();
        }
        let rest = moved.unwrap_or_else(|| lines[ran..].to_vec());
        task.code.clone_from(&lines);
        self.last_known = lines;
        self.jobs.extend(rest.into_iter().map(|line| Job { line, from: From::Known, it: None }));
        self.hear_wish(&Words { text: text.to_string(), sure, take: Some(0), unsure });
        self.release();
        self.pump();
        true
    }

    /// How many of the lines that code knew have not begun yet.
    fn open_code(&self) -> usize {
        let is_code = |j: &Job| matches!(j.from, From::Known);
        let is_running = self.step.as_ref().is_some_and(|s| matches!(s.phase, Phase::Doing { .. }));
        self.jobs.iter().filter(|j| is_code(j)).count() + usize::from(!is_running && self.step.as_ref().is_some_and(|s| is_code(&s.job)))
    }

    /// More words while a task runs.
    fn add_to_task(&mut self, words: Words) {
        const TURNS: [&str; 10] = ["no", "wait", "actually", "instead", "not", "don't", "rather", "nahi", "ruko", "sorry"];
        let first = plain(&words.text);
        let turns_back = first.split(' ').next().is_some_and(|w| TURNS.contains(&w)) || first.contains(" instead");
        let now = self.now();
        let Some(task) = &mut self.task else { return };
        if words.unsure {
            task.overheard = true;
        } else {
            task.said.push(words.text.clone());
            task.said_at = now;
            (task.untouched, task.failed_on) = (true, None);
            // Later words are the ones to be sure about.
            task.sure = words.sure;
        }
        task.signs.fresh_start();
        (task.refused_done, task.resting) = (false, false);
        self.paused = false;
        // What was planned before he spoke may be wrong now, and it may be the very thing he speaks about. The
        // step that has begun comes to its end, and the model writes the rest anew.
        self.replan(if turns_back { Change::Other } else { Change::More }, words.text, who(words.sure, words.unsure));
        self.pump();
    }

    /// Drops what was planned. The step that is being done right now comes to its end.
    fn replan(&mut self, how: Change, text: String, who: &'static str) {
        // A loop goes on for minutes. Whoever speaks to Glider meanwhile does not wait for its end.
        if who != "HEARD" && let Some(step) = self.step.as_ref().filter(|s| matches!(&s.job.line, Line::Use { tool, .. } if tool == "loop")) {
            step.stop.cancel();
        }
        // What is dropped here never ran. Later words may still be known to code, and then it must be done after all.
        let open = self.open_code();
        if let Some(task) = &mut self.task {
            task.code.truncate(task.code.len().saturating_sub(open));
        }
        self.jobs.retain(|j| matches!(j.from, From::Rule { .. } | From::Outside));
        let delivered = self.drop_turn();
        if let Some(waiting) = self.waiting.take() {
            waiting.step.stop.cancel();
            if let Some(task) = &mut self.task {
                task.letter.ran.push(format!("{} was left before it was true", waiting.step.job.line));
            }
        }
        if self.step.as_ref().is_some_and(|s| !matches!(s.phase, Phase::Doing { .. }) && !matches!(s.job.from, From::Rule { .. } | From::Outside)) {
            self.step = None;
        }
        let Some(task) = &mut self.task else { return };
        task.known = false;
        let knows = delivered || task.turns > 0 || !task.letter.ran.is_empty();
        match how {
            // The same sentence, heard better. The model may not have seen the worse one yet.
            // What was done for its beginning is told beside it, so the whole sentence is enough.
            Change::GoesOn if !delivered && task.turns == 0 => task.letter.words = vec![(who, text)],
            Change::Same if !knows => task.letter.words = vec![(who, text)],
            _ if who == "HEARD" => task.letter.words.push((who, text)),
            Change::Same | Change::Other => task.letter.words.push(("CHANGED", text)),
            Change::More => task.letter.words.push(("MORE", text)),
            Change::GoesOn => task.letter.words.push(("MORE", format!("(the same sentence went on, this is all of it) {text}"))),
        }
    }

    // ---------------------------------------------------------------- answers

    /// "Shall I go on?"
    fn answers_pause(&mut self, text: &str) -> bool {
        match plain(text).as_str() {
            "yes" | "yeah" | "yep" | "ok" | "okay" | "sure" | "haan" | "done" | "i'm done" | "ready" => self.resume(),
            "no" | "nope" | "nahi" | "leave it" => self.stop_all(),
            _ => return false,
        }
        true
    }

    fn answers_question(&mut self, words: &Words) -> bool {
        let Some(step) = &self.step else { return false };
        // What the user began to say before the question was there is no answer to it, however late
        // it was written down.
        let at = self.spoken_at.unwrap_or_else(|| self.now());
        let (risk, id) = match &step.phase {
            Phase::Question { since, .. } if words.sure >= Sure::Local && at >= *since => {
                let id = step.id;
                self.replied(id, Some(words.text.clone()), words.sure, false);
                return true;
            }
            Phase::Asking { risk, .. } if words.sure >= Sure::Local => (*risk, step.id),
            _ => return false,
        };
        let said = Said::spoken(&words.text, at);
        match self.consent.peek(&said) {
            Answer::Yes if words.sure == Sure::Local && !self.may_say_yes(risk) => {
                self.body().talk.say("Please press the button or type yes. I may have heard that wrong.");
                self.body().face.saying("Press the button or type yes");
            }
            Answer::Yes => {
                self.consent.hear(&said);
                self.prepare_again();
            }
            Answer::No => {
                self.consent.hear(&said);
                self.refuse(id, words);
            }
            // "Hmm." Goes on waiting.
            Answer::Unclear if plain(&words.text).split(' ').count() <= 2 => {}
            Answer::Unclear => self.refuse(id, words),
        }
        true
    }

    /// This PC alone may have heard "yes" where there was none. So money, commands and safety
    /// need a better yes, and the rest at least a whole clear phrase.
    fn may_say_yes(&self, risk: glider_core::Risk) -> bool {
        use glider_core::Risk::*;
        !matches!(risk, Pay | Command | Security) && self.clear_yes
    }

    /// He names a button that is on the screen, or says what shall become of the text that is open.
    fn is_about_a_button(&self, text: &str) -> bool {
        let (names, gone) = (named::buttons(text), named::throws_away(text));
        if names.is_empty() && gone.is_none() {
            return false;
        }
        let texts = || self.scene.items.iter().map(|i| i.name.clone());
        self.scene.items.iter().filter(|i| i.kind == glider_core::Kind::Button).any(|i| names.iter().any(|n| named::is_button(n, &i.name)) || gone.is_some() && named::leaves_unsaved(&i.name, texts()))
    }

    // ---------------------------------------------------------------- holding still

    /// While somebody speaks, nothing lasting may begin: "wait, don't send".
    pub(super) fn is_frozen(&self) -> bool {
        self.speech.is_some() || self.half.is_some()
    }

    /// The words are clear now, so a held step may go on.
    pub(super) fn release(&mut self) {
        if self.step.as_ref().is_some_and(|s| matches!(s.phase, Phase::Held)) {
            self.prepare_again();
        }
    }

    pub(super) fn unheard(&mut self, take: Take, beat: u64) {
        if let Some(speech) = self.speech.as_mut().filter(|s| s.take < take || (s.take == take && s.beat == beat)) {
            // Its words may still come. Until then the next lasting step asks as well.
            speech.lost = true;
            self.ask_if_lost();
        }
    }

    /// The step has to wait for clear words.
    pub(super) fn hold(&mut self) {
        if let Some(step) = &mut self.step {
            step.phase = Phase::Held;
        }
        self.ask_if_lost();
    }

    /// Nobody understood what the user said meanwhile. The held step stays undone, and the user decides.
    fn ask_if_lost(&mut self) {
        let is_held = self.step.as_ref().is_some_and(|s| matches!(s.phase, Phase::Held));
        if is_held && self.speech.take_if(|s| s.lost).is_some() {
            // A television, a cough, somebody else in the room. Only what cannot be undone is worth a question.
            if !self.step.as_ref().is_some_and(|s| s.careful || s.is_grave) {
                return self.release();
            }
            self.step = None;
            self.speak("I did not hear that. Shall I go on?");
            self.pause("a step was held back, because the user spoke and nobody understood it");
        }
    }
}

/// A short answer with a word of the question in it.
fn takes_up(text: &str, question: &str) -> bool {
    let (said, asked) = (crate::consent::split(text), crate::consent::split(question));
    said.len() <= 8 && said.iter().any(|x| x.len() > 3 && !crate::consent::is_empty_word(x) && asked.contains(x))
}

/// "Attach the file, stop, scroll down": only what comes after the last stop still counts.
fn behind_stop(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let last = (0..words.len()).rev().find(|n| is_stop(words[*n]) && !matches!(plain(words[*n]).as_str(), "please" | "now"))?;
    // "Stop it now" is one stop.
    let end = (last + 1..=words.len()).rev().find(|end| is_stop(&words[last..*end].join(" ")))?;
    let rest = words[end..].join(" ");
    let rest = rest.trim_start_matches(|c: char| !c.is_alphanumeric());
    (!rest.is_empty()).then(|| rest.to_string())
}

/// How new words change what is going on.
enum Change {
    /// The sentence it began with was heard better, or went on.
    Same,
    /// "No, the other one."
    Other,
    More,
    /// The same sentence with more words. What was done for its beginning stays.
    GoesOn,
}

pub(super) const fn who(sure: Sure, unsure: bool) -> &'static str {
    match sure {
        _ if unsure => "HEARD",
        Sure::Local | Sure::Draft => "USER~",
        Sure::Loose => "USER...",
        _ => "USER",
    }
}
