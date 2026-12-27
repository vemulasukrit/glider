//! What differs between the Claude models.

/// How a model thinks before it answers, and whether that can be turned off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thinking {
    /// Thinks unless told not to.
    Optional,
    /// Always thinks. A low effort keeps it short.
    Always,
    /// Can be told to think only between tool calls (Sonnet 5.5).
    BetweenTools,
    /// Thinks only when asked.
    OnRequest,
    /// Too old for thinking that adapts itself.
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    /// Has the newest built-in computer tool. Older models get our own instead.
    pub computer: bool,
    /// Understands an effort level.
    pub effort: bool,
    pub thinking: Thinking,
}

/// Works out what a model can do from its name. A name nobody has heard of is taken for a
/// model newer than this program, and those have been following the newest rules.
pub fn kind(id: &str) -> Kind {
    let (family, version) = family_and_version(id);
    let thinking = match (family, version) {
        ("haiku", (5, 5)) | ("opus" | "sonnet", (5, 0)) => Thinking::Optional,
        ("sonnet", (5, 5)) => Thinking::BetweenTools,
        (_, (4, 6..)) => Thinking::OnRequest,
        (_, (1..=4, _)) => Thinking::Never,
        _ => Thinking::Always,
    };
    let modern = !matches!(version, (1..=4, _));
    Kind { computer: modern, effort: thinking != Thinking::Never, thinking }
}

/// Splits "claude-opus-5-6" into ("opus", (5, 6)). A date at the end is not a version.
fn family_and_version(id: &str) -> (&str, (u32, u32)) {
    let mut parts = id.trim().split('-').skip(1);
    let family = parts.next().unwrap_or_default();
    let mut number = || parts.next().filter(|p| p.len() <= 2).and_then(|p| p.parse().ok()).unwrap_or_default();
    (family, (number(), number()))
}

/// True if the API lets `model` ask `adviser` for advice. A model gains nothing from
/// asking itself, so that is never done, although it is allowed.
pub fn may_advise(model: &str, adviser: &str) -> bool {
    let (family, version) = family_and_version(model);
    let (other, other_version) = family_and_version(adviser);
    if (family, version) == (other, other_version) {
        return false;
    }
    let top = matches!(other, "fable" | "mythos");
    let strong_opus = other == "opus" && other_version >= (5, 0);
    match (family, version) {
        ("fable" | "mythos", (5, 1..)) => top && other_version >= version,
        ("fable" | "mythos", _) | ("opus", (5, _)) | ("sonnet", (5, 6)) => top || strong_opus,
        ("sonnet", (5, 5)) => top || strong_opus || (other == "sonnet" && other_version == (5, 6)),
        ("haiku", (5, 5)) => {
            top || (other == "opus" && other_version >= (4, 7)) || (other == "sonnet" && other_version >= (5, 0))
        }
        // Not in the published list. The API has the last word.
        _ => top || strong_opus,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_models_have_the_documented_abilities() {
        for (id, computer, thinking) in [
            ("claude-haiku-5-5", true, Thinking::Optional),
            ("claude-opus-5-6", true, Thinking::Always),
            ("claude-sonnet-5-6", true, Thinking::Always),
            ("claude-sonnet-5-5", true, Thinking::BetweenTools),
            ("claude-opus-5", true, Thinking::Optional),
            ("claude-fable-5-2", true, Thinking::Always),
            ("claude-opus-4-8", false, Thinking::OnRequest),
            ("claude-haiku-4-5-20251001", false, Thinking::Never),
            ("claude-haiku-7", true, Thinking::Always),
            ("something else", true, Thinking::Always),
        ] {
            let k = kind(id);
            assert_eq!((k.computer, k.thinking), (computer, thinking), "{id}");
        }
        assert!(!kind("claude-haiku-4-5").effort);
    }

    #[test]
    fn only_allowed_pairs_give_advice() {
        for (model, adviser, fine) in [
            ("claude-haiku-5-5", "claude-opus-5-6", true),
            ("claude-haiku-5-5", "claude-sonnet-5-6", true),
            ("claude-haiku-5-5", "claude-opus-4-6", false),
            ("claude-haiku-5-5", "claude-haiku-5-5", false),
            ("claude-sonnet-5-6", "claude-opus-5-6", true),
            ("claude-opus-5-6", "claude-sonnet-5-6", false),
            ("claude-opus-5-6", "claude-opus-5-6", false),
            ("claude-opus-5-6", "claude-fable-5-2", true),
            ("claude-fable-5-2", "claude-opus-5-6", false),
            ("claude-fable-5-1", "claude-fable-5-2", true),
            ("claude-fable-5-2", "claude-fable-5-1", false),
        ] {
            assert_eq!(may_advise(model, adviser), fine, "{model} asks {adviser}");
        }
    }
}
