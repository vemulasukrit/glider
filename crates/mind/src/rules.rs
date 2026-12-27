//! A rule of the user as something code can check before a step (MIND.md 2.3, point 6, and 1.7, rule 1).
//! Pure.

use glider_brain::lines::Line;
use glider_brain::mind::Step;
use glider_core::{Risk, WindowOp};
use serde_json::Value;

use crate::cards::Card;
use crate::find::mentions;
use crate::memory::{Does, Rule};
use crate::recipe::program;
use crate::sentence::{Lasting, Order, kind_of, lasting};

/// Kinds of steps that are rare and matter so much that a rule may name nothing else.
const STRONG: [&str; 4] = ["send", "pay", "delete", "install"];
const CLASSES: [&str; 5] = ["person", "app", "site", "folder", "kind"];

/// The rule in a sentence of the user. What stands in it is the sentence itself; `touches` and `does` are
/// what code understood of it.
pub fn from_sentence(id: &str, say: &str) -> Rule {
    // It may stand in the file without "always", because everything there is meant for ever.
    let order = [say.to_string(), format!("from now on {say}")].iter().find_map(|text| match lasting(text) {
        Some(Lasting::Order(order)) => Some(order),
        _ => None,
    });
    let (touches, does) = order.map_or((Vec::new(), Does::Advice), |order| meaning(&order));
    Rule { id: id.into(), say: say.into(), touches, does, quote: say.into() }
}

/// What code can do with an order. A condition that it does not understand makes it ask instead of refuse:
/// "never write to Tom on Sundays" must not stop a mail on Monday.
fn meaning(order: &Order) -> (Vec<String>, Does) {
    let mut touches = places(order);
    let is_strong = !order.kinds.is_empty() && order.kinds.iter().all(|k| STRONG.contains(k));
    let does = match () {
        () if order.employ && !touches.is_empty() => Does::Use,
        () if !(order.refuse || order.ask) || !(is_strong || !touches.is_empty()) => return (Vec::new(), Does::Advice),
        () if order.ask || order.open_words => Does::AskFirst,
        () => Does::Refuse,
    };
    touches.extend(order.kinds.iter().map(|k| format!("kind {k}")));
    (touches, does)
}

/// `person Tom`, `folder d:\photos` and so on.
pub fn places(order: &Order) -> Vec<String> {
    let all = [("person", &order.people), ("app", &order.apps), ("site", &order.sites), ("folder", &order.folders)];
    all.into_iter().flat_map(|(class, names)| names.iter().map(move |n| format!("{class} {}", if class == "person" { capital(n) } else { n.clone() }))).collect()
}

fn capital(name: &str) -> String {
    if name.contains('@') {
        return name.into();
    }
    let word = |w: &str| w.chars().next().map_or(String::new(), |c| c.to_uppercase().chain(w.chars().skip(1)).collect::<String>());
    name.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------- on a card

/// The lines `say`, `touches` and `does`.
pub fn to_card(rule: &Rule) -> Card {
    let kinds: Vec<&str> = rule.touches.iter().filter_map(|t| t.strip_prefix("kind ")).collect();
    let does = match rule.does {
        Does::Refuse => "refuse",
        Does::AskFirst => "ask first",
        Does::Use => "use",
        Does::Advice => "advice",
    };
    let does = format!("{does} {}", kinds.join(", "));
    let card = Card::new(&rule.id, "rule").with("say", &rule.say);
    let card = rule.touches.iter().filter(|t| !t.starts_with("kind ")).fold(card, |card, t| card.with("touches", t));
    card.with("does", does.trim())
}

/// Reads a rule back. Without `does` code finds out itself what the sentence means.
pub fn from_card(card: &Card) -> Option<Rule> {
    let say = card.get("say").map(str::trim).filter(|s| !s.is_empty())?;
    let mut rule = from_sentence(&card.id, say);
    if let Some(quote) = card.get("from").and_then(|from| Some((from.find('"')?, from.rfind('"')?, from))).filter(|(a, b, _)| a < b) {
        rule.quote = quote.2[quote.0 + 1..quote.1].to_string();
    }
    let Some(does) = card.get("does").map(str::to_lowercase) else { return Some(rule) };
    let (does, kinds) = [("refuse", Does::Refuse), ("ask first", Does::AskFirst), ("ask", Does::AskFirst), ("use", Does::Use), ("advice", Does::Advice)]
        .into_iter()
        .find_map(|(word, is)| does.strip_prefix(word).map(|rest| (is, rest.to_string())))?;
    let named = card.all("touches").filter(|t| t.split_once(' ').is_some_and(|(class, name)| CLASSES.contains(&class) && !name.trim().is_empty()));
    rule.touches = named.map(str::to_string).collect();
    rule.touches.extend(kinds.split([',', ' ']).filter_map(kind_of).map(|k| format!("kind {k}")));
    rule.does = does;
    Some(rule)
}

// ---------------------------------------------------------------- against a step

/// Whether the step is about something the rule names. Every class of things that the rule has must fit:
/// "never send anything to Tom" is about sending *and* about Tom.
pub fn touches(rule: &Rule, s: &Step) -> bool {
    let mut has_any = false;
    for class in CLASSES {
        let mut named = rule.touches.iter().filter_map(|t| t.strip_prefix(class)?.strip_prefix(' ')).peekable();
        if named.peek().is_none() {
            continue;
        }
        has_any = true;
        let fits = named.any(|name| match class {
            "person" => is_about(name, s),
            "app" => is_in_app(name, s),
            "site" => is_on_site(name, s),
            "folder" => is_in_folder(name, s),
            _ => does(name, s),
        });
        if !fits {
            return false;
        }
    }
    has_any
}

fn does(kind: &str, s: &Step) -> bool {
    let mut kinds = Vec::new();
    kinds.extend(match s.risk {
        Some(Risk::Send) => Some("send"),
        Some(Risk::Pay) => Some("pay"),
        Some(Risk::Delete) => Some("delete"),
        Some(Risk::Install) => Some("install"),
        _ => None,
    });
    line_does(s.line, s, &mut kinds);
    // "Never change anything in there" means deleting and saving as well.
    kinds.contains(&kind) || (kind == "change" && kinds.iter().any(|k| matches!(*k, "delete" | "save")))
}

fn line_does(line: &Line, s: &Step, out: &mut Vec<&'static str>) {
    match line {
        Line::Careful(line) | Line::Each { step: line, .. } | Line::When { step: line, .. } | Line::Until { step: Some(line), .. } => line_does(line, s, out),
        Line::Open { .. } => out.push("open"),
        Line::Window { op: WindowOp::Close, .. } => out.push("close"),
        Line::Set { .. } | Line::Type { .. } | Line::Choose { .. } | Line::Toggle { .. } | Line::Drag { .. } => out.push("change"),
        Line::Key { combo, .. } => out.extend(match combo.as_str() {
            "ctrl+s" | "ctrl+shift+s" => Some("save"),
            "alt+f4" | "ctrl+w" => Some("close"),
            "delete" | "del" | "shift+delete" => Some("delete"),
            _ => None,
        }),
        Line::Press { .. } => {
            // Only words that do it at once. "Reply" and "Share" open something first.
            let name = s.item.map_or(s.words, |i| i.name.as_str());
            let word = name.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).unwrap_or_default().to_lowercase();
            let at_once = ["send", "submit", "post", "publish", "pay", "buy", "delete", "remove", "erase", "install", "uninstall", "open", "close", "save", "rename", "move"];
            out.extend(at_once.contains(&word.as_str()).then(|| kind_of(&word)).flatten());
        }
        Line::Use { tool, input } => out.extend(crate::fold::tool(tool, input).iter().filter_map(|shape| match (shape.verb, shape.program.as_str()) {
            ("delete", _) => Some("delete"),
            ("make" | "change", _) => Some("change"),
            ("save", _) => Some("save"),
            ("open", _) => Some("open"),
            ("send", _) => Some("send"),
            ("find", _) => None,
            // Nobody knows what a script does to the things it names.
            (_, "shell" | "expert") => Some("change"),
            _ => None,
        })),
        _ => {}
    }
}

/// The receiver as code read it from the screen. If nothing was read: the field for the receiver, then the
/// title of the window, which names the other one in every chat program.
fn is_about(name: &str, s: &Step) -> bool {
    let fits = |text: &str| is_same_person(name, text);
    if fits(s.about) || texts_of(s.line).iter().any(|t| fits(t)) {
        return true;
    }
    if !s.about.trim().is_empty() {
        return false;
    }
    let is_receiver = |field: &str| matches!(crate::fold::name(field).as_str(), "to" | "cc" | "bcc" | "an" | "recipients" | "recipient" | "receiver");
    let fields: Vec<&str> = s.scene.items.iter().filter(|i| is_receiver(&i.name)).filter_map(|i| i.value.as_deref()).filter(|v| !v.trim().is_empty()).collect();
    if fields.is_empty() {
        return s.scene.window.as_ref().is_some_and(|w| fits(&w.title));
    }
    fields.into_iter().any(fits)
}

/// "Tom", "Hardy, Tom" and `tom@example.com` are all about "Tom Hardy", as far as a careful rule goes.
fn is_same_person(name: &str, text: &str) -> bool {
    let parts: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if text.trim().is_empty() || parts.is_empty() {
        return false;
    }
    let is_all_there = mentions(text, name) || parts.iter().all(|p| mentions(text, p));
    // Only the first name stands there.
    let is_part = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).all(|w| parts.iter().any(|p| p.eq_ignore_ascii_case(w)));
    is_all_there || is_part
}

fn is_in_app(name: &str, s: &Step) -> bool {
    let wanted = program(name);
    let opens = match s.line {
        Line::Open { what } => program(what) == wanted || mentions(what, name),
        _ => false,
    };
    // Many "apps" are pages in a browser, and only the title says so.
    let title = s.scene.window.as_ref().map_or("", |w| w.title.as_str());
    opens || program(s.app) == wanted || mentions(title, name)
}

fn is_on_site(site: &str, s: &Step) -> bool {
    let fits = |host: String| host == site || host.ends_with(&format!(".{site}"));
    if texts_of(s.line).iter().any(|t| t.split_whitespace().filter_map(crate::fold::host).any(fits)) {
        return true;
    }
    let is_browser = matches!(program(s.app).as_str(), "chrome" | "edge" | "firefox" | "brave" | "opera" | "vivaldi" | "arc");
    let label = site.split('.').next().unwrap_or(site);
    is_browser && s.scene.window.as_ref().is_some_and(|w| mentions(&w.title, site) || (label.chars().count() >= 4 && mentions(&w.title, label)))
}

fn is_in_folder(folder: &str, s: &Step) -> bool {
    let folder = at_home(&crate::fold::path(folder));
    let inside = |path: &str| {
        let path = at_home(&crate::fold::path(path));
        path == folder || path.strip_prefix(folder.trim_end_matches('\\')).is_some_and(|rest| rest.starts_with('\\'))
    };
    match s.line {
        Line::Use { tool, input } => crate::fold::tool(tool, input).iter().flat_map(|shape| &shape.objects).any(|o| inside(o)),
        line => texts_of(line).iter().any(|t| crate::fold::is_path(t) && inside(t)),
    }
}

/// `C:\Users\ann\Desktop\x` and `Desktop\x` are the same place for our tools.
fn at_home(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("%userprofile%\\") {
        return rest.to_string();
    }
    let mut parts = path.splitn(4, '\\');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(drive), Some("users"), Some(_), Some(rest)) if drive.ends_with(':') => match rest.split_once('\\') {
            // Windows may keep Desktop and Documents in there.
            Some((cloud, inside)) if cloud.starts_with("onedrive") => inside.to_string(),
            _ => rest.to_string(),
        },
        _ => path.to_string(),
    }
}

/// Every text in a line that may name a person, a page or a file. Text that is only typed names nobody.
fn texts_of(line: &Line) -> Vec<String> {
    match line {
        Line::Careful(line) | Line::Each { step: line, .. } | Line::When { step: line, .. } | Line::Until { step: Some(line), .. } => texts_of(line),
        Line::Open { what } => vec![what.clone()],
        Line::Use { input, .. } => {
            let mut out = Vec::new();
            strings(input, &mut out);
            out
        }
        _ => Vec::new(),
    }
}

/// The texts of a tool call, without what is only written into something.
fn strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Array(all) => all.iter().for_each(|v| strings(v, out)),
        Value::Object(fields) => {
            let named = fields.iter().filter(|(name, _)| !matches!(name.as_str(), "text" | "body" | "content" | "message" | "subject" | "new" | "old"));
            named.for_each(|(_, v)| strings(v, out));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use glider_brain::lines::{Reach, read_line};
    use glider_core::{Item, Kind, Scene, WindowInfo};

    use super::*;

    struct Case<'a> {
        line: &'a str,
        app: &'a str,
        title: &'a str,
        about: &'a str,
        risk: Option<Risk>,
        to: Option<&'a str>,
    }

    const STEP: Case = Case { line: "press \"Send\"", app: "outlook", title: "New mail", about: "", risk: None, to: None };

    fn fits(rule: &str, c: &Case) -> bool {
        let line = read_line(c.line).unwrap();
        let window = WindowInfo { app: c.app.into(), title: c.title.into(), ..WindowInfo::default() };
        let items = c.to.map(|to| Item { kind: Kind::Edit, name: "To".into(), value: Some(to.into()), ..Item::default() }).into_iter().collect();
        let scene = Scene { window: Some(window), items, ..Scene::default() };
        let name = c.line.split('"').nth(1).unwrap_or_default();
        let item = Item { name: name.into(), ..Item::default() };
        let is_press = matches!(line, Line::Press { .. });
        let step = Step { goal: 1, line: &line, words: c.line, app: c.app, reach: Reach::Lasting, scene: &scene, item: is_press.then_some(&item), risk: c.risk, about: c.about };
        from_sentence("r-1", rule).touches(&step)
    }

    #[test]
    fn a_rule_about_a_person_stops_only_sending_to_that_person() {
        let rule = "never send anything to Tom";
        let send = Case { risk: Some(Risk::Send), ..STEP };
        assert!(fits(rule, &Case { about: "Tom Hardy", ..send }) && fits(rule, &Case { about: "tom@example.com", ..send }));
        assert!(fits(rule, &Case { to: Some("Hardy, Tom"), ..send }), "read from the field when nothing else is known");
        assert!(fits(rule, &Case { title: "Tom - WhatsApp", app: "whatsapp", ..send }));
        assert!(!fits(rule, &Case { about: "Priya", title: "Tom's party", ..send }), "the receiver counts and not the subject");
        assert!(!fits(rule, &Case { about: "Tomasina", ..send }));
        assert!(!fits(rule, &Case { line: "press \"Attach\"", about: "Tom", ..STEP }), "attaching sends nothing");
        assert!(fits("never write to Tom Hardy", &Case { about: "Tom", ..send }));
        assert!(fits(rule, &Case { line: "use gmail_send {\"to\":\"tom@example.com\",\"body\":\"hi\"}", ..send }));
        assert!(!fits(rule, &Case { line: "use gmail_send {\"to\":\"ann@example.com\",\"body\":\"about Tom\"}", about: "ann@example.com", ..send }));
    }

    #[test]
    fn places_and_programs_are_recognised_in_other_spellings() {
        let photos = "never delete or move anything in C:\\Users\\ann\\Pictures\\Photos";
        for line in [
            "use files {\"do\":\"recycle\",\"paths\":[\"Pictures/Photos/a.jpg\"]}",
            "use shell {\"command\":\"del \\\"C:\\\\Users\\\\ann\\\\Pictures\\\\Photos\\\\a.jpg\\\"\"}",
            "use files {\"do\":\"move\",\"paths\":[\"C:\\\\Users\\\\ann\\\\Pictures\\\\Photos\"],\"to\":\"Desktop\"}",
        ] {
            assert!(fits(photos, &Case { line, ..STEP }), "{line}");
        }
        for line in ["use files {\"do\":\"list\",\"paths\":[\"Pictures/Photos\"]}", "use files {\"do\":\"recycle\",\"paths\":[\"Pictures/Photos2/a.jpg\"]}"] {
            assert!(!fits(photos, &Case { line, ..STEP }), "{line}");
        }
        let documents = "Never delete anything in Documents";
        for path in ["Documents/a.txt", "C:/Users/ann/Documents/x/a.txt", "C:/Users/ann/OneDrive/Documents/a.txt"] {
            let line = format!("use files {{\"do\":\"recycle\",\"paths\":[\"{path}\"]}}");
            assert!(fits(documents, &Case { line: &line, ..STEP }), "{path}");
        }
        let site = "never open facebook.com";
        assert!(fits(site, &Case { line: "open \"https://www.facebook.com/x\"", ..STEP }) && fits(site, &Case { line: "open \"m.facebook.com\"", ..STEP }));
        assert!(!fits(site, &Case { line: "open \"notfacebook.com\"", ..STEP }));
        let word = "never use Word";
        assert!(fits(word, &Case { app: "winword", ..STEP }) && fits(word, &Case { line: "open \"word\"", ..STEP }) && !fits(word, &STEP));
        assert!(fits("don't ever open Instagram", &Case { line: "open \"https://instagram.com\"", ..STEP }));
    }

    #[test]
    fn what_code_does_not_understand_asks_or_only_advises() {
        let does = |say: &str| from_sentence("r-1", say).does;
        assert_eq!(does("never send anything to Tom"), Does::Refuse);
        assert_eq!(does("never send mails to Tom on Sundays"), Does::AskFirst);
        assert_eq!(does("never delete my photos"), Does::AskFirst);
        assert_eq!(does("never pay without asking me"), Does::AskFirst);
        assert_eq!(does("always use Chrome"), Does::Use);
        for say in ["always save as PDF", "always answer in English", "never touch my hair", "the printer needs two trays"] {
            assert_eq!((does(say), from_sentence("r-1", say).touches.len()), (Does::Advice, 0), "{say}");
        }
        assert!(!fits("the printer needs two trays", &STEP), "a rule without things touches nothing");
    }

    #[test]
    fn a_rule_survives_its_card() {
        for say in ["never send anything to Tom", "never delete or move anything in D:\\Photos", "always use Chrome", "always save as PDF", "never pay without asking me"] {
            let rule = from_sentence("r-3", say);
            assert_eq!(from_card(&to_card(&rule)), Some(rule), "{say}");
        }
        let short = from_card(&Card::new("rule", "").with("say", "no more mails to Tom")).unwrap();
        assert_eq!((short.does, short.touches), (Does::Refuse, vec!["person Tom".to_string(), "kind send".into()]));
        assert_eq!(from_card(&Card::new("r-1", "rule").with("does", "refuse")), None);
        assert_eq!(from_card(&Card::new("r-1", "rule").with("say", "x").with("does", "dance")), None);
    }
}
