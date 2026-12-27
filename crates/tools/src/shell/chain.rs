//! Windows PowerShell 5.1 does not know `&&` and `||`, but models write them all the
//! time. Translating them saves a failed try.

use crate::risk::{is_double_quote, is_single_quote};

/// Writes `a && b || c` as `a; if ($?) { b }; if (-not $?) { c }`, which does the same.
/// A command that holds anything unusual stays as it is.
pub fn translated(command: &str) -> String {
    let has_chain = command.contains("&&") || command.contains("||");
    has_chain.then(|| rewrite(command)).flatten().unwrap_or_else(|| command.to_string())
}

/// What is inside one pair of brackets, or outside of all of them.
struct Level {
    /// `( … )` holds a value. Only `{ … }` and `$( … )` can hold an `if`.
    may_hold_if: bool,
    /// An `if` was started here that still needs its closing bracket.
    in_if: bool,
}

/// None means that this was not understood.
fn rewrite(command: &str) -> Option<String> {
    let text: Vec<char> = command.chars().collect();
    let mut out = String::with_capacity(command.len() + 40);
    let mut levels = vec![Level { may_hold_if: true, in_if: false }];
    let mut at = 0;
    while let Some(c) = text.get(at).copied() {
        let before = at.checked_sub(1).map(|b| text[b]);
        let next = text.get(at + 1).copied();
        let level = levels.last_mut()?;
        // Everything that is copied without looking inside.
        let end = match c {
            '@' if next.is_some_and(|n| is_single_quote(n) || is_double_quote(n)) => Some(end_of_block_text(&text, at)?),
            _ if is_single_quote(c) || is_double_quote(c) => Some(end_of_quote(&text, at)?),
            '`' => Some(at + 2),
            '<' if next == Some('#') => Some(find(&text, at, "#>")? + 2),
            '#' if before.is_none_or(|b| b.is_whitespace() || ";(){}|".contains(b)) => {
                // The bracket of the `if` has to stand before the comment.
                close(level, &mut out);
                Some(find(&text, at, "\n").unwrap_or(text.len()))
            }
            _ => None,
        };
        if let Some(end) = end {
            out.extend(&text[at..end.min(text.len())]);
            at = end;
            continue;
        }
        match c {
            // Everything behind this goes to another program as it is.
            '-' if text[at..].starts_with(&['-', '-', '%']) => return None,
            '&' | '|' if next == Some(c) => {
                if !level.may_hold_if {
                    return None;
                }
                close(level, &mut out);
                out.truncate(out.trim_end().len());
                out.push_str(if c == '&' { "; if ($?) {" } else { "; if (-not $?) {" });
                level.in_if = true;
                at += 2;
                continue;
            }
            '{' | '(' => levels.push(Level { may_hold_if: c == '{' || matches!(before, Some('$' | '@')), in_if: false }),
            '}' | ')' => {
                close(level, &mut out);
                levels.pop();
                // More brackets were closed than opened.
                levels.last()?;
            }
            // Behind `&&` the next step may stand on a new line.
            '\n' if out.trim_end().ends_with('{') => {}
            ';' | '\n' => close(level, &mut out),
            _ => {}
        }
        out.push(c);
        at += 1;
    }
    close(levels.last_mut()?, &mut out);
    (levels.len() == 1).then_some(out)
}

fn close(level: &mut Level, out: &mut String) {
    if std::mem::take(&mut level.in_if) {
        out.truncate(out.trim_end().len());
        out.push_str(" }");
    }
}

fn find(text: &[char], from: usize, what: &str) -> Option<usize> {
    let what: Vec<char> = what.chars().collect();
    text[from..].windows(what.len()).position(|part| part == what).map(|at| from + at)
}

/// The place behind `'…'` or `"…"`.
fn end_of_quote(text: &[char], from: usize) -> Option<usize> {
    let is_quote = if is_single_quote(text[from]) { is_single_quote } else { is_double_quote };
    let is_double = is_double_quote(text[from]);
    let mut at = from + 1;
    loop {
        let (c, next) = (*text.get(at)?, text.get(at + 1).copied());
        match c {
            '`' if is_double => at += 2,
            // Another command inside of the text, maybe with quotes of its own.
            '$' if is_double && next == Some('(') => return None,
            // Two of them stand for one.
            c if is_quote(c) && next.is_some_and(is_quote) => at += 2,
            c if is_quote(c) => return Some(at + 1),
            _ => at += 1,
        }
    }
}

/// The place behind `@' … '@`, which only ends at the start of a line.
fn end_of_block_text(text: &[char], from: usize) -> Option<usize> {
    let is_quote = if is_single_quote(text[from + 1]) { is_single_quote } else { is_double_quote };
    let mut at = from + 2;
    loop {
        at = find(text, at, "\n")? + 1;
        if text.get(at).copied().is_some_and(is_quote) && text.get(at + 1) == Some(&'@') {
            return Some(at + 2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chains_become_ifs() {
        for (command, wanted) in [
            ("a && b", "a; if ($?) { b }"),
            ("a&&b", "a; if ($?) {b }"),
            ("a || b", "a; if (-not $?) { b }"),
            ("a && b && c", "a; if ($?) { b }; if ($?) { c }"),
            ("a && b || c; d", "a; if ($?) { b }; if (-not $?) { c }; d"),
            ("cd x && dir\nb", "cd x; if ($?) { dir }\nb"),
            ("a &&\n  b\nc", "a; if ($?) {\n  b }\nc"),
            ("a && b # then b && c", "a; if ($?) { b }# then b && c"),
            ("if (x) { a && b }", "if (x) { a; if ($?) { b }}"),
            ("echo $(a && b)", "echo $(a; if ($?) { b })"),
            ("echo 'x && y' && b", "echo 'x && y'; if ($?) { b }"),
            ("git commit -m \"a `\" && b\" && git push", "git commit -m \"a `\" && b\"; if ($?) { git push }"),
            ("@'\na && b '@\n'@ | c && d", "@'\na && b '@\n'@ | c; if ($?) { d }"),
            ("<# a && b #> c || d", "<# a && b #> c; if (-not $?) { d }"),
        ] {
            assert_eq!(translated(command), wanted, "{command}");
        }
    }

    #[test]
    fn everything_else_stays_as_it_is() {
        for command in [
            "dir | sort",
            "cmd /c \"a && b\"",
            "'a || b'",
            "\"$(cmd /c \"a && b\")\"",
            "if (a && b) { c }",
            "cmd --% a && b",
            "echo 'open && b",
            "a } && b",
            "{ a && b",
            "@'\nnever closed && b",
            "# a && b",
            "a `&& b",
        ] {
            assert_eq!(translated(command), command);
        }
    }
}
