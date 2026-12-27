//! What a service refused before.
//!
//! Some accounts may not use a part of a request, for example web search or the adviser.
//! The conversation then goes on without it. Remembering that saves the next conversation
//! from being refused again before it can start.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Accounts and models change, so a refused part is tried again after a while.
const FORGET_AFTER: Duration = Duration::from_secs(60 * 60);

pub struct Lessons<E>(Mutex<Vec<Lesson<E>>>);

struct Lesson<E> {
    place: String,
    wanted: E,
    accepted: E,
    learned: Instant,
}

impl<E: PartialEq> Lesson<E> {
    fn is_about(&self, place: &str, wanted: &E) -> bool {
        self.place == place && self.wanted == *wanted
    }

    fn is_fresh(&self) -> bool {
        self.learned.elapsed() < FORGET_AFTER
    }
}

impl<E: Clone + PartialEq> Lessons<E> {
    pub const fn new() -> Lessons<E> {
        Lessons(Mutex::new(Vec::new()))
    }

    /// What to ask for in this place, instead of what is wanted, if that was refused.
    pub fn apply(&self, place: &str, wanted: E) -> E {
        let lessons = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let known = lessons.iter().find(|l| l.is_about(place, &wanted) && l.is_fresh());
        known.map(|l| l.accepted.clone()).unwrap_or(wanted)
    }

    /// The service took a request with `accepted`. Nothing is learned if that is all that
    /// was wanted. A lesson that is known already keeps its age, or it would never be
    /// tested again.
    pub fn learn(&self, place: &str, wanted: &E, accepted: &E) {
        let mut lessons = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let known = lessons.iter().any(|l| l.is_about(place, wanted) && l.accepted == *accepted && l.is_fresh());
        if known || wanted == accepted {
            return;
        }
        lessons.retain(|l| !l.is_about(place, wanted));
        let (wanted, accepted) = (wanted.clone(), accepted.clone());
        lessons.push(Lesson { place: place.to_owned(), wanted, accepted, learned: Instant::now() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lesson_counts_only_for_the_same_wish_in_the_same_place() {
        let lessons = Lessons::new();
        lessons.learn("here", &"all", &"all");
        assert_eq!(lessons.apply("here", "all"), "all");
        lessons.learn("here", &"all", &"less");
        lessons.learn("here", &"all", &"least");
        assert_eq!(lessons.apply("here", "all"), "least");
        assert_eq!(lessons.apply("here", "some"), "some");
        assert_eq!(lessons.apply("there", "all"), "all");
        let age = |lessons: &Lessons<&str>| lessons.0.lock().unwrap()[0].learned;
        let before = age(&lessons);
        lessons.learn("here", &"all", &"least");
        assert_eq!(age(&lessons), before, "using a lesson does not keep it young");
    }
}
