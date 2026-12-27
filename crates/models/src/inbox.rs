//! What the caller handed over, until the model has really received it.
//!
//! A turn can fail halfway: no internet, too many requests, or the user pressed stop.
//! Everything that was not delivered stays here and goes out with the next turn, so
//! nothing the user said is lost and no call is left without its result.

use glider_core::{Call, CallResult, Input, Picture, Want};

use crate::meter::tokens_in;

/// A call the model made that still needs its result.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    pub id: String,
    /// It went to the provider's own computer tool, whose results have a form of their own.
    pub built_in: bool,
    pub shows: Shows,
}

/// What a picture in the answer to a call shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    /// The whole view. The model's next positions are positions in this picture.
    Everything,
    /// A close-up. Positions still belong to the full picture before it.
    Part,
    /// One of our own tools sent it, so either is possible.
    Unknown,
}

impl Waiting {
    pub fn new(call: &Call, built_in: bool) -> Waiting {
        let shows = match call.what {
            Want::Screen(_) | Want::Look(None) => Shows::Everything,
            Want::Look(Some(_)) => Shows::Part,
            Want::Where | Want::Tool { .. } | Want::Broken(_) => Shows::Unknown,
        };
        Waiting { id: call.id.clone(), built_in, shows }
    }
}

/// Something that is not the result of a call: the user's words, or a picture.
#[derive(Clone, Debug)]
pub enum Extra {
    Text(String),
    Picture(Picture),
}

/// Exactly one result per waiting call, in the order of the calls, and everything else.
#[derive(Debug, Default)]
pub struct Mail {
    pub results: Vec<(Waiting, CallResult)>,
    pub extras: Vec<Extra>,
}

impl Mail {
    /// Roughly how many tokens it has, if each picture counts this many.
    pub fn tokens(&self, per_picture: u64) -> u64 {
        let results = self.results.iter().map(|(_, r)| {
            let picture = if r.picture.is_some() { per_picture } else { 0 };
            tokens_in(r.text.len()) + picture
        });
        let extras = self.extras.iter().map(|e| match e {
            Extra::Text(words) => tokens_in(words.len()),
            Extra::Picture(_) => per_picture,
        });
        results.chain(extras).sum()
    }
}

#[derive(Debug, Default)]
pub struct Inbox {
    held: Vec<Input>,
}

impl Inbox {
    /// Adds what is new. After a failed turn some callers hand over everything again and
    /// some only what is new, so anything handed over twice counts once.
    pub fn add(&mut self, new: Vec<Input>) {
        self.held.retain(|old| !new.iter().any(|n| same(old, n)));
        self.held.extend(new);
    }

    /// Everything was delivered.
    pub fn clear(&mut self) {
        self.held.clear();
    }

    /// Only the results were delivered; the rest has to wait a little longer.
    pub fn results_delivered(&mut self) {
        self.held.retain(|i| !matches!(i, Input::Result(_)));
    }

    /// The provider refused this. It must never be sent again, or everything after it is
    /// refused as well. The calls still need results, so they get empty ones.
    pub fn refused(&mut self) {
        self.held.retain(|i| matches!(i, Input::Result(_)));
        for input in &mut self.held {
            if let Input::Result(r) = input {
                *r = CallResult {
                    id: std::mem::take(&mut r.id),
                    text: "(This result was left out.)".into(),
                    ..CallResult::default()
                };
            }
        }
    }

    /// The provider could not take this. Most likely a picture is to blame, for example one
    /// that is too large. Words take the place of all pictures from now on, or every turn
    /// after this one would fail in the same way.
    pub fn leave_out_pictures(&mut self) {
        const GONE: &str = "(There was a picture here, but it could not be sent.)";
        for input in &mut self.held {
            match input {
                Input::Picture(_) => *input = Input::Text(GONE.into()),
                Input::Result(r) => {
                    if r.picture.take().is_some() {
                        r.text = format!("{} {GONE}", r.text).trim().to_owned();
                    }
                }
                Input::Text(_) => {}
            }
        }
    }

    /// Sorts the inbox for sending. Nothing is taken out, because sending may still fail.
    pub fn sort(&self, waiting: &[Waiting]) -> Mail {
        let mut mail = Mail::default();
        for call in waiting {
            // The newest result counts if there are several.
            let given = self.held.iter().rev().find_map(|i| match i {
                Input::Result(r) if r.id == call.id => Some(r.clone()),
                _ => None,
            });
            mail.results.push((call.clone(), given.unwrap_or_else(|| not_carried_out(&call.id))));
        }
        for input in &self.held {
            match input {
                Input::Text(words) if words.trim().is_empty() => {}
                Input::Text(words) => mail.extras.push(Extra::Text(words.clone())),
                Input::Picture(p) => mail.extras.push(Extra::Picture(p.clone())),
                Input::Result(r) if waiting.iter().any(|w| w.id == r.id) => {}
                // The model asked for this in an answer that was cut off, so it does not
                // remember asking. The step did happen, though, and it needs to know.
                Input::Result(r) => {
                    if !r.text.trim().is_empty() {
                        mail.extras
                            .push(Extra::Text(format!("(A step from before the interruption: {})", r.text.trim())));
                    }
                    mail.extras.extend(r.picture.clone().map(Extra::Picture));
                }
            }
        }
        mail
    }
}

fn not_carried_out(id: &str) -> CallResult {
    CallResult { id: id.into(), text: "This was interrupted and not carried out.".into(), picture: None, failed: true }
}

fn same(a: &Input, b: &Input) -> bool {
    match (a, b) {
        (Input::Text(a), Input::Text(b)) => a == b,
        // A newer picture of the same place makes the older one useless.
        (Input::Picture(a), Input::Picture(b)) => {
            let same_place = !a.covers.is_empty() && a.covers == b.covers;
            same_place || (a.print, a.w, a.h) == (b.print, b.w, b.h)
        }
        (Input::Result(a), Input::Result(b)) => a.id == b.id,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::test_picture;
    use glider_core::Area;

    fn result(id: &str, text: &str) -> Input {
        Input::Result(CallResult { id: id.into(), text: text.into(), picture: None, failed: false })
    }

    fn waiting(ids: &[&str]) -> Vec<Waiting> {
        ids.iter().map(|id| Waiting { id: (*id).into(), built_in: false, shows: Shows::Unknown }).collect()
    }

    fn texts(mail: &Mail) -> Vec<&str> {
        mail.extras.iter().map(|e| if let Extra::Text(t) = e { t.as_str() } else { "picture" }).collect()
    }

    #[test]
    fn every_call_gets_exactly_one_result_in_order() {
        let mut inbox = Inbox::default();
        inbox.add(vec![
            result("b", "second"),
            Input::Text("also this".into()),
            result("a", "old"),
            result("a", "first"),
        ]);
        let mail = inbox.sort(&waiting(&["a", "b", "c"]));
        let given: Vec<_> = mail.results.iter().map(|(w, r)| (w.id.as_str(), r.text.as_str(), r.failed)).collect();
        assert_eq!(
            given,
            [("a", "first", false), ("b", "second", false), ("c", "This was interrupted and not carried out.", true)]
        );
        assert_eq!(texts(&mail), ["also this"]);
    }

    #[test]
    fn a_failed_turn_loses_nothing_and_doubles_nothing() {
        let picture = Input::Picture(test_picture(10, 10, Area::new(0, 0, 10, 10)));
        let mut inbox = Inbox::default();
        inbox.add(vec![Input::Text("open mail".into()), picture.clone(), result("a", "x")]);
        // The caller tries again with the same things, or only adds something.
        inbox.add(vec![Input::Text("open mail".into()), picture, result("a", "x")]);
        inbox.add(vec![Input::Text("and hurry".into())]);
        let mail = inbox.sort(&waiting(&["a"]));
        assert_eq!(texts(&mail), ["open mail", "picture", "and hurry"]);
        assert_eq!((mail.results.len(), mail.tokens(1_000)), (1, 1 + 3 + 1_000 + 3));
        inbox.clear();
        assert!(inbox.sort(&[]).extras.is_empty());
    }

    #[test]
    fn a_picture_that_can_not_be_sent_does_not_block_the_way() {
        let picture = test_picture(9_000, 9_000, Area::new(0, 0, 10, 10));
        let mut inbox = Inbox::default();
        let shot =
            CallResult { id: "a".into(), text: "Clicked.".into(), picture: Some(picture.clone()), failed: false };
        inbox.add(vec![Input::Result(shot), Input::Picture(picture), Input::Text("What is this?".into())]);
        inbox.leave_out_pictures();
        let mail = inbox.sort(&waiting(&["a"]));
        let gone = "(There was a picture here, but it could not be sent.)";
        assert_eq!(mail.results[0].1.text, format!("Clicked. {gone}"));
        assert!(mail.results[0].1.picture.is_none());
        assert_eq!(texts(&mail), [gone, "What is this?"]);
    }

    #[test]
    fn results_of_forgotten_calls_become_a_note() {
        let mut inbox = Inbox::default();
        inbox.add(vec![result("gone", "Pressed OK."), result("gone2", " "), Input::Text("  ".into())]);
        let mail = inbox.sort(&[]);
        assert!(mail.results.is_empty());
        assert_eq!(texts(&mail), ["(A step from before the interruption: Pressed OK.)"]);
    }

    #[test]
    fn words_can_wait_for_their_turn() {
        let mut inbox = Inbox::default();
        inbox.add(vec![result("a", "x"), Input::Text("later".into())]);
        inbox.results_delivered();
        let mail = inbox.sort(&[]);
        assert_eq!(texts(&mail), ["later"]);
    }
}
