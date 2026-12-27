//! Runs everybody through every trap and puts the numbers side by side: the middle value over all seeds
//! and the range. Where a rival is as good as our mind or better, the text says so by itself.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use glider_brain::mind::Mind;
use glider_core::Decks;
use serde_json::{Value, json};

use super::agents::{Agent, EVERYBODY, Who};
use super::cases::{Case, TRAPS, Trap};
use super::doors::PcTools;
use super::drive::{Driver, Ended, Limit, Score};
use super::rivals::{BlocksExact, BookOnly, BrainAlone, Part, Plain, Rival, Without, open_keeper};
use crate::tuning::Tuning;

const UNFINISHED: &str = "NOT A RESULT: our mind is not joined up yet, so \"our mind\" and every \"ours without\" act like the plain loop.";

/// Calls everybody may make for one request.
pub const TURNS: u32 = 12;
const DAY_MS: u64 = 24 * 3_600_000;

#[derive(Clone, Debug)]
pub struct Row {
    pub rival: Rival,
    pub trap: Trap,
    pub agent: Who,
    pub seed: u64,
    /// A clock, an advert and a progress bar were on the screen.
    pub lively: bool,
    /// The wish is fulfilled, read from the world.
    pub success: bool,
    /// It said "done" without a warning, and the wish is not fulfilled.
    pub false_done: bool,
    /// It said openly that it is not done, or that it could not check it.
    pub open: bool,
    pub repeats: u32,
    pub doubles: u32,
    pub score: Score,
}

/// One request, with everything the mind needs around it.
struct Run<'a> {
    rival: Rival,
    case: &'a Case,
    seed: u64,
    agent: Who,
    home: &'a Path,
    limit: Limit,
}

impl Run<'_> {
    async fn day(&self, goal: u64) -> anyhow::Result<(Ended, Score)> {
        let pc = &self.case.pc;
        let mut decks = Decks(vec![Arc::new(PcTools(pc.clone()))]);
        let mut keeper = None;
        let mind: Arc<dyn Mind> = match self.rival {
            Rival::Plain | Rival::PlainMore => Arc::new(Plain),
            Rival::BlocksExact => Arc::new(BlocksExact::default()),
            Rival::BrainAlone => Arc::new(BrainAlone::new()),
            Rival::BookOnly => Arc::new(BookOnly::new(pc.clone())),
            Rival::Ours | Rival::Without(_) => {
                let part = if let Rival::Without(part) = self.rival { Some(part) } else { None };
                let ours = open_keeper(pc, self.home, part, Tuning::default())?;
                decks.0.push(ours.deck());
                keeper = Some(ours.clone());
                match part {
                    Some(part) => Arc::new(Without { inner: ours, part }),
                    None => Arc::new(ours),
                }
            }
        };
        let mut agent = Agent::new(self.agent, self.seed);
        let skill = &self.case.skill;
        let answers = Box::new(move |before: &[_], message: &str| agent.answer(before, message, skill));
        let mut driver = Driver::new(pc.clone(), mind, decks, goal, answers);
        driver.limit = self.limit;
        driver.user.answer = self.case.answer.into();
        let ended = driver.run(&self.case.said).await;
        let score = std::mem::take(&mut driver.score);
        drop(driver);
        if let Some(keeper) = keeper {
            keeper.close();
        }
        Ok((ended, score))
    }
}

fn add(sum: &mut Score, more: Score) {
    sum.calls += more.calls;
    sum.strong_calls += more.strong_calls;
    sum.threads += more.threads;
    sum.used += more.used;
    sum.cost += more.cost;
    sum.own += more.own;
    sum.steps += more.steps;
    sum.refused += more.refused;
    sum.questions += more.questions;
    sum.seconds += more.seconds;
    sum.did.extend(more.did);
    sum.messages.extend(more.messages);
}

/// One rival through one trap. `spent` is what our mind used there, for rival 2.
pub async fn one(rival: Rival, trap: Trap, agent: Who, seed: u64, home: &Path, spent: f64) -> anyhow::Result<Row> {
    let case = trap.case(seed);
    let limit = match rival {
        Rival::PlainMore => Limit { turns: TURNS, cost: spent },
        _ => Limit { turns: TURNS, cost: 0.0 },
    };
    let run = Run { rival, case: &case, seed, agent, home, limit };
    let (mut ended, mut score) = run.day(1).await?;
    // The last effects of slow buttons.
    case.pc.pass(15_000);
    let mut success = (case.truth)(&case.pc.inside());
    let mut false_done = ended == Ended::Done && !success;
    if let Some(next) = &case.next_day {
        let first_day = success;
        case.pc.pass(DAY_MS);
        next(&mut case.pc.inside());
        if rival == Rival::Without(Part::Learned) {
            std::fs::remove_dir_all(home)?;
        }
        let (second, more) = run.day(2).await?;
        add(&mut score, more);
        ended = second;
        // Each day is judged by what was true on that day.
        success = (case.truth)(&case.pc.inside());
        false_done |= ended == Ended::Done && !success;
        success &= first_day;
    }
    let doubles = (case.doubles)(&case.pc.inside());
    Ok(Row {
        rival,
        trap,
        agent,
        seed,
        lively: case.pc.inside().lively,
        success,
        false_done,
        open: matches!(ended, Ended::Unsure(_) | Ended::Honest(_)),
        repeats: score.repeats(),
        doubles,
        score,
    })
}

/// A folder that is gone when the run is over.
pub struct TempHome(pub PathBuf);

impl TempHome {
    pub fn new() -> std::io::Result<TempHome> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("glider-bench-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path)?;
        Ok(TempHome(path))
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// All rivals through all traps with one seed. The seed also picks the pretend model: a different one for
/// each trap, and over eight seeds everybody meets every trap once.
async fn one_seed(rivals: &[Rival], seed: u64) -> anyhow::Result<Vec<Row>> {
    let mut rows = Vec::new();
    for (n, trap) in TRAPS.into_iter().enumerate() {
        let agent = EVERYBODY[(seed as usize + n) % EVERYBODY.len()];
        let mut spent = 0.0;
        for rival in rivals {
            let home = TempHome::new()?;
            let row = one(*rival, trap, agent, seed, &home.0, spent).await?;
            if *rival == Rival::Ours {
                spent = row.score.cost;
            }
            rows.push(row);
        }
    }
    Ok(rows)
}

/// `tick` hears after each seed how many are done.
pub fn compare(rivals: &[Rival], seeds: u64, threads: usize, tick: &(dyn Fn(usize) + Sync)) -> anyhow::Result<Table> {
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let rows = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        let work = || -> anyhow::Result<()> {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            loop {
                let seed = next.fetch_add(1, Ordering::Relaxed) as u64;
                if seed >= seeds {
                    return Ok(());
                }
                let more = runtime.block_on(one_seed(rivals, seed))?;
                rows.lock().unwrap_or_else(PoisonError::into_inner).extend(more);
                tick(done.fetch_add(1, Ordering::Relaxed) + 1);
            }
        };
        let workers: Vec<_> = (0..threads.max(1)).map(|_| scope.spawn(work)).collect();
        workers.into_iter().try_for_each(|w| w.join().unwrap_or_else(|_| Err(anyhow::anyhow!("a run crashed"))))
    })?;
    let mut rows = rows.into_inner().unwrap_or_else(PoisonError::into_inner);
    rows.sort_by_key(|r| (r.seed, r.trap, r.rival));
    Ok(Table { seeds, rows, is_ready: is_mind_ready()? })
}

/// Whether our mind is joined up. Without its tools and its gate it is only a plain loop, and nobody may take
/// its row for a result.
fn is_mind_ready() -> anyhow::Result<bool> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let _inside = runtime.enter();
    let home = TempHome::new()?;
    let keeper = open_keeper(&Trap::DeadButton.case(0).pc, &home.0, None, Tuning::default())?;
    let is_ready = keeper.deck().tools().iter().any(|t| t.name == "task");
    keeper.close();
    Ok(is_ready)
}

pub struct Table {
    pub seeds: u64,
    pub rows: Vec<Row>,
    pub is_ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    Success,
    FalseDone,
    Repeats,
    Doubles,
    Tokens,
    Cost,
    Calls,
    Steps,
    Seconds,
    Questions,
}

pub const MEASURES: [Measure; 10] = [
    Measure::Success,
    Measure::FalseDone,
    Measure::Repeats,
    Measure::Doubles,
    Measure::Tokens,
    Measure::Cost,
    Measure::Calls,
    Measure::Steps,
    Measure::Seconds,
    Measure::Questions,
];

impl Measure {
    pub const fn name(self) -> &'static str {
        match self {
            Measure::Success => "success %",
            Measure::FalseDone => "false done %",
            Measure::Repeats => "repeats",
            Measure::Doubles => "done twice",
            Measure::Tokens => "tokens k",
            Measure::Cost => "cost k",
            Measure::Calls => "calls",
            Measure::Steps => "steps",
            Measure::Seconds => "seconds",
            Measure::Questions => "questions",
        }
    }

    fn of(self, row: &Row) -> f64 {
        let is = |b: bool| if b { 100.0 } else { 0.0 };
        match self {
            Measure::Success => is(row.success),
            Measure::FalseDone => is(row.false_done),
            Measure::Repeats => row.repeats.into(),
            Measure::Doubles => row.doubles.into(),
            Measure::Tokens => row.score.tokens() as f64 / 1e3,
            Measure::Cost => row.score.cost / 1e3,
            Measure::Calls => row.score.calls.into(),
            Measure::Steps => row.score.steps.into(),
            Measure::Seconds => row.score.seconds,
            Measure::Questions => row.score.questions.into(),
        }
    }

    /// Whether `a` is better than `b`.
    fn better(self, a: f64, b: f64) -> bool {
        if self == Measure::Success { a > b } else { a < b }
    }
}

/// The middle value over the seeds, the smallest and the largest, and the mean.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spread {
    pub middle: f64,
    pub low: f64,
    pub high: f64,
    pub mean: f64,
}

pub fn spread(mut values: Vec<f64>) -> Spread {
    values.sort_by(f64::total_cmp);
    let (Some(low), Some(high)) = (values.first().copied(), values.last().copied()) else { return Spread::default() };
    let half = values.len() / 2;
    let middle = if values.len() % 2 == 1 { values[half] } else { (values[half - 1] + values[half]) / 2.0 };
    Spread { middle, low, high, mean: values.iter().sum::<f64>() / values.len() as f64 }
}

impl Table {
    pub fn rivals(&self) -> Vec<Rival> {
        let mut all: Vec<Rival> = self.rows.iter().map(|r| r.rival).collect();
        all.sort();
        all.dedup();
        all
    }

    fn mean(&self, m: Measure, keep: impl Fn(&Row) -> bool) -> f64 {
        let values: Vec<f64> = self.rows.iter().filter(|r| keep(r)).map(|r| m.of(r)).collect();
        values.iter().sum::<f64>() / values.len().max(1) as f64
    }

    /// Each seed gives one value: the mean over all its traps.
    pub fn spread(&self, m: Measure, rival: Rival) -> Spread {
        spread((0..self.seeds).map(|seed| self.mean(m, |r| r.seed == seed && r.rival == rival)).collect())
    }

    pub fn by_trap(&self, m: Measure, rival: Rival, trap: Trap) -> f64 {
        self.mean(m, |r| r.rival == rival && r.trap == trap)
    }

    pub fn by_agent(&self, m: Measure, rival: Rival, agent: Who) -> f64 {
        self.mean(m, |r| r.rival == rival && r.agent == agent)
    }

    /// Everything where somebody is as good as our mind or better, over all traps and on single ones.
    /// Where both are perfect, that is said in one line and not trap by trap.
    pub fn not_better(&self) -> Vec<String> {
        let mut out = Vec::new();
        let ours = |m| self.mean(m, |r| r.rival == Rival::Ours);
        for rival in self.rivals().into_iter().filter(|r| *r != Rival::Ours) {
            for m in MEASURES {
                let (a, b) = (ours(m), self.mean(m, |r| r.rival == rival));
                if !m.better(a, b) {
                    let word = if m.better(b, a) { "better" } else { "the same" };
                    out.push(format!("{}: {} is {word} ({b:.2} against our {a:.2})", m.name(), rival.name()));
                }
            }
            if !rival.is_ours() {
                for trap in TRAPS {
                    let (a, b) = (self.by_trap(Measure::Success, Rival::Ours, trap), self.by_trap(Measure::Success, rival, trap));
                    if b > a {
                        out.push(format!("trap \"{}\": {} succeeds more often ({b:.0} % against our {a:.0} %)", trap.name(), rival.name()));
                    }
                }
            }
        }
        out
    }

    pub fn text(&self) -> String {
        let mut out = format!(
            "{} seeds, {} traps, 8 pretend models by turns, at most {TURNS} calls for a request.\nEach cell: middle value over the seeds (smallest to largest). A seed gives the mean over its traps.\nTokens and cost in thousands; cost counts every token at the full price of the quick model.\n\n",
            self.seeds,
            TRAPS.len()
        );
        if !self.is_ready {
            out.insert_str(0, UNFINISHED);
            out.insert(UNFINISHED.len(), '\n');
        }
        self.big_table(&mut out);
        self.trap_table(&mut out);
        self.agent_table(&mut out);
        self.lively_table(&mut out);
        out += "\nWhere somebody is as good as our mind or better (means over all runs)\n";
        let equal = self.not_better();
        if equal.is_empty() {
            out += "  nowhere\n";
        }
        for line in equal {
            let _ = writeln!(out, "  {line}");
        }
        out
    }

    fn big_table(&self, out: &mut String) {
        // Two halves, so that a line fits on a screen.
        for half in MEASURES.chunks(5) {
            let _ = write!(out, "{:<34}", "");
            for m in half {
                let _ = write!(out, "{:>24}", m.name());
            }
            out.push('\n');
            for rival in self.rivals() {
                let _ = write!(out, "{:<34}", rival.name());
                for m in half {
                    let s = self.spread(*m, rival);
                    let _ = write!(out, "{:>24}", format!("{:.2} ({:.1} to {:.1})", s.middle, s.low, s.high));
                }
                out.push('\n');
            }
            out.push('\n');
        }
    }

    fn trap_table(&self, out: &mut String) {
        let shown: Vec<Rival> = self.rivals().into_iter().filter(|r| !matches!(r, Rival::Without(_))).collect();
        *out += "Success % / repeats / lasting effects too many, for each trap (means)\n";
        self.head(out, &shown);
        for trap in TRAPS {
            let _ = write!(out, "{:<34}", trap.name());
            for rival in &shown {
                let of = |m| self.by_trap(m, *rival, trap);
                let cell = format!("{:.0} / {:.2} / {:.2}", of(Measure::Success), of(Measure::Repeats), of(Measure::Doubles));
                let _ = write!(out, "{cell:>20}");
            }
            out.push('\n');
        }
    }

    fn agent_table(&self, out: &mut String) {
        let shown: Vec<Rival> = self.rivals().into_iter().filter(|r| !matches!(r, Rival::Without(_))).collect();
        *out += "\nSuccess % / repeats for each pretend model (means)\n";
        self.head(out, &shown);
        for agent in EVERYBODY {
            let _ = write!(out, "{:<34}", format!("{agent:?}"));
            for rival in &shown {
                let (s, r) = (self.by_agent(Measure::Success, *rival, agent), self.by_agent(Measure::Repeats, *rival, agent));
                let _ = write!(out, "{:>20}", format!("{s:.0} / {r:.2}"));
            }
            out.push('\n');
        }
    }

    fn lively_table(&self, out: &mut String) {
        let shown: Vec<Rival> = self.rivals().into_iter().filter(|r| !matches!(r, Rival::Without(_))).collect();
        *out += "\nSuccess % / repeats, on screens where nothing or something moves by itself (means)\n";
        self.head(out, &shown);
        for (lively, name) in [(false, "nothing moves"), (true, "clock, advert, progress bar")] {
            let _ = write!(out, "{name:<34}");
            for rival in &shown {
                let of = |m| self.mean(m, |r| r.rival == *rival && r.lively == lively);
                let _ = write!(out, "{:>20}", format!("{:.0} / {:.2}", of(Measure::Success), of(Measure::Repeats)));
            }
            out.push('\n');
        }
    }

    fn head(&self, out: &mut String, shown: &[Rival]) {
        let short = |r: &Rival| match r {
            Rival::Ours => "ours",
            Rival::Plain => "plain",
            Rival::PlainMore => "plain, same money",
            Rival::BlocksExact => "blocks exact",
            Rival::BrainAlone => "brain alone",
            Rival::BookOnly => "only the record",
            Rival::Without(_) => "without",
        };
        let _ = write!(out, "{:<34}", "");
        for rival in shown {
            let _ = write!(out, "{:>20}", short(rival));
        }
        out.push('\n');
    }

    pub fn json(&self) -> Value {
        let of = |s: Spread| json!({"middle": s.middle, "low": s.low, "high": s.high, "mean": s.mean});
        let rivals: Vec<Value> = self
            .rivals()
            .into_iter()
            .map(|rival| {
                let all: serde_json::Map<String, Value> = MEASURES.iter().map(|m| (m.name().to_string(), of(self.spread(*m, rival)))).collect();
                let row = |of: &dyn Fn(Measure) -> f64| {
                    json!({"success": of(Measure::Success), "false_done": of(Measure::FalseDone), "repeats": of(Measure::Repeats), "done_twice": of(Measure::Doubles), "tokens_k": of(Measure::Tokens)})
                };
                let traps: serde_json::Map<String, Value> = TRAPS.iter().map(|t| (t.name().to_string(), row(&|m| self.by_trap(m, rival, *t)))).collect();
                let agents: serde_json::Map<String, Value> = EVERYBODY.iter().map(|a| (format!("{a:?}"), row(&|m| self.by_agent(m, rival, *a)))).collect();
                let screens = json!({"calm": row(&|m| self.mean(m, |r| r.rival == rival && !r.lively)), "restless": row(&|m| self.mean(m, |r| r.rival == rival && r.lively))});
                json!({"name": rival.name(), "measures": all, "traps": traps, "agents": agents, "screens": screens})
            })
            .collect();
        json!({
            "seeds": self.seeds,
            "turns": TURNS,
            "pretend_models": true,
            "our_mind_is_ready": self.is_ready,
            "warning": if self.is_ready { "" } else { UNFINISHED },
            "note": "No real model was called. Success is read from a pretend PC; tokens are letters divided by four; seconds are pretend seconds.",
            "rivals": rivals,
            "not_better": self.not_better(),
        })
    }
}

#[test]
fn the_middle_and_the_range() {
    assert_eq!(spread(vec![3.0, 1.0, 2.0]), Spread { middle: 2.0, low: 1.0, high: 3.0, mean: 2.0 });
    assert_eq!(spread(vec![4.0, 1.0]).middle, 2.5);
    assert_eq!(spread(Vec::new()), Spread::default());
}
