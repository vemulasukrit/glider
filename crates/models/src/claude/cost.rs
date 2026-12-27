//! What one answer from Claude cost.

use anthropic::types::beta::messages::{BetaIterationsUsageItem, BetaUsage};
use glider_core::{Engine, Usage};

use crate::prices::{Prices, or_dearest, sent};

/// Dollars for one web search. Reading a page costs nothing but its tokens.
const SEARCH: f64 = 0.01;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bill {
    pub used: Usage,
    /// Everything the model itself was sent, without what its adviser read.
    pub context: u64,
}

/// One request can run the model several times, when it searches the web or asks its
/// adviser. Each run is listed and priced on its own, because the dearer rate for long
/// requests looks at one run at a time and an adviser has prices of its own.
pub fn bill(usage: &BetaUsage, prices: &Prices) -> Bill {
    let mut bill = Bill::default();
    let mut own_runs = 0;
    for item in usage.iterations.iter().flatten() {
        match item {
            BetaIterationsUsageItem::Message(run) => {
                own_runs += 1;
                let used = tokens(
                    run.input_tokens,
                    run.cache_read_input_tokens,
                    run.cache_creation_input_tokens,
                    run.output_tokens,
                );
                bill.context = sent(&used);
                bill.used += priced(used, prices);
            }
            BetaIterationsUsageItem::AdvisorMessage(run) => {
                let used = tokens(
                    run.input_tokens,
                    run.cache_read_input_tokens,
                    run.cache_creation_input_tokens,
                    run.output_tokens,
                );
                bill.used += priced(used, &or_dearest(run.model.as_str(), &Engine::Claude));
            }
            _ => {}
        }
    }
    if own_runs == 0 {
        let used = tokens(
            usage.input_tokens,
            usage.cache_read_input_tokens.unwrap_or_default(),
            usage.cache_creation_input_tokens.unwrap_or_default(),
            usage.output_tokens,
        );
        bill.context = sent(&used);
        bill.used += priced(used, prices);
    }
    let searches = usage.server_tool_use.as_ref().map_or(0, |s| s.web_search_requests.max(0));
    bill.used.cost += searches as f64 * SEARCH;
    bill
}

fn priced(used: Usage, prices: &Prices) -> Usage {
    Usage { cost: prices.cost(&used), ..used }
}

fn tokens(input: i64, cache_read: i64, cache_write: i64, output: i64) -> Usage {
    let count = |n: i64| u64::try_from(n).unwrap_or_default();
    Usage {
        input: count(input),
        cache_read: count(cache_read),
        cache_write: count(cache_write),
        output: count(output),
        cost: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bill_for(usage: serde_json::Value) -> Bill {
        let usage: BetaUsage = serde_json::from_value(usage).unwrap();
        bill(&usage, &crate::prices::find("claude-haiku-5-5").unwrap().prices)
    }

    #[test]
    fn a_plain_answer() {
        let b = bill_for(json!({
            "input_tokens": 100, "cache_read_input_tokens": 8_000, "cache_creation_input_tokens": 1_000, "output_tokens": 200
        }));
        assert_eq!(b.context, 9_100);
        assert_eq!((b.used.input, b.used.cache_read, b.used.cache_write, b.used.output), (100, 8_000, 1_000, 200));
        let dollars = (100.0 * 0.10 + 8_000.0 * 0.01 + 1_000.0 * 0.125 + 200.0 * 0.50) / 1e6;
        assert!((b.used.cost - dollars).abs() < 1e-12);
    }

    #[test]
    fn the_adviser_is_paid_at_its_own_price() {
        let b = bill_for(json!({
            "input_tokens": 2_100, "output_tokens": 60, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0,
            "iterations": [
                { "type": "message", "model": "claude-haiku-5-5", "input_tokens": 1_000, "output_tokens": 20, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0 },
                { "type": "advisor_message", "model": "claude-opus-5-6", "input_tokens": 3_000, "output_tokens": 500, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0 },
                { "type": "message", "model": "claude-haiku-5-5", "input_tokens": 1_100, "output_tokens": 40, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0 }
            ]
        }));
        assert_eq!(b.context, 1_100, "what the adviser read does not fill the model's own memory");
        let dollars = (2_100.0 * 0.10 + 60.0 * 0.50 + 3_000.0 * 4.0 + 500.0 * 20.0) / 1e6;
        assert!((b.used.cost - dollars).abs() < 1e-12, "{}", b.used.cost);
    }

    #[test]
    fn each_run_is_judged_alone_and_searches_cost_extra() {
        let run = |input: u64| json!({ "type": "message", "model": null, "input_tokens": input, "output_tokens": 0, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0 });
        let b = bill_for(json!({
            "input_tokens": 160_000, "output_tokens": 0,
            "server_tool_use": { "web_search_requests": 2, "web_fetch_requests": 1 },
            "iterations": [run(60_000), run(100_000)]
        }));
        assert!((b.used.cost - (0.016 + 0.02)).abs() < 1e-12, "{}", b.used.cost);
    }
}
