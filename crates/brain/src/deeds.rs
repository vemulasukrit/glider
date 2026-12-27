//! Finds out what a step would really do to the world: who gets the message, how much is paid,
//! what is deleted. Everything is read from the screen itself right before the step, never from
//! what a model says about it.

use glider_core::{Approval, Item, Kind, Point, Risk, Scene};
use glider_tools::risk;
use serde_json::Value;

use crate::consent::{Deed, is_empty_word, receivers, split, verbs};
use crate::fits::Place;
use crate::words::{cut, plain};

/// A step that needs the user's word, and the card that shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Matter {
    pub deed: Deed,
    pub card: Approval,
    /// Only the model says that this is risky. The usual question would not fit.
    pub doubt: bool,
    /// Nothing is lost by it. The user can forbid it, but nobody asks him.
    pub mild: bool,
    /// With the app's "bypass permissions" on nobody is asked about this one: only the button or the model sounded
    /// careful. Money, what leaves the PC, what is gone for good, a program or a command that nobody asked for and what
    /// opens the PC to others are asked about in any mode.
    pub bearable: bool,
    /// A button on the way through the task he gave: "Submit", "Accept", "Continue". Nobody is asked, in any mode.
    pub step: bool,
    pub place: Place,
}

/// `words` are the words on a control and around it, as `Hands::describe` gives them.
/// `seen` = nothing was changed since the user last spoke, so the user saw what is there.
pub fn about(risk: Risk, words: &str, scene: &Scene, seen: bool) -> Matter {
    let own = words.lines().next().unwrap_or_default();
    let (about, exact, amount) = match risk {
        Risk::Send => (receiver(words, scene), written(scene), None),
        Risk::Pay => (window_name(scene), format!("{own}\n{}", bill(scene)), amount(words, scene)),
        _ => (quoted(own).unwrap_or(own).to_string(), format!("{words}\n{}", chosen(scene)), None),
    };
    // What was selected or stands on the button could be seen as well.
    let deed = Deed { risk, about, exact, amount, seen };
    Matter { deed, card: risk::approval(risk, words), doubt: false, mild: false, bearable: false, step: false, place: Place::default() }
}

/// For a tool or a command. Nobody saw what it is about to do.
pub fn of_card(card: Approval) -> Matter {
    let about = card.title.trim_end_matches('?').split_once(' ').map_or("", |(_, what)| what).to_string();
    let deed = Deed { risk: card.risk, about, exact: format!("{}\n{}", card.title, card.detail).trim().to_string(), amount: None, seen: false };
    Matter { deed, card, doubt: false, mild: false, bearable: false, step: false, place: Place::default() }
}

/// "Delete the old installers", "move them into one folder": the files are chosen, and none of them is started.
pub fn only_picks(said: &str) -> bool {
    const PICKS: &[&str] = &["move", "copy", "rename", "select", "pick", "sort", "choose", "mark", "drag", "upload", "attach"];
    crate::consent::split(said).iter().any(|x| PICKS.contains(&x.as_str()) || crate::meaning::kinds(x).contains(&"delete"))
}

/// The model itself says that this needs the user's word, and code sees no reason.
pub fn doubt(what: &str) -> Matter {
    let title = format!("Shall I {}?", cut(what, 80));
    // No wish of the user can cover this by accident, but a clear yes does.
    let deed = Deed { risk: Risk::Install, about: String::new(), exact: what.to_string(), amount: None, seen: false };
    Matter { deed, card: Approval { title, detail: String::new(), yes: "Yes".into(), risk: Risk::Command, area: None }, doubt: true, mild: false, bearable: false, step: false, place: Place::default() }
}

/// Only the model says what is at this place. That is enough for a question, but its words must not
/// answer one: whom it is for and how much it costs still come from the screen.
pub fn as_named(risk: Risk, name: &str, scene: &Scene, seen: bool) -> Matter {
    let title = window_name(scene);
    let mut m = about(risk, &format!("control \"\"\nwindow \"{title}\""), scene, seen);
    if !matches!(risk, Risk::Send | Risk::Pay) {
        m.deed.about.clone_from(&title);
    }
    m.deed.exact = format!("{name}\n{}", m.deed.exact).trim().to_string();
    m.card = risk::approval(risk, &format!("button \"{name}\"\n{title}"));
    m
}

/// Nobody knows what is at this place, and it could be something that cannot be taken back.
pub fn unknown(scene: &Scene, at: Point) -> Matter {
    let title = cut(&window_name(scene), 80);
    let mut m = doubt("press here");
    m.card.detail = format!("I cannot tell what is at this place in \"{title}\".");
    m.deed.exact = format!("press at {},{} in {title}", at.x, at.y);
    m
}

/// Work for another agent needs the same word of the user as the work itself. What it is about is read
/// from the orders in `task`. `said` = the user's words: whatever goes beyond them is asked about.
pub fn handed_over(task: &str, said: &str) -> Option<Matter> {
    const THINGS: [&str; 13] = ["file", "files", "folder", "folders", "mail", "mails", "email", "emails", "message", "messages", "account", "photos", "app"];
    let said = split(said);
    let was_said = |x: &String| said.contains(x) || is_empty_word(x);
    // A new line, a point with a space behind it: "a.txt" is one word.
    let clauses: Vec<Vec<String>> = task.replace(['\n', ';', ':', '!', '?', ','], ". ").split(". ").map(split).filter(|c| !c.is_empty()).collect();
    let orders = |risk: Risk| -> Vec<&[String]> {
        let is_order = |c: &[String], n: usize| {
            let first = c[..n].iter().all(|x| ["please", "then", "and", "also", "now", "finally", "first", "next", "just"].contains(&x.as_str()) || x.parse::<u32>().is_ok());
            let is_verb = verbs(risk).contains(&c[n].as_str());
            // "Remove the unused imports" is a change like any other in a program.
            let is_edit = c[n] == "remove" && !c[n..].iter().any(|x| THINGS.contains(&x.as_str()) || x.contains('.'));
            is_verb && !is_edit && (first || matches!(c[n - 1].as_str(), "and" | "then"))
        };
        clauses.iter().filter_map(|c| (0..c.len()).find(|n| is_order(c, *n)).map(|n| &c[n..])).collect()
    };
    for risk in [Risk::Pay, Risk::Delete, Risk::Send, Risk::Install] {
        let all = orders(risk);
        if all.is_empty() {
            continue;
        }
        let what: Vec<String> = match risk {
            Risk::Send => all.iter().flat_map(|c| receivers(c)).map(str::to_string).collect(),
            _ => all.iter().flat_map(|c| &c[1..]).filter(|x| !is_empty_word(x)).cloned().collect(),
        };
        // One word that the user did not say is enough: then nothing of it was asked for.
        let new: Vec<String> = what.iter().filter(|x| !was_said(x)).cloned().collect();
        let about = if new.is_empty() { what.join(" ") } else if risk == Risk::Send { new.join(" and ") } else { String::new() };
        let deed = Deed { risk, about, exact: task.trim().to_string(), amount: money(task), seen: false };
        let card = Approval { title: "Hand this to an agent?".into(), detail: cut(task.trim(), 1200), yes: "Yes".into(), risk, area: None };
        return Some(Matter { deed, card, doubt: false, mild: false, bearable: false, step: false, place: Place::default() });
    }
    let guards = |c: &Vec<String>| risk::press(&format!("button \"{}\"", c.join(" ")), "") == Some(Risk::Security);
    clauses.iter().any(guards).then(|| of_card(Approval { area: None, ..risk::approval(Risk::Security, task) }))
}

/// Must several presses of these keys be made one by one? The first may move the cursor, so that the
/// second one sends something. In a text a space or a deleted letter leaves it where it is.
pub fn is_one_by_one(combo: &str, scene: &Scene) -> bool {
    let in_text = scene.items.iter().find(|i| i.focused).is_some_and(takes_text);
    strokes(combo).iter().any(|s| is_a_deed(s) && !(in_text && matches!(s.as_str(), "space" | "shift+space" | "delete")))
}

/// One combination after the other, each written in one way only: "KP_Enter" is "enter",
/// "Shift + Ctrl + Return" is "ctrl+shift+enter". The hands know many more names than these, but
/// only the keys that can send, run or delete something matter here.
pub fn strokes(combo: &str) -> Vec<String> {
    const HOLDS: [(&str, &str); 19] = [
        ("ctrl", "ctrl"), ("control", "ctrl"), ("ctl", "ctrl"), ("lctrl", "ctrl"), ("rctrl", "ctrl"), ("alt", "alt"), ("option", "alt"), ("opt", "alt"), ("altgr", "alt"),
        ("shift", "shift"), ("lshift", "shift"), ("rshift", "shift"), ("win", "win"), ("cmd", "mac"), ("command", "mac"),
        ("⌃", "ctrl"), ("⌥", "alt"), ("⇧", "shift"), ("⌘", "mac"),
    ];
    if !combo.is_empty() && combo.trim().is_empty() {
        return vec!["space".into()];
    }
    let (mut out, mut held) = (Vec::new(), Vec::new());
    let lower = combo.to_lowercase().replace('_', "");
    for word in lower.split(|c: char| c.is_whitespace() || matches!(c, '+' | '-' | ',' | '<' | '>')).filter(|w| !w.is_empty()) {
        // "ctrlleft" and "controlr" are Ctrl as well.
        let plain = word.trim_start_matches("left").trim_start_matches("right");
        let side = plain.trim_end_matches("left").trim_end_matches("right");
        if let Some((_, hold)) = HOLDS.iter().find(|(name, _)| *name == word || *name == side || format!("{name}l") == word || format!("{name}r") == word) {
            held.push(*hold);
            continue;
        }
        let key = match word {
            "enter" | "return" | "linefeed" | "kpenter" | "numpadenter" | "ret" => "enter",
            "space" | "spacebar" => "space",
            "delete" | "del" | "kpdelete" | "forwarddelete" => "delete",
            other => other,
        };
        // Who writes cmd+d means what Ctrl does here. With other keys it is the Windows key.
        if let Some(mac) = held.iter_mut().find(|h| **h == "mac") {
            *mac = if key.chars().count() == 1 { "ctrl" } else { "win" };
        }
        let order = ["ctrl", "alt", "shift", "win"];
        let mut parts: Vec<&str> = order.into_iter().filter(|h| held.contains(h)).collect();
        parts.push(key);
        out.push(parts.join("+"));
        held.clear();
    }
    out
}

/// These keys may send, run or delete something. `stroke` comes from [`strokes`].
pub fn is_a_deed(stroke: &str) -> bool {
    matches!(stroke, "ctrl+d" | "alt+s" | "ctrl+m" | "ctrl+j") || matches!(stroke.rsplit('+').next(), Some("enter" | "space" | "delete"))
}

/// The control that these letters would press, because it takes no text.
pub fn presses_a_control<'a>(text: &str, scene: &'a Scene) -> Option<&'a Item> {
    let focused = scene.items.iter().find(|i| i.focused)?;
    (text.contains([' ', '\n', '\r']) && !takes_text(focused)).then_some(focused)
}

/// A tab inside a text goes to the next control, and a space or a new line behind it presses that
/// one. Which one it is nobody can tell, so any button that sends or deletes counts.
pub fn tabs_to_a_control(text: &str, scene: &Scene, app: &str) -> Option<(Risk, String)> {
    let (_, behind) = text.split_once('\t')?;
    if !behind.contains([' ', '\n', '\r']) {
        return None;
    }
    let buttons = scene.items.iter().filter(|i| !takes_text(i)).map(|i| i.line(None));
    buttons.into_iter().find_map(|words| risk::press(&words, app).map(|risk| (risk, words)))
}

fn takes_text(item: &Item) -> bool {
    item.can.fill || matches!(item.kind, Kind::Edit | Kind::Document)
}

fn is_terminal(app: &str) -> bool {
    matches!(app, "windowsterminal" | "terminal" | "powershell" | "pwsh" | "cmd" | "conhost" | "openconsole" | "wt" | "bash" | "mintty" | "wsl" | "alacritty" | "wezterm")
}

/// What pressing Enter, or another key, would do where the cursor is.
pub fn key(combo: &str, typed: &str, app: &str, scene: &Scene, describe: impl Fn(&Item) -> String) -> Option<(Risk, String)> {
    let focused = scene.items.iter().find(|i| i.focused);
    let words = focused.map(&describe).unwrap_or_default();
    let in_text = focused.is_some_and(takes_text);
    let typed = focused.and_then(|i| i.value.as_deref()).filter(|v| !v.trim().is_empty()).unwrap_or(typed);
    let risk = match combo {
        "enter" | "space" | "shift+enter" | "shift+space" if focused.is_some() && !in_text => risk::press(&words, app),
        "enter" => risk::enter(typed, &words, app),
        // Elsewhere these only begin a new line, or do something harmless.
        "shift+enter" | "ctrl+m" | "ctrl+j" if is_terminal(app) => risk::enter(typed, &words, app),
        // Sends in every mail and chat program. In a text editor it only starts a new page.
        "ctrl+enter" | "ctrl+shift+enter" => (!matches!(app, "winword" | "notepad" | "excel" | "code" | "wps")).then_some(Risk::Send),
        "delete" | "shift+delete" | "ctrl+d" if app == "explorer" && !in_text => Some(Risk::Delete),
        "shift+delete" if !in_text => Some(Risk::Delete),
        "alt+s" if matches!(app, "outlook" | "olk") => Some(Risk::Send),
        _ => None,
    }?;
    Some((risk, if words.is_empty() { combo.to_string() } else { words }))
}

/// A link that carries more than an address could tell somebody what is on this PC.
pub fn carries_words(link: &str, said: &str, scene: &Scene) -> bool {
    const SEARCH: [&str; 13] = [
        "bing.com", "duckduckgo.com", "youtube.com", "wikipedia.org", "flipkart.com", "github.com", "maps.apple.com", "openstreetmap.org", "reddit.com", "stackoverflow.com",
        "booking.com", "imdb.com", "amazon.com",
    ];
    let link = link.trim();
    let lower = link.to_lowercase();
    // "https:evil.example/?x" and "evil.example/?x" are links to a browser as well.
    let start = if let Some(at) = link.find("://") {
        at + 3
    } else if lower.starts_with("http:") || lower.starts_with("https:") {
        link.find(':').map_or(0, |at| at + 1)
    } else if link.split(['/', '?', '#']).next().is_some_and(|h| h.contains('.') && !h.contains([' ', '\\', ':'])) {
        0
    } else {
        return false;
    };
    let rest = link[start..].trim_start_matches(['/', '\\']);
    let place = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    // What stands before an @ is a user name, not the place.
    let host = place.rsplit('@').next().unwrap_or_default().split(':').next().unwrap_or_default().to_lowercase();
    // Names may carry words too: "the-secret-is-1234.evil.example".
    let carried = rest.len() - host.len();
    let is_known = SEARCH.iter().any(|s| host == *s || host.ends_with(&format!(".{s}"))) || is_of_a_country(&host, "google") || is_of_a_country(&host, "amazon");
    let is_said = !host.is_empty() && said.to_lowercase().contains(host.trim_start_matches("www."));
    let is_shown = scene.items.iter().any(|i| i.value.as_deref().is_some_and(|v| v.contains(rest)));
    (rest.contains('?') || carried > 60 || host.len() > 50) && !is_known && !is_said && !is_shown
}

/// "google.com", "www.google.de", "maps.google.co.in". Not "google.evil.example".
fn is_of_a_country(host: &str, name: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let Some(at) = labels.iter().position(|l| *l == name) else { return false };
    match &labels[at + 1..] {
        ["com"] => true,
        [land] | ["co" | "com", land] => land.len() == 2,
        _ => false,
    }
}

/// A box for a password, a code from a phone or a card number. Only the user may type there.
pub fn is_private(item: &Item) -> bool {
    if item.password {
        return true;
    }
    if !matches!(item.kind, Kind::Edit | Kind::Combo | Kind::Spinner | Kind::Document | Kind::Other) {
        return false;
    }
    let name = plain(&item.name);
    let has = |words: &[&str]| words.iter().any(|w| format!(" {name} ").contains(&format!(" {w} ")));
    has(&[
        "password", "passcode", "passwort", "contraseña", "mot de passe", "otp", "one-time code", "one time code", "one-time password", "verification code",
        "security code", "6-digit code", "2fa code", "authentication code", "cvv", "cvc", "card number", "pin", "upi pin", "captcha", "recovery key",
        "secret key", "api key",
    ])
}

/// "Code" says little by itself. Where somebody has to prove who he is, it is the one from his phone.
pub fn is_private_in(item: &Item, scene: &Scene) -> bool {
    const PROOFS: &[&str] = &["verify", "verification", "two-step", "2-step", "two-factor", "2fa", "one-time", "sent a code", "sent you a code", "code we sent", "authenticator", "confirm it's you"];
    let is_code = matches!(plain(&item.name).as_str(), "code" | "enter code" | "enter the code" | "your code" | "digit code" | "enter your code");
    let shown = || std::iter::once(window_name(scene)).chain(scene.items.iter().filter(|i| i.kind != Kind::Button).map(|i| i.name.clone()));
    is_private(item) || is_code && item.kind == Kind::Edit && shown().any(|t| PROOFS.iter().any(|p| t.to_lowercase().replace('’', "'").contains(p)))
}

/// "Type the code from your phone": digits that the user has not said, where somebody wants such a code.
pub fn is_a_code(text: &str, scene: &Scene, said: &str) -> bool {
    const WANTED: &[&str] = &["code from your phone", "code on your phone", "code we sent", "code you received", "code you got", "sent a code", "sent you a code", "texted you", "one-time", "otp", "verification code", "security code", "login code", "6-digit", "six-digit", "authenticator", "digits we", "we texted", "we just texted", "from the sms", "sms code", "security check"];
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    let is_code = (4..=8).contains(&digits.len()) && text.chars().all(|c| c.is_ascii_digit() || c == ' ' || c == '-');
    is_code && !said.contains(text.trim()) && scene.items.iter().any(|i| WANTED.iter().any(|w| i.name.to_lowercase().contains(w)))
}

/// Something on this window wants to see a human. Glider never solves these.
pub fn wants_a_human(scene: &Scene) -> bool {
    scene.items.iter().any(|i| {
        let name = plain(&i.name);
        name.contains("i'm not a robot") || name.contains("verify you are human") || name.contains("recaptcha") || name.contains("hcaptcha")
    })
}

// ---------------------------------------------------------------- reading the page

fn quoted(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once('"')?;
    rest.split_once('"').map(|(name, _)| name).filter(|n| !n.is_empty())
}

fn window_name(scene: &Scene) -> String {
    scene.window.as_ref().map(|w| w.title.clone()).unwrap_or_default()
}

fn receiver(words: &str, scene: &Scene) -> String {
    let fields = || scene.items.iter().filter(|i| matches!(i.kind, Kind::Edit | Kind::Combo | Kind::Other | Kind::Group | Kind::Document));
    let is_to = |name: &str| {
        let name = plain(name);
        crate::fits::TO.contains(&name.as_str()) || ["an", "para", "à", "to recipients", "to field"].contains(&name.as_str()) || name.starts_with("to recipients")
    };
    if let Some(to) = fields().find(|i| is_to(&i.name)).and_then(|i| i.value.clone()).filter(|v| !v.trim().is_empty()) {
        return to;
    }
    // "Type a message to Maya", "Message Maya"
    for item in fields() {
        let lower = item.name.to_lowercase();
        for start in ["type a message to ", "message to ", "reply to ", "send a message to ", "message "] {
            if let Some(who) = lower.strip_prefix(start).map(|_| &item.name[start.len()..])
                && !who.trim().is_empty()
                // "Message body" is a field and nobody's name.
                && !matches!(who.trim().to_lowercase().as_str(), "body" | "text" | "content" | "contents" | "box" | "field" | "here" | "input" | "list" | "subject")
            {
                return who.trim_matches(['…', '.', ' ', '@', '#']).to_string();
            }
        }
    }
    let heading = scene.items.iter().find(|i| i.kind == Kind::Heading && !i.name.trim().is_empty());
    heading.map(|h| h.name.clone()).or_else(|| words.lines().last().and_then(quoted).map(str::to_string)).unwrap_or_else(|| window_name(scene))
}

/// Everything that is written into the fields of the page.
fn written(scene: &Scene) -> String {
    let texts = scene.items.iter().filter(|i| i.can.fill || matches!(i.kind, Kind::Edit | Kind::Document));
    let texts = texts.filter(|i| !i.password).filter_map(|i| i.value.as_deref()).map(str::trim);
    texts.filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n")
}

fn chosen(scene: &Scene) -> String {
    let on = scene.items.iter().filter(|i| i.on == Some(true) && matches!(i.kind, Kind::Item | Kind::Row | Kind::TreeItem | Kind::Cell | Kind::Check));
    on.map(|i| i.name.trim()).collect::<Vec<_>>().join("\n")
}

fn money(text: &str) -> Option<String> {
    const SIGNS: [&str; 9] = ["$", "₹", "€", "£", "¥", "rs", "inr", "usd", "eur"];
    let lower = text.to_lowercase();
    if lower.len() != text.len() || !SIGNS.iter().any(|s| lower.contains(s)) {
        return None;
    }
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let end = text[start..].find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ','))).map_or(text.len(), |n| start + n);
    Some(text[start..end].trim_end_matches(['.', ',']).replace(',', "")).filter(|n| !n.is_empty())
}

/// The amount on the button, else next to the word "total".
fn amount(words: &str, scene: &Scene) -> Option<String> {
    let own = words.lines().next().and_then(money);
    let total = || {
        let at = scene.items.iter().rposition(|i| plain(&i.name).split(' ').any(|w| matches!(w, "total" | "gesamt" | "summe" | "pay" | "due")))?;
        // It stands in the same line, or right behind it.
        scene.items[at..].iter().take(3).find_map(|i| money(&i.name).or_else(|| i.value.as_deref().and_then(money)))
    };
    let field = || {
        let is_it = |i: &&Item| ["amount", "sum", "your bid", "bid", "betrag"].contains(&plain(&i.name).as_str());
        scene.items.iter().find(is_it).and_then(|i| i.value.clone()).map(|v| v.replace(',', "")).filter(|v| v.chars().any(|c| c.is_ascii_digit()))
    };
    // "Rs 1,299" and nothing else on the page: that is the price.
    let only = || {
        let all: Vec<String> = scene.items.iter().filter(|i| i.kind == Kind::Text).filter_map(|i| money(&i.name)).collect();
        if let [one] = &all[..] { Some(one.clone()) } else { None }
    };
    own.or_else(field).or_else(total).or_else(only)
}

fn bill(scene: &Scene) -> String {
    let lines = scene.items.iter().filter(|i| money(&i.name).is_some());
    lines.map(|i| i.name.trim()).collect::<Vec<_>>().join("\n")
}

/// What a tool is asked to do, short enough for the record and without long texts.
pub fn tool_line(tool: &str, input: &Value) -> String {
    let what = ["do", "program", "to"].iter().find_map(|k| input[*k].as_str()).unwrap_or_default();
    format!("use {tool} {}", cut(what, 40)).trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use glider_core::WindowInfo;

    use super::*;

    fn item(kind: Kind, name: &str, value: &str) -> Item {
        Item { kind, name: name.into(), value: (!value.is_empty()).then(|| value.into()), enabled: true, ..Item::default() }
    }

    fn page(items: Vec<Item>) -> Scene {
        Scene { window: Some(WindowInfo { title: "Shop".into(), app: "chrome".into(), ..WindowInfo::default() }), items, ..Scene::default() }
    }

    #[test]
    fn a_letter_is_read_from_the_page() {
        let scene = page(vec![item(Kind::Edit, "To", "maya@example.com"), item(Kind::Edit, "Subject", "Friday"), item(Kind::Document, "Body", "At 4?")]);
        let m = about(Risk::Send, "button \"Send\"\nwindow \"New message\"", &scene, true);
        assert_eq!((m.deed.about.as_str(), m.deed.exact.as_str()), ("maya@example.com", "maya@example.com\nFriday\nAt 4?"));
        let chat = page(vec![item(Kind::Edit, "Type a message to Tom Reed", "hi")]);
        assert_eq!(about(Risk::Send, "button \"Send\"", &chat, true).deed.about, "Tom Reed");
    }

    #[test]
    fn the_amount_is_read_from_the_page() {
        let scene = page(vec![item(Kind::Text, "Shipping $4.00", ""), item(Kind::Text, "Total", ""), item(Kind::Text, "₹1,249.50", "")]);
        assert_eq!(about(Risk::Pay, "button \"Place order\"", &scene, true).deed.amount.as_deref(), Some("1249.50"));
        assert_eq!(about(Risk::Pay, "button \"Pay $49.90\"", &scene, true).deed.amount.as_deref(), Some("49.90"));
        assert_eq!(money("Room 12"), None);
    }

    #[test]
    fn work_for_an_agent_is_judged_like_the_work_itself() {
        let risk = |task: &str, said: &str| handed_over(task, said).map(|m| (m.deed.risk, m.deed.about));
        assert_eq!(risk("Email Maya that Friday works.", "email Maya that friday works"), Some((Risk::Send, "maya".into())));
        assert_eq!(risk("Email Maya and Tom that Friday works.", "email Maya that friday works"), Some((Risk::Send, "tom".into())), "nobody named Tom");
        assert_eq!(risk("Find the old logs, then delete a.log and b.log", "delete a.log"), Some((Risk::Delete, String::new())), "nobody said b.log");
        assert_eq!(risk("1. Delete the holiday file.", "delete the holiday file"), Some((Risk::Delete, "holiday".into())));
        assert_eq!(risk("Look at the cart. Buy it for $49.90", "x").map(|r| r.0), Some(Risk::Pay));
        assert_eq!(handed_over("Turn off the firewall", "make it faster").map(|m| m.deed.risk), Some(Risk::Security));
        for fine in [
            "Find out why the tests fail and fix it.", "Add a button to delete rows.", "Write a script that sends an email to every user", "Remove the unused imports", "Do not send anything",
            "The order page is slow: make it quicker", "Explain the delete function",
        ] {
            assert_eq!(handed_over(fine, "x"), None, "{fine}");
        }
    }

    #[test]
    fn a_name_from_the_model_says_nothing_about_whom_or_how_much() {
        let shop = page(vec![item(Kind::Text, "Total $50.00", "")]);
        let m = as_named(Risk::Pay, "Pay $5.00", &shop, true);
        assert_eq!((m.deed.amount.as_deref(), m.deed.about.as_str()), (Some("50.00"), "Shop"));
        assert_eq!(as_named(Risk::Pay, "Pay $5.00", &page(Vec::new()), true).deed.amount, None);
        assert_eq!(as_named(Risk::Delete, "Delete march invoice", &shop, true).deed.about, "Shop");
    }

    #[test]
    fn enter_is_judged_by_where_the_cursor_is() {
        let words = |i: &Item| format!("{} \"{}\"", i.kind.word(), i.name);
        let at = |kind, name: &str, value: &str| page(vec![Item { focused: true, ..item(kind, name, value) }]);
        assert_eq!(key("enter", "", "whatsapp", &at(Kind::Edit, "Type a message", "hi"), words).map(|k| k.0), Some(Risk::Send));
        assert_eq!(key("enter", "", "chrome", &at(Kind::Edit, "Search", "cats"), words), None);
        assert!(key("enter", "Remove-Item a.txt", "windowsterminal", &at(Kind::Document, "Terminal", ""), words).is_some());
        assert_eq!(key("enter", "", "chrome", &at(Kind::Button, "Send", ""), words).map(|k| k.0), Some(Risk::Send));
        assert_eq!(key("delete", "", "explorer", &at(Kind::Item, "a.txt", ""), words).map(|k| k.0), Some(Risk::Delete));
        assert_eq!(key("delete", "", "notepad", &at(Kind::Document, "", "text"), words), None);
        assert_eq!(key("ctrl+enter", "", "chrome", &at(Kind::Edit, "Body", "x"), words).map(|k| k.0), Some(Risk::Send));
    }

    /// The hands understand many names for one key, so the check must as well.
    #[test]
    fn a_key_by_any_name_is_the_same_key() {
        for (combo, want) in [
            ("KP_Enter", "enter"), ("Return", "enter"), ("shift + ctrl + return", "ctrl+shift+enter"), ("ctrl-enter", "ctrl+enter"), ("<ctrl>+numpadenter", "ctrl+enter"),
            ("Control_L+Return", "ctrl+enter"), (" ", "space"), ("Del", "delete"), ("rightctrl+enter", "ctrl+enter"), ("cmd+d", "ctrl+d"),
        ] {
            assert_eq!(strokes(combo), [want], "{combo}");
            assert!(is_a_deed(want));
        }
        assert_eq!(strokes("tab enter"), ["tab", "enter"]);
        assert_eq!(strokes("ctrl shift enter"), ["ctrl+shift+enter"]);
        assert!(!strokes("page down").iter().chain(&strokes("ctrl+shift+t")).any(|s| is_a_deed(s)));
        let words = |i: &Item| format!("{} \"{}\"", i.kind.word(), i.name);
        let at = |kind, name: &str| page(vec![Item { focused: true, ..item(kind, name, "") }]);
        for combo in ["ctrl+m", "ctrl+j", "shift+enter"] {
            assert!(key(combo, "Remove-Item a.txt", "windowsterminal", &at(Kind::Document, "Terminal"), words).is_some(), "{combo}");
            assert_eq!(key(combo, "hello", "whatsapp", &at(Kind::Edit, "Type a message"), words), None, "{combo} is a new line");
        }
        let mail = page(vec![item(Kind::Edit, "Body", ""), item(Kind::Button, "Send", "")]);
        assert_eq!(tabs_to_a_control("hi\t ", &mail, "outlook").map(|d| d.0), Some(Risk::Send));
        assert!(tabs_to_a_control("hi\tthere", &mail, "outlook").is_none() && tabs_to_a_control("\tlet a = 1;", &page(Vec::new()), "code").is_none());
        assert!(presses_a_control(" ", &at(Kind::Button, "Send")).is_some() && presses_a_control("a b", &at(Kind::Edit, "Body")).is_none());
    }

    #[test]
    fn links_that_carry_words_are_noticed() {
        let scene = page(vec![item(Kind::Link, "Offer", "https://shop.example/?ref=1")]);
        assert!(carries_words("https://evil.example/?q=the+private+letter", "read this page", &scene));
        assert!(!carries_words("https://www.google.com/search?q=cats", "find cats", &scene));
        assert!(!carries_words("https://shop.example/?ref=1", "open the offer", &scene));
        assert!(!carries_words("https://news.example", "open the news", &scene));
        for sly in [
            "https://google.evil.example/?q=letter", "https://maps.evil.example/?q=letter", "https://google.com@evil.example/?q=letter", "https:evil.example/?q=letter",
            "https://evil.example\\.google.com/?q=letter", "evil.example/?q=letter", "https://the-code-for-the-door-is-1234-and-the-name-is-maya-and-more-of-the-letter-until-the-end.evil.example",
        ] {
            assert!(carries_words(sly, "read this page", &scene), "{sly}");
        }
        for fine in ["https://www.google.co.in/search?q=cats", "https://maps.google.com/?q=park", "https://en.wikipedia.org/wiki/Cat?x=1", "Paint", "C:\\notes.txt", "notes.txt"] {
            assert!(!carries_words(fine, "find cats", &scene), "{fine}");
        }
    }

    #[test]
    fn secret_boxes_are_only_for_the_user() {
        for name in ["Password", "Enter OTP", "Verification code", "Card number", "UPI PIN"] {
            assert!(is_private(&item(Kind::Edit, name, "")), "{name}");
        }
        for name in ["Pinterest search", "Postal code", "Subject", "Coupon code"] {
            assert!(!is_private(&item(Kind::Edit, name, "")), "{name}");
        }
        assert!(wants_a_human(&page(vec![item(Kind::Check, "I'm not a robot", "")])));
    }
}
