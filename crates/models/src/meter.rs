//! Counts what a conversation costs, also while an answer is still being written.
//!
//! A request that is stopped halfway is paid for too: everything the model read, and
//! what it wrote until then. Leaving that out would let a spending limit be passed
//! without anyone noticing.

use glider_core::Usage;

use crate::prices::Prices;

#[derive(Debug, Default)]
pub struct Meter {
    total: Usage,
    running: Option<Running>,
}

#[derive(Debug)]
struct Running {
    read: Usage,
    letters: usize,
    prices: Prices,
}

impl Meter {
    /// The model has read the request and starts to answer.
    pub fn begin(&mut self, read: Usage, prices: Prices) {
        self.give_up();
        self.running = Some(Running { read, letters: 0, prices });
    }

    /// Some more letters of the answer arrived.
    pub fn wrote(&mut self, letters: usize) {
        if let Some(r) = &mut self.running {
            r.letters += letters;
        }
    }

    /// The answer is complete, so the real numbers are known.
    pub fn finish(&mut self, real: Usage) {
        self.running = None;
        self.total += real;
    }

    /// The answer broke off, or its real numbers never came. What is known so far counts.
    pub fn give_up(&mut self) -> Usage {
        let so_far = self.running.take().map(|r| r.so_far()).unwrap_or_default();
        self.total += so_far;
        so_far
    }

    /// What was added since the total was `before`.
    pub fn since(&self, before: Usage) -> Usage {
        let now = self.spent();
        Usage {
            input: now.input - before.input,
            cache_read: now.cache_read - before.cache_read,
            cache_write: now.cache_write - before.cache_write,
            output: now.output - before.output,
            cost: now.cost - before.cost,
        }
    }

    /// Everything so far, with an answer that is still running.
    pub fn spent(&self) -> Usage {
        let mut all = self.total;
        if let Some(r) = &self.running {
            all += r.so_far();
        }
        all
    }
}

impl Running {
    fn so_far(&self) -> Usage {
        let written = self.read.output.max(tokens_in(self.letters));
        let used = Usage { output: written, ..self.read };
        Usage { cost: self.prices.cost(&used), ..used }
    }
}

/// Four letters are roughly one token.
pub fn tokens_in(letters: usize) -> u64 {
    letters.div_ceil(4) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_that_was_stopped_still_counts() {
        let mut meter = Meter::default();
        let prices = Prices::flat(1.0, 10.0);
        meter.begin(Usage { input: 1_000_000, output: 1, ..Usage::default() }, prices);
        meter.wrote(400_000);
        assert_eq!(meter.spent().output, 100_000);
        assert!((meter.spent().cost - 2.0).abs() < 1e-9);
        meter.give_up();
        meter.give_up();
        assert!((meter.spent().cost - 2.0).abs() < 1e-9, "it counts once");
    }

    #[test]
    fn real_numbers_replace_the_estimate() {
        let mut meter = Meter::default();
        meter.begin(Usage { input: 10, ..Usage::default() }, Prices::flat(1.0, 1.0));
        meter.wrote(4_000);
        meter.finish(Usage { input: 10, output: 5, cost: 0.5, ..Usage::default() });
        assert_eq!(meter.spent(), Usage { input: 10, output: 5, cost: 0.5, ..Usage::default() });
    }
}
