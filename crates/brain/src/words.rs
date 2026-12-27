//! Small helpers for words.

/// A text of somebody else, moved in, so that none of its lines can look like the user's own.
pub fn inner(text: &str) -> String {
    text.replace("\r\n", "\n").replace(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'], "\n  ")
}

/// At most so many letters, with "…" where something is missing.
pub fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_string(),
    }
}

/// Small letters, single spaces, no punctuation at the ends of words. For comparing.
pub fn plain(text: &str) -> String {
    let words = text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '#' && c != '+' && c != '%'));
    words.filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").to_lowercase().replace('’', "'")
}

/// About how many tokens a text is. Four letters make one: an estimate.
#[cfg(test)]
pub fn tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}
