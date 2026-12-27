//! Notices in code when the work is not going well.

use crate::mind::{Seen, Sign};

/// So many model turns in a row without anything new, and Glider says that it is stuck.
const HOPELESS: u32 = 8;
/// The same if it at least talked or looked in between. Only that, for ever, leads nowhere either.
const ONLY_TALK: u32 = 24;

#[derive(Default)]
pub struct Signs {
    /// Since the last model turn.
    new: Vec<Sign>,
    /// The last steps that did something: what, and whether it worked.
    steps: Vec<(String, Seen)>,
    broken: u32,
    /// Turns without a step.
    looking: u32,
    /// Turns without anything that moved the task on.
    idle: u32,
    /// Turns without anything but talking and looking.
    talk: u32,
    moved: bool,
    talked: bool,
    stepped: bool,
}

impl Signs {
    pub fn add(&mut self, sign: Sign) {
        self.new.push(sign);
    }

    pub fn step(&mut self, line: &str, seen: Seen) {
        self.stepped = true;
        let useless = matches!(seen, Seen::Nothing | Seen::Failed);
        if useless && self.steps.last().is_some_and(|(l, s)| l == line && matches!(s, Seen::Nothing | Seen::Failed)) {
            self.add(Sign::SameStepAgain);
        }
        self.steps.push((line.to_string(), seen));
        // Pressing "+" ten times is fine. Going to and fro between two things is not.
        if let [.., a, b, c, d] = self.steps.as_slice()
            && a.0 == c.0
            && b.0 == d.0
            && a.0 != b.0
        {
            self.add(Sign::BackAndForth);
        } else if seen == Seen::Confirmed {
            self.progress();
        }
        if self.steps.len() > 8 {
            self.steps.remove(0);
        }
    }

    /// Something new was found out or changed.
    pub fn progress(&mut self) {
        self.moved = true;
    }

    /// It said something, or got something to look at. That is worth a little patience.
    pub fn talked(&mut self) {
        self.talked = true;
    }

    pub fn line(&mut self, broken: bool) {
        self.broken = if broken { self.broken + 1 } else { 0 };
        if self.broken == 2 {
            self.add(Sign::BrokenLines);
        }
    }

    /// An answer of the model was carried out.
    pub fn turn(&mut self) {
        self.looking = if self.stepped { 0 } else { self.looking + 1 };
        if self.looking == 3 {
            self.add(Sign::LooksWithoutStep);
        }
        self.idle = if self.moved || self.talked { 0 } else { self.idle + 1 };
        self.talk = if self.moved { 0 } else { self.talk + 1 };
        (self.moved, self.talked, self.stepped) = (false, false, false);
    }

    /// Everything since the last time.
    pub fn take(&mut self) -> Vec<Sign> {
        std::mem::take(&mut self.new)
    }

    pub fn hopeless(&self) -> bool {
        self.idle >= HOPELESS || self.talk >= ONLY_TALK
    }

    /// The user said something, or somebody stronger took over: count from here again.
    pub fn fresh_start(&mut self) {
        *self = Signs { new: std::mem::take(&mut self.new), ..Signs::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(steps: &[(&str, Seen)]) -> Vec<Sign> {
        let mut signs = Signs::default();
        for (line, seen) in steps {
            signs.step(line, *seen);
        }
        signs.take()
    }

    #[test]
    fn going_in_circles_is_noticed() {
        use Seen::*;
        assert_eq!(after(&[("a", Nothing), ("a", Nothing)]), [Sign::SameStepAgain]);
        assert_eq!(after(&[("a", Confirmed), ("a", Confirmed), ("a", Confirmed)]), []);
        assert_eq!(after(&[("a", Confirmed), ("b", Confirmed), ("a", Confirmed), ("b", Confirmed)]), [Sign::BackAndForth]);
        assert_eq!(after(&[("a", Confirmed), ("b", Confirmed), ("c", Confirmed), ("a", Confirmed)]), []);
    }

    #[test]
    fn talking_without_doing_is_noticed() {
        let mut signs = Signs::default();
        (0..3).for_each(|_| signs.turn());
        assert_eq!(signs.take(), [Sign::LooksWithoutStep]);
        assert!(!signs.hopeless());
        (0..5).for_each(|_| signs.turn());
        assert!(signs.hopeless());
        signs.step("a", Seen::Confirmed);
        signs.turn();
        assert!(!signs.hopeless());
        signs.line(true);
        signs.line(true);
        assert_eq!(signs.take(), [Sign::BrokenLines]);
    }
}
