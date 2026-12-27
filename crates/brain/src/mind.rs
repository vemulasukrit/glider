//! The one small door between the live loop and `crates/mind`.

use glider_core::{Blocked, Effort, How, Item, Risk, Scene, Usage};

use crate::lines::{Cond, Line, Reach};

#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub model: String,
    pub effort: Effort,
    pub fast: bool,
}

/// What code saw after a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Seen {
    /// The wanted change was seen or read back.
    Confirmed,
    /// Something changed, but not all that was wanted.
    Partly,
    /// It was sent, and nothing can tell whether it worked. Never repeat this one blindly.
    CannotTell,
    /// Nothing changed at all.
    Nothing,
    /// It could not be done. Nothing was sent.
    Failed,
    /// The user or `consent` said no.
    Refused,
}

/// One step that was tried.
#[derive(Clone, Debug, PartialEq)]
pub struct Tried {
    pub goal: u64,
    /// By name and kind, never by number or place: `press button "Save"`. Typed text is left out.
    pub line: String,
    pub app: String,
    pub reach: Reach,
    pub seen: Seen,
    /// One short sentence of what code saw.
    pub note: String,
    pub at: f64,
}

/// Signs that the work is not going well. The brain counts them, the mind decides what they mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sign {
    ExpectFailed,
    SameStepAgain,
    BackAndForth,
    TargetMissing,
    LooksWithoutStep,
    BrokenLines,
    AskedForHelp,
    DoneButNot,
    UserSaidNo,
    MeasuredWrong,
}

/// Everything the mind may want to know before a model is asked.
pub struct Now<'a> {
    pub goal: u64,
    /// The user's own words of this task, oldest first.
    pub said: &'a [String],
    pub scene: &'a Scene,
    /// Model turns so far in this task. 0 = none yet.
    pub turns: u32,
    /// Tokens in this conversation so far.
    pub context: u64,
    pub tried: &'a [Tried],
    /// Since the last model turn.
    pub signs: &'a [Sign],
    /// None on the first turn of a task.
    pub lane: Option<&'a Lane>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Advice {
    /// None = stay on the same one.
    pub lane: Option<Lane>,
    /// Added to the next message, at its end: a memory, a lesson, a known dead end. Up to 300 tokens.
    pub note: String,
    /// Start a new conversation that begins with this summary.
    pub fresh: Option<String>,
    /// Lines that are known to do this. They run without a model, each checked on its own. By name only.
    pub ready: Vec<String>,
    /// Let a stronger model plan or check in the background meanwhile.
    pub helper: Option<Lane>,
    /// Take back this many of the newest undoable steps before anything else.
    pub undo: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    Done,
    Stopped,
    Failed,
    Replaced,
}

/// A step that is about to happen, after its target was found.
pub struct Step<'a> {
    pub goal: u64,
    pub line: &'a Line,
    /// By name and kind, like `Tried::line`.
    pub words: &'a str,
    pub app: &'a str,
    pub reach: Reach,
    pub scene: &'a Scene,
    pub item: Option<&'a Item>,
    /// What code found (`deeds`), never what the model says. None = no risk seen.
    pub risk: Option<Risk>,
    /// Who or what it is about, as read from the screen: `Deed::about`. Or empty.
    pub about: &'a str,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Gate {
    /// Go. The number belongs in `After::step`. `note` goes to the model with the next message.
    Go { step: u64, note: Option<String> },
    /// The same step again after so many milliseconds. No model call.
    Wait { ms: u32, why: String },
    /// Only with a new yes. The question replaces the usual one of `consent`, and earlier words of the
    /// user do not count for it. The number belongs in `After::step`. Nobody there = leave it out.
    Ask { step: u64, question: String },
    /// Leave it out and stop the batch. The text is the whole `FAILED:` line for the model.
    No(String),
}

/// What code saw after a step that was let through.
pub struct After<'a> {
    pub step: u64,
    pub tried: &'a Tried,
    pub scene: &'a Scene,
    pub how: How,
    pub blocked: Option<Blocked>,
    /// The exact error, or empty.
    pub error: &'a str,
    /// The `expect` that directly followed, with: was it true before, is it true now?
    pub wanted: Option<(&'a Cond, bool, bool)>,
    /// Did the picture of that spot change? None = nobody looked.
    pub pixels: Option<bool>,
    /// The user used mouse or keyboard meanwhile.
    pub user: bool,
    pub ms: u32,
}

/// The answer to "done".
#[derive(Clone, Debug, PartialEq)]
pub enum Claim {
    /// Checked by code. End the task.
    Proven,
    /// Hand this to the model and go on.
    NotYet(String),
    /// End the task, and tell the user what could not be checked. Empty = say nothing about it.
    CannotProve(String),
    /// A check still fails and no way is left. End the task and say what is missing.
    NotDone(String),
}

/// Words of the user, with how far they may be trusted.
pub struct Said<'a> {
    pub text: &'a str,
    /// Typed, or `Final` by `Call` or `Clip`.
    pub exact: bool,
    pub pasted: bool,
}

/// Every call returns within 5 ms. Slow work happens in the mind's own background.
pub trait Mind: Send + Sync {
    /// Asked before every model turn, and once with `turns` = 0 before the first.
    fn advise(&self, now: &Now) -> Advice;
    /// Asked before every step. The answer is why this is known to fail here; the step is then left out.
    fn dead_end(&self, line: &str, app: &str) -> Option<String>;
    fn tried(&self, t: &Tried);
    fn spent(&self, lane: &Lane, usage: &Usage);
    /// Connected seconds of the plan's voice.
    fn talked(&self, seconds: f32);
    fn over(&self, goal: u64, how: Over);
    /// The model asks to remember this. Only a proposal: the mind looks for it in the user's own words.
    fn remember(&self, _what: &str) {}
    /// Asked before every step, also those that come through `Brain::deck`, and before `consent`, so that
    /// nobody is asked about a step that cannot work. At most 5 ms. Writes nothing.
    fn gate(&self, s: &Step) -> Gate {
        match self.dead_end(s.words, s.app) {
            Some(why) => Gate::No(why),
            None => Gate::Go { step: 0, note: None },
        }
    }
    /// The user's yes is there and the step goes out now. For steps that must not happen twice this
    /// writes them down first and may take 50 ms. False = could not be written: do not send.
    fn sending(&self, _step: u64) -> bool {
        true
    }
    /// Told once for each step: after its `expect` if one follows directly, else when the next line starts
    /// or the answer ends.
    fn saw(&self, a: &After) {
        self.tried(a.tried);
    }
    /// The model wrote `done`, or the last step ran. May take up to 200 ms.
    fn claims_done(&self, _goal: u64, _text: &str, _scene: &Scene) -> Claim {
        Claim::CannotProve(String::new())
    }
    fn said(&self, _goal: u64, _w: &Said) {}
    /// The scene was read and nobody had acted. Finds late effects and restless controls.
    fn noticed(&self, _goal: u64, _scene: &Scene) {}
}

/// Remembers nothing. Uses simple fixed rules, so the brain is complete without `crates/mind`.
#[derive(Clone, Debug)]
pub struct NoMind {
    pub quick: Lane,
    pub strong: Lane,
}

impl Mind for NoMind {
    /// Starts with the quick model. Two different signs of trouble, or one clear one, bring in
    /// the strong model with a short summary instead of the whole past.
    fn advise(&self, now: &Now) -> Advice {
        let Some(lane) = now.lane else {
            return Advice { lane: Some(self.quick.clone()), ..Advice::default() };
        };
        let clear = now.signs.iter().any(|s| matches!(s, Sign::AskedForHelp | Sign::DoneButNot | Sign::MeasuredWrong));
        let different = now.signs.first().is_some_and(|first| now.signs.iter().any(|s| s != first));
        if !(clear || different) || lane.model == self.strong.model {
            return Advice::default();
        }
        // Whoever knows from the start that it is hard has no trouble yet, only much to think about, and mostly somebody
        // or something that waits for the answer. After failures it may take longer.
        let is_early = now.signs.iter().all(|s| matches!(s, Sign::AskedForHelp));
        let effort = if is_early { glider_core::Effort::Low } else { self.strong.effort };
        Advice { lane: Some(Lane { effort, ..self.strong.clone() }), fresh: Some(summary(now.said, now.tried, 12)), ..Advice::default() }
    }
    fn dead_end(&self, _: &str, _: &str) -> Option<String> {
        None
    }
    fn tried(&self, _: &Tried) {}
    fn spent(&self, _: &Lane, _: &Usage) {}
    fn talked(&self, _: f32) {}
    fn over(&self, _: u64, _: Over) {}
}

/// What somebody new must know: the user's words and the last steps.
pub fn summary(said: &[String], tried: &[Tried], last: usize) -> String {
    let mut out = String::from("The user said so far:\n");
    // The first words say what it is about, the newest ones what counts now.
    let skip = said.len().saturating_sub(8);
    for (n, words) in said.iter().enumerate() {
        if n == 0 || n >= skip {
            out += &format!("- {}\n", crate::words::cut(words, 600));
        }
    }
    if !tried.is_empty() {
        out += "Steps so far, the last ones:\n";
    }
    for t in &tried[tried.len().saturating_sub(last)..] {
        let word = match t.seen {
            Seen::Confirmed => "ok",
            Seen::Partly => "only partly",
            Seen::CannotTell => "sent, no change seen",
            Seen::Nothing => "changed nothing",
            Seen::Failed => "failed",
            Seen::Refused => "the user said no",
        };
        out += &format!("- {} -> {word}{}{}\n", t.line, if t.note.is_empty() { "" } else { ": " }, crate::words::cut(&t.note, 120));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(model: &str) -> Lane {
        Lane { model: model.into(), effort: Effort::Low, fast: false }
    }

    #[test]
    fn the_strong_model_comes_only_for_real_trouble() {
        let mind = NoMind { quick: lane("quick"), strong: lane("strong") };
        let (scene, quick, said) = (Scene::default(), lane("quick"), ["make it blue".to_string()]);
        let tried = [Tried { goal: 1, line: "press button \"Blue\"".into(), app: "paint".into(), reach: Reach::Lasting, seen: Seen::Nothing, note: String::new(), at: 0.0 }];
        let ask = |signs: &[Sign], lane: Option<&Lane>| mind.advise(&Now { goal: 1, said: &said, scene: &scene, turns: 1, context: 0, tried: &tried, signs, lane });
        assert_eq!(ask(&[], None).lane, Some(lane("quick")));
        for signs in [&[][..], &[Sign::TargetMissing], &[Sign::TargetMissing, Sign::TargetMissing]] {
            assert_eq!(ask(signs, Some(&quick)), Advice::default());
        }
        for signs in [&[Sign::AskedForHelp][..], &[Sign::DoneButNot], &[Sign::MeasuredWrong], &[Sign::ExpectFailed, Sign::TargetMissing]] {
            let advice = ask(signs, Some(&quick));
            assert_eq!(advice.lane, Some(lane("strong")));
            let fresh = advice.fresh.unwrap();
            assert!(fresh.contains("make it blue") && fresh.contains("press button \"Blue\" -> changed nothing"), "{fresh}");
        }
        assert_eq!(ask(&[Sign::AskedForHelp], Some(&lane("strong"))), Advice::default(), "there is nobody stronger");
    }
}
