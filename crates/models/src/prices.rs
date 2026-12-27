//! The models Glider knows, and what they cost.
//!
//! Prices are US dollars per million tokens, checked against the providers' price
//! pages in December 2026.

use glider_core::{Engine, Usage};

/// One model, with everything needed to show it, to use it well and to work out its cost.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub id: &'static str,
    /// Short friendly name: "Haiku 5.5".
    pub name: &'static str,
    pub engine: Engine,
    /// One plain sentence about it.
    pub about: &'static str,
    pub prices: Prices,
    /// The most tokens it can read at once.
    pub context: u32,
    /// The most tokens it can write in one answer.
    pub max_output: u32,
    /// Can be sent pictures.
    pub sees: bool,
    /// Has a built-in tool for clicking and typing.
    pub computer: bool,
    /// The largest picture that is worth sending, width and height.
    pub picture_box: (u32, u32),
}

/// Dollars per million tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rates {
    pub input: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub output: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Prices {
    pub normal: Rates,
    /// Dearer rates for long requests. They count for the whole request as soon as
    /// everything sent, cached or not, is more than this many tokens.
    pub long: Option<(u64, Rates)>,
}

impl Prices {
    /// One price for reading and one for writing, for services without cache prices.
    pub const fn flat(input: f64, output: f64) -> Prices {
        Prices { normal: Rates { input, cache_read: input, cache_write: input, output }, long: None }
    }

    /// The rates for a request that sends this many tokens.
    pub fn rates(&self, sent: u64) -> Rates {
        match self.long {
            Some((step, dearer)) if sent > step => dearer,
            _ => self.normal,
        }
    }

    /// What one request costs, in dollars. `cost` inside `used` is ignored.
    pub fn cost(&self, used: &Usage) -> f64 {
        let r = self.rates(sent(used));
        let millionths = used.input as f64 * r.input
            + used.cache_read as f64 * r.cache_read
            + used.cache_write as f64 * r.cache_write
            + used.output as f64 * r.output;
        millionths / 1e6
    }
}

/// Everything that was sent, cached or not.
pub(crate) fn sent(used: &Usage) -> u64 {
    used.input + used.cache_read + used.cache_write
}

const fn rates(input: f64, cache_read: f64, cache_write: f64, output: f64) -> Rates {
    Rates { input, cache_read, cache_write, output }
}

/// The same price however long the request is.
const fn always(normal: Rates) -> Prices {
    Prices { normal, long: None }
}

const fn claude(id: &'static str, name: &'static str, about: &'static str, prices: Prices) -> Model {
    Model {
        id,
        name,
        engine: Engine::Claude,
        about,
        prices,
        context: 1_000_000,
        max_output: 128_000,
        sees: true,
        computer: true,
        // 42 x 28 squares of 28 pixels: 1,176 tokens, with nothing wasted at the edges.
        picture_box: (1176, 784),
    }
}

const fn gpt(id: &'static str, name: &'static str, about: &'static str, normal: Rates, long: Rates) -> Model {
    Model {
        id,
        name,
        engine: Engine::OpenAi,
        about,
        prices: Prices { normal, long: Some((272_000, long)) },
        context: 1_050_000,
        max_output: 128_000,
        sees: true,
        computer: true,
        // 47 x 32 squares of 32 pixels: about 1,800 tokens.
        picture_box: (1504, 1003),
    }
}

/// The models to offer, the best choice of each provider first.
static OFFERED: [Model; 8] = [
    claude(
        "claude-haiku-5-5",
        "Haiku 5.5",
        "Fast and very cheap, and good enough for almost everything.",
        Prices { normal: rates(0.10, 0.01, 0.125, 0.50), long: Some((100_000, rates(0.50, 0.05, 0.625, 2.50))) },
    ),
    claude(
        "claude-sonnet-5-6",
        "Sonnet 5.6",
        "Slower and more careful, for long or fiddly jobs.",
        always(rates(2.0, 0.10, 2.50, 10.0)),
    ),
    claude(
        "claude-opus-5-6",
        "Opus 5.6",
        "Very strong, and best as the adviser that the quick model asks when it is stuck.",
        always(rates(4.0, 0.20, 5.0, 20.0)),
    ),
    claude(
        "claude-fable-5-2",
        "Fable 5.2",
        "The strongest Claude, for the hardest problems only.",
        always(rates(8.0, 0.20, 10.0, 40.0)),
    ),
    gpt(
        "gpt-6-luna",
        "GPT-6 Luna",
        "OpenAI's fast and very cheap model.",
        rates(0.10, 0.01, 0.125, 0.50),
        rates(0.20, 0.02, 0.25, 0.75),
    ),
    gpt(
        "gpt-6.1-terra",
        "GPT-6.1 Terra",
        "A step up from Luna, for longer jobs.",
        rates(1.0, 0.05, 1.25, 5.0),
        rates(2.0, 0.10, 2.50, 7.50),
    ),
    gpt(
        "gpt-6.2-sol",
        "GPT-6.2 Sol",
        "Strong and careful, and slower.",
        rates(2.0, 0.10, 2.50, 10.0),
        rates(4.0, 0.20, 5.0, 15.0),
    ),
    gpt(
        "gpt-6.3-astra",
        "GPT-6.3 Astra",
        "OpenAI's strongest, for the hardest problems only.",
        rates(8.0, 0.40, 10.0, 40.0),
        rates(16.0, 0.80, 20.0, 60.0),
    ),
];

/// Older models that still work. They are not offered, but whoever names one still
/// gets the right price.
static OLDER: [Model; 6] = [
    claude("claude-opus-5-5", "Opus 5.5", "The Opus before 5.6.", always(rates(4.0, 0.20, 5.0, 20.0))),
    claude("claude-sonnet-5-5", "Sonnet 5.5", "The Sonnet before 5.6.", always(rates(2.0, 0.10, 2.50, 10.0))),
    claude("claude-opus-5", "Opus 5", "An older Opus.", always(rates(5.0, 0.50, 6.25, 25.0))),
    claude("claude-sonnet-5", "Sonnet 5", "An older Sonnet.", always(rates(2.0, 0.20, 2.50, 10.0))),
    claude("claude-fable-5-1", "Fable 5.1", "The Fable before 5.2.", always(rates(10.0, 0.25, 12.50, 50.0))),
    Model {
        id: "claude-haiku-4-5",
        name: "Haiku 4.5",
        engine: Engine::Claude,
        about: "An older Haiku.",
        prices: always(rates(1.0, 0.10, 1.25, 5.0)),
        context: 200_000,
        max_output: 64_000,
        sees: true,
        computer: false,
        picture_box: (1176, 784),
    },
];

/// The models to offer in settings.
pub fn all() -> &'static [Model] {
    &OFFERED
}

/// Any model whose price is known, also with a date at the end of its name.
pub fn find(id: &str) -> Option<&'static Model> {
    let id = without_date(id.trim());
    OFFERED.iter().chain(&OLDER).find(|m| m.id == id)
}

/// The prices to count with. A model that is not in the list is counted at the dearest
/// known price of its provider, so a spending limit stops too early rather than too late.
pub(crate) fn or_dearest(id: &str, engine: &Engine) -> Prices {
    if let Some(known) = find(id) {
        return known.prices;
    }
    let of_provider = OFFERED.iter().filter(|m| m.engine == *engine);
    of_provider.map(|m| m.prices).max_by(|a, b| a.normal.input.total_cmp(&b.normal.input)).unwrap_or_default()
}

/// Cuts a date such as `-20251001` or `-2026-10-01` off the end.
fn without_date(id: &str) -> &str {
    for shape in ["-dddddddd", "-dddd-dd-dd"] {
        let Some(cut) = id.len().checked_sub(shape.len()) else { continue };
        let fits = id.as_bytes()[cut..].iter().zip(shape.as_bytes()).all(|(c, want)| match want {
            b'd' => c.is_ascii_digit(),
            _ => c == want,
        });
        if fits {
            return &id[..cut];
        }
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(input: u64, cache_read: u64, cache_write: u64, output: u64) -> Usage {
        Usage { input, cache_read, cache_write, output, cost: 0.0 }
    }

    fn cost(id: &str, u: Usage) -> f64 {
        find(id).unwrap().prices.cost(&u)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn haiku_costs_five_times_more_above_the_step() {
        // Exactly 100,000 tokens is still the low price, and cached ones count.
        assert!(close(
            cost("claude-haiku-5-5", used(1_000, 98_000, 1_000, 1_000)),
            0.0001 + 0.00098 + 0.000125 + 0.0005
        ));
        assert!(close(
            cost("claude-haiku-5-5", used(1_001, 98_000, 1_000, 1_000)),
            0.0005005 + 0.0049 + 0.000625 + 0.0025
        ));
    }

    #[test]
    fn openai_has_a_step_too() {
        assert!(close(cost("gpt-6.1-terra", used(272_000, 0, 0, 1_000)), 0.272 + 0.005));
        assert!(close(cost("gpt-6.1-terra", used(272_001, 0, 0, 1_000)), 0.544002 + 0.0075));
    }

    #[test]
    fn dates_in_names_do_not_matter() {
        assert_eq!(find("claude-haiku-4-5-20251001").unwrap().name, "Haiku 4.5");
        assert_eq!(find("gpt-6-luna-2026-10-01").unwrap().name, "GPT-6 Luna");
        assert_eq!(find(" claude-opus-5-6 ").unwrap().name, "Opus 5.6");
        assert!(find("claude-haiku-5-55").is_none());
        assert!(find("é-2026-10-01").is_none());
    }

    #[test]
    fn unknown_models_are_never_counted_too_cheap() {
        assert_eq!(or_dearest("claude-next-9", &Engine::Claude).normal.input, 8.0);
        assert_eq!(or_dearest("gpt-9", &Engine::OpenAi).normal.input, 8.0);
        assert_eq!(or_dearest("claude-haiku-5-5", &Engine::Claude).normal.input, 0.10);
    }

    #[test]
    fn names_are_unique_and_pictures_fit_the_limits() {
        for (n, m) in OFFERED.iter().chain(&OLDER).enumerate() {
            assert!(OFFERED.iter().chain(&OLDER).skip(n + 1).all(|o| o.id != m.id && o.name != m.name));
            assert!(m.picture_box.0 <= 2576 && m.picture_box.1 <= 2576, "{}", m.id);
            assert!(m.about.ends_with('.') && !m.name.is_empty());
        }
    }
}
