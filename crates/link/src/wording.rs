//! Texts from other programs, made fit to be shown to the user.

use serde_json::Value;

/// The first `most` letters, with a mark when something was left out.
pub fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_string(),
    }
}

/// The beginning and the end, and how much is missing in between. For things the
/// user must judge: what is dangerous often stands at the end.
pub fn both_ends(text: &str, most: usize) -> String {
    let all = text.chars().count();
    if all <= most {
        return text.to_string();
    }
    let half = most / 2;
    let head: String = text.chars().take(half).collect();
    let tail: String = text.chars().skip(all - half).collect();
    format!("{head} [… {} more letters …] {tail}", all - 2 * half)
}

/// The text as it really is. Letters that hide or turn around what comes after them
/// could make "delete everything" look like something else.
pub fn plain(text: &str) -> String {
    let hidden = |c: char| {
        matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E007F}' | '\u{AD}')
    };
    let shown = text.chars().filter(|c| !hidden(*c)).map(|c| if c.is_control() && c != '\n' { ' ' } else { c });
    shown.collect::<String>().trim().to_string()
}

/// The words of a name, small: "createPullRequest", "create_pull_request" and
/// "create-pull-request" are the same three.
pub fn words(name: &str) -> Vec<String> {
    let letters: Vec<char> = name.chars().collect();
    let mut words = vec![String::new()];
    for (i, c) in letters.iter().enumerate() {
        let before = i.checked_sub(1).map(|b| letters[b]);
        let small_after = letters.get(i + 1).is_some_and(|n| n.is_lowercase());
        // A capital starts a word after a small letter or a digit, and in "HTTPServer" before one.
        let starts = c.is_uppercase() && before.is_some_and(|b| !b.is_uppercase() || small_after);
        if starts || !c.is_alphanumeric() {
            words.push(String::new());
        }
        if c.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(c.to_lowercase());
        }
    }
    words.retain(|w| !w.is_empty());
    words
}

/// The name of a tool as a person would write it: "Create pull request".
pub fn title(name: &str) -> String {
    let text = words(name).join(" ");
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// The input of a tool, for the user to judge what it is about to do.
pub fn fields(input: &Value) -> String {
    const MOST: usize = 700;
    let Some(fields) = input.as_object() else { return String::new() };
    let field = |(name, value): (&String, &Value)| {
        let value = value.as_str().map_or_else(|| value.to_string(), String::from);
        format!("{}: {}", plain(name), both_ends(&plain(&value), MOST / 2))
    };
    both_ends(&fields.iter().map(field).collect::<Vec<_>>().join("\n"), MOST)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn names_fall_apart_into_words() {
        for same in ["createPullRequest", "create_pull_request", "create-pull-request", "CreatePullRequest", "create.pull/request"] {
            assert_eq!(words(same), ["create", "pull", "request"], "{same}");
        }
        assert_eq!(words("HTTPServer2Go"), ["http", "server2", "go"]);
        assert!(words("__").is_empty());
        assert_eq!(title("browser_take_screenshot"), "Browser take screenshot");
        assert_eq!(title("--"), "");
    }

    #[test]
    fn the_user_sees_what_a_tool_is_about_to_get() {
        let text = fields(&json!({"to": "sam@example.com", "count": 3, "body": format!("hi\u{202E}{}THE END", "x".repeat(5000))}));
        assert!(text.starts_with("to: sam@example.com\ncount: 3\nbody: hixxx"), "{text}");
        assert!(text.ends_with("THE END") && text.contains("more letters") && text.chars().count() < 760);
        assert_eq!(fields(&json!(null)), "");
    }

    #[test]
    fn cutting_says_so_and_respects_letters() {
        assert_eq!(cut("äöü", 3), "äöü");
        assert_eq!(cut("äöü und", 4), "äöü…");
        assert_eq!(both_ends("short", 10), "short");
        assert_eq!(both_ends(&format!("start{}rm -rf /", "x".repeat(100)), 20), "startxxxxx [… 93 more letters …] xxrm -rf /");
    }

    #[test]
    fn hidden_letters_are_removed() {
        assert_eq!(plain("echo \u{202E}hi\u{200B}\r\nthere\u{7}\t! "), "echo hi \nthere  !");
        assert_eq!(plain("日本 é 👍"), "日本 é 👍");
    }
}
