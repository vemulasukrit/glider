//! Every number that had to be guessed, in one place. Tests and the bench may change them.

#[derive(Clone, Debug, PartialEq)]
pub struct Tuning {
    /// Waits before the same step is sent again after a passing trouble.
    pub retry_ms: [u32; 3],
    /// The shortest and the longest wait for an effect to show.
    pub settle_ms: (u32, u32),
    /// How often a step that never worked here may do nothing before its way rests.
    pub tries_new: u8,
    /// The same for a step that has worked here before: never more than this.
    pub tries_most: u8,
    /// How often a step that does work sometimes may be given up by mistake.
    pub miss: f64,
    /// Tries for the resting ways when nothing else is left.
    pub last_round: u8,
    /// In an app without records a second press of the same thing waits this long after the first.
    pub second_press_ms: u32,
    /// How often a changed state may open a resting way in one task.
    pub lifts: u8,
    /// Wrong texts for one tool: the first number sends its help card again, the second counts as a failed route.
    pub wording: (u8, u8),
    /// A control is restless after so many changes, each more than so many seconds after the last step.
    pub restless: (u8, f64),
    /// A wrong number must come closer by this share with every try.
    pub shrink: f64,
    /// Days until something a program "does not offer" is tried again for free.
    pub retest_days: u32,
    pub steps_quiet: u8,
    pub turns_quiet: u8,
    /// So many times the usual usage means that the plan is not good.
    pub usual_times: f32,
    /// A finished part ends a thread that is longer than this many tokens.
    pub fold_from: u64,
    /// Shares of the price step: from the first one at the next finished step, from the second at once.
    pub before_step: (f32, f32),
    /// The same as `fold_from` when the cache is gone anyway.
    pub cold_from: u64,
    /// Most tokens of one result.
    pub result: u32,
    /// Most tokens of a memory: at the start, before a step, when stuck.
    pub notes: (u32, u32, u32),
    /// Most tokens of the page a new thread starts with.
    pub page: u32,
    /// A value older than this many seconds is read again before it is used.
    pub stale_s: f64,
    /// Helpers at once: at first, and at the very most.
    pub helpers: (u8, u8),
    /// Most seconds one task may hold mouse, keyboard and front window.
    pub ticket_s: f64,
    /// Most of a task's cost that the mind may use for itself.
    pub own_share: f32,
    /// More letters than this in one go count as pasted.
    pub pasted: usize,
}

impl Default for Tuning {
    fn default() -> Tuning {
        Tuning {
            retry_ms: [500, 2_000, 8_000],
            settle_ms: (600, 10_000),
            tries_new: 2,
            tries_most: 6,
            miss: 0.05,
            last_round: 3,
            second_press_ms: 2_500,
            lifts: 3,
            wording: (3, 5),
            restless: (3, 10.0),
            shrink: 0.10,
            retest_days: 14,
            steps_quiet: 6,
            turns_quiet: 3,
            usual_times: 3.0,
            fold_from: 25_000,
            before_step: (0.80, 0.92),
            cold_from: 15_000,
            result: 1_500,
            notes: (150, 60, 300),
            page: 2_000,
            stale_s: 600.0,
            helpers: (2, 4),
            ticket_s: 20.0,
            own_share: 0.15,
            pasted: 400,
        }
    }
}

impl Tuning {
    /// How often a step may do nothing before its way rests (MIND.md 1.7, rule 6). A step that has
    /// worked here gets more tries the less reliable it was, because it may work the next time.
    /// Count only what was **before** this run of failures, or each failure would buy another try.
    pub fn tries(&self, wins: u32, tries: u32) -> u8 {
        if wins == 0 {
            return self.tries_new;
        }
        let works = (f64::from(wins) + 1.0) / (f64::from(tries.max(wins)) + 2.0);
        let needed = (self.miss.ln() / (1.0 - works).ln()).ceil();
        needed.clamp(f64::from(self.tries_new), f64::from(self.tries_most.max(self.tries_new))) as u8
    }

    /// How long to wait for an effect. `usual` = the time within which this app shows 95 of 100 effects.
    pub fn settle(&self, usual: Option<u32>) -> u32 {
        let (least, most) = self.settle_ms;
        usual.map_or(least, |ms| ms.saturating_mul(2)).clamp(least, most.max(least))
    }
}

/// About how many tokens a text is: letters / 4, as everywhere in Glider. An estimate.
pub fn tokens(text: &str) -> u32 {
    u32::try_from(text.chars().count().div_ceil(4)).unwrap_or(u32::MAX)
}

/// At most so many letters, with "…" where something is missing.
pub fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dead_button_gets_two_tries_and_a_flaky_one_more() {
        let t = Tuning::default();
        assert_eq!(t.tries(0, 0), 2);
        assert_eq!(t.tries(0, 50), 2, "it never worked, so more tries prove nothing");
        assert_eq!(t.tries(50, 50), 2, "it always worked, so two quiet presses say a lot");
        assert_eq!(t.tries(5, 10), 5, "half of the time: ln 0.05 / ln 0.5 = 4.3");
        assert_eq!(t.tries(1, 40), 6, "never more than the limit");
        assert_eq!(t.tries(9, 3), t.tries(9, 9), "more wins than tries is a mistake in the record, not a crash");
    }

    #[test]
    fn the_number_of_tries_keeps_its_promise() {
        let t = Tuning { tries_most: 200, ..Tuning::default() };
        for tries in 1..60 {
            for wins in 1..=tries {
                let works = f64::from(wins + 1) / f64::from(tries + 2);
                let missed = (1.0 - works).powi(i32::from(t.tries(wins, tries)));
                assert!(missed <= t.miss + 1e-9, "{wins} of {tries}: {missed}");
            }
        }
    }

    #[test]
    fn the_design_tells_the_truth_about_very_flaky_steps() {
        // MIND.md 1.7: one that works 3 times in 10 is missed about once in 8, because of the cap.
        let missed = 0.7_f64.powi(i32::from(Tuning::default().tries(3, 10)));
        assert!((0.11..0.13).contains(&missed), "{missed}");
    }

    #[test]
    fn waiting_stays_between_its_limits() {
        let t = Tuning::default();
        assert_eq!([t.settle(None), t.settle(Some(100)), t.settle(Some(900)), t.settle(Some(u32::MAX))], [600, 600, 1_800, 10_000]);
    }

    #[test]
    fn letters_are_counted_and_not_bytes() {
        assert_eq!([tokens(""), tokens("abcd"), tokens("abcde"), tokens("पाँच")], [0, 1, 2, 1]);
        assert_eq!(cut("पाँच rupees", 4), "पाँच…");
        assert_eq!(cut("short", 5), "short");
    }
}
