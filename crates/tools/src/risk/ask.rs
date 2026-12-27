//! Writes the short question that the user sees before something risky happens.

use glider_core::{Approval, Risk};

use super::plain::plain;
use super::press::{Control, Verdict, has_price, is_only_an_answer, judge};
use super::reader::harms;

/// The question for something risky. `what` may be the words of the control that is
/// about to be pressed, a short description such as "4 files", or a command. More lines
/// become the small print.
pub fn approval(risk: Risk, what: &str) -> Approval {
    let control = Control::read(what);
    let own = control.own.trim_end_matches(['?', '.', '…', ' ']);
    let words = plain(own);
    let words: Vec<&str> = words.split(' ').filter(|w| !w.is_empty()).collect();
    let mut detail = control.around.clone();
    let mut title = general_title(risk).to_string();
    let mut yes = general_yes(risk).to_string();
    let is_short = words.len() <= 9 && own.chars().count() <= 60;
    match judge(&words) {
        // "Don't save" is what the button says, not a question anybody can answer.
        Verdict::Risky(Risk::Delete, _) if words.starts_with(&["dont"]) || words.starts_with(&["do", "not"]) => {
            title = "Leave without saving?".into();
            yes = "Don't save".into();
        }
        Verdict::Risky(_, phrase) if is_short && !looks_like_a_command(own) => {
            title = if words.len() == 1 { about_this(risk, own) } else { format!("{}?", capital(own)) };
            if phrase.shown.split(' ').count() <= 3 {
                yes = capital(phrase.shown);
            }
        }
        _ if words.is_empty() || is_only_an_answer(&words) => {}
        _ if risk == Risk::Command || !is_short => detail.insert(0, own.to_string()),
        // "4 files", "Holiday.jpg", "₹499 to Swiggy"
        _ => title = format!("{} {own}?", general_yes(risk)),
    }
    Approval { title, detail: small_print(&detail), yes, risk, area: None }
}

/// The question before a command runs. None if it only looks at things.
/// `asked_about` are the kinds that the user wants to be asked about, so that the
/// question names one of them if it can.
pub fn command_approval(line: &str, asked_about: &[Risk]) -> Option<Approval> {
    let harms = harms(line);
    let worst = harms.worst_first().next()?;
    let risk = harms.worst_first().find(|r| asked_about.contains(r)).unwrap_or(worst);
    let warning = match worst {
        Risk::Delete => "It deletes or clears something.",
        Risk::Install => "It installs, updates or removes a program.",
        Risk::Send => "It sends something from this PC to the internet.",
        Risk::Security => "It touches passwords, keys or the protection of this PC.",
        Risk::Pay | Risk::Command => "It can change things on this PC.",
    };
    let detail = format!("{warning}\n{}", cut_in_the_middle(line.trim(), 400));
    Some(Approval { title: "Run this command?".into(), detail, yes: "Run".into(), risk, area: None })
}

fn general_title(risk: Risk) -> &'static str {
    match risk {
        Risk::Send => "Send this?",
        Risk::Pay => "Pay now?",
        Risk::Delete => "Delete this?",
        Risk::Install => "Install this?",
        Risk::Command => "Run this command?",
        Risk::Security => "Change this setting?",
    }
}

fn general_yes(risk: Risk) -> &'static str {
    match risk {
        Risk::Send => "Send",
        Risk::Pay => "Pay",
        Risk::Delete => "Delete",
        Risk::Install => "Install",
        Risk::Command => "Run",
        Risk::Security => "Change",
    }
}

/// "Publish" alone becomes "Publish this?". Other languages get no English word.
fn about_this(risk: Risk, word: &str) -> String {
    let word = capital(word);
    if !word.is_ascii() || is_foreign(&word) {
        return format!("{word}?");
    }
    match risk {
        Risk::Command | Risk::Pay => format!("{word} now?"),
        _ => format!("{word} this?"),
    }
}

fn is_foreign(word: &str) -> bool {
    use super::words::ENGLISH;
    let small = plain(word);
    let is_english = ENGLISH.first.iter().any(|(_, list)| list.split(',').any(|p| plain(p.trim_end_matches('!')).split(' ').next() == Some(small.as_str())));
    !is_english
}

/// `git push`, `C:\x.exe`, `Remove-Item a`
fn looks_like_a_command(text: &str) -> bool {
    let verb_and_noun = text.split_whitespace().next().is_some_and(|w| w.trim_matches('-').contains('-'));
    verb_and_noun && !text.contains(' ') || text.contains(['|', '{', '\\', '=', ';']) || text.contains(" -") || text.contains(" /") && !has_price(text)
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// At most three short lines.
fn small_print(lines: &[String]) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        let line = cut_in_the_middle(line.trim(), 160);
        if !line.is_empty() && !out.contains(&line) {
            out.push(line);
        }
    }
    out.truncate(3);
    out.join("\n")
}

/// Keeps the start and the end, because both say something: `rm C:\Us … \old.txt`.
pub(crate) fn cut_in_the_middle(text: &str, most: usize) -> String {
    let length = text.chars().count();
    if length <= most {
        return text.to_string();
    }
    let head = most * 2 / 3;
    let tail = most - head;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(length - tail).collect();
    format!("{} … {}", start.trim_end(), end.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(risk: Risk, what: &str) -> (String, String, String) {
        let a = approval(risk, what);
        assert_eq!((a.risk, a.area), (risk, None));
        (a.title, a.yes, a.detail)
    }

    #[test]
    fn questions_are_short_and_name_the_thing() {
        for (risk, what, title, yes, detail) in [
            (Risk::Delete, "Delete 4 files\na.txt, b.txt", "Delete 4 files?", "Delete", "a.txt, b.txt"),
            (Risk::Delete, "4 files", "Delete 4 files?", "Delete", ""),
            (Risk::Delete, "Holiday.jpg", "Delete Holiday.jpg?", "Delete", ""),
            (Risk::Send, "Send\nNew message - Gmail", "Send this?", "Send", "New message - Gmail"),
            (Risk::Send, "[4] button \"Publish\"\nMy page", "Publish this?", "Publish", "My page"),
            (Risk::Pay, "Place your order\nTotal ₹499", "Place your order?", "Place your order", "Total ₹499"),
            (Risk::Pay, "Pay ₹499", "Pay ₹499?", "Pay", ""),
            (Risk::Pay, "₹499 to Swiggy", "Pay ₹499 to Swiggy?", "Pay", ""),
            (Risk::Install, "Zoom", "Install Zoom?", "Install", ""),
            (Risk::Install, "Uninstall Zoom", "Uninstall Zoom?", "Uninstall", ""),
            (Risk::Security, "Real-time protection\nOn", "Change Real-time protection?", "Change", "On"),
            (Risk::Security, "Allow\nwants to use your camera", "Allow this?", "Allow", "wants to use your camera"),
            (Risk::Command, "git push --force", "Run this command?", "Run", "git push --force"),
            (Risk::Command, "Restart", "Restart now?", "Restart", ""),
            (Risk::Delete, "Yes\nAre you sure you want to delete this?", "Delete this?", "Delete", "Are you sure you want to delete this?"),
            (Risk::Delete, "Don't save\nLetter - Word", "Leave without saving?", "Don't save", "Letter - Word"),
            (Risk::Delete, "Löschen", "Löschen?", "Löschen", ""),
            (Risk::Send, "Enviar mensaje", "Enviar mensaje?", "Enviar", ""),
            (Risk::Delete, "फ़ाइल हटाएं", "फ़ाइल हटाएं?", "हटाएं", ""),
            (Risk::Send, "", "Send this?", "Send", ""),
        ] {
            assert_eq!(ask(risk, what), (title.into(), yes.into(), detail.into()), "{what}");
        }
    }

    #[test]
    fn commands_come_with_a_plain_warning() {
        assert!(command_approval("Get-Date", &[]).is_none());
        let all = [Risk::Send, Risk::Pay, Risk::Delete, Risk::Install, Risk::Command, Risk::Security];
        let a = command_approval("Remove-Item old.txt", &all).unwrap();
        assert_eq!((a.title.as_str(), a.yes.as_str(), a.risk), ("Run this command?", "Run", Risk::Delete));
        assert_eq!(a.detail, "It deletes or clears something.\nRemove-Item old.txt");
        // Somebody who only wants to hear about deleting still hears about this one.
        let mixed = "winget install x; Remove-Item a";
        assert_eq!(command_approval(mixed, &[Risk::Install]).unwrap().risk, Risk::Install);
        assert_eq!(command_approval(mixed, &[]).unwrap().risk, Risk::Delete);
    }

    #[test]
    fn long_text_keeps_both_ends() {
        let long = format!("start{}end", "x".repeat(1000));
        let cut = cut_in_the_middle(&long, 100);
        assert!(cut.starts_with("start") && cut.ends_with("end") && cut.chars().count() <= 103);
        assert!(approval(Risk::Send, &long).detail.chars().count() < 170);
    }
}
