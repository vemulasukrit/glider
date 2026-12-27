//! Judges a button by the words on it and around it, in seven languages.
//!
//! A wrong "harmless" could send or delete something without a yes. A wrong "risky"
//! only costs a question, but too many questions teach people to stop reading them.
//! So the words must stand where a command stands: "Delete" and "Delete 4 files" are
//! commands, "Undo delete", "Payment history" and "Sender" are not.

use std::sync::LazyLock;

use glider_core::Risk;

use super::plain::plain;
use super::words::{ADVERTS, BILLS, COMMITS, COMMITS_NEARBY, GUARD_WORDS, GUARDS, LANGUAGES, Language, NOT, Phrases, WEAKENS};

/// Judges pressing a control. The first line of `words` is what stands on the control,
/// the other lines are what stands around it: the question above it, the window title.
pub fn press(words: &str, app: &str) -> Option<Risk> {
    let control = Control::read(words);
    if matches!(control.kind, Kind::Tab | Kind::Field) {
        return None;
    }
    let own = plain(&control.own);
    let own: Vec<&str> = own.split(' ').filter(|w| !w.is_empty()).collect();
    if guards_the_pc(&own) || weakens_the_pc(&own) {
        return Some(Risk::Security);
    }
    if control.kind == Kind::Switch {
        // A switch or a tick only changes a setting, whatever its words say.
        return judge(&own).risk().filter(|r| *r == Risk::Security);
    }
    if own.is_empty() || own.len() > control.kind.most_words() || opens_a_dialog(&control.own, own.len()) {
        return None;
    }
    let app = plain(app);
    if let Some(risk) = in_a_special_app(&own, &app).or_else(|| on_the_bill(&control, &own, is_store(&app))) {
        return Some(risk);
    }
    match judge(&own) {
        Verdict::Risky(risk, _) => Some(risk),
        Verdict::Harmless => None,
        Verdict::Unclear => answers_a_question(&own, &control.around),
    }
}

/// Judges pressing Enter after typing `typed` into a box. In a terminal that runs a
/// command, in a chat it sends a message, and in a search box it does neither.
pub fn enter(typed: &str, words: &str, app: &str) -> Option<Risk> {
    let app = plain(app);
    let is = |names: &[&str]| names.iter().any(|n| app.split(' ').any(|w| w == *n) || app == *n);
    if is(&["windowsterminal", "terminal", "powershell", "pwsh", "cmd", "conhost", "openconsole", "wt", "bash", "mintty", "wsl", "alacritty", "wezterm"]) {
        return super::command(typed);
    }
    let control = Control::read(words);
    let around = control.around.iter().map(|w| plain(w)).collect::<Vec<_>>();
    if app == "explorer" && around.iter().any(|w| w == "run") {
        // The Run box starts programs.
        return super::command(typed);
    }
    let own = plain(&control.own);
    let begins = |starts: &[&str]| starts.iter().any(|s| own.starts_with(s));
    if begins(&["search", "find", "filter", "address", "suche", "buscar", "rechercher", "pesquisar"]) {
        return None;
    }
    let chat = is(&["whatsapp", "slack", "teams", "ms teams", "discord", "telegram", "signal", "messenger", "skype", "wechat", "line", "viber", "zoom"]);
    let asks_for_a_message = begins(&[
        "type a message", "write a message", "send a message", "message", "reply", "write a reply", "add a comment", "write a comment", "add a reply",
        "post your reply", "comment", "start a new message", "say something", "chat", "nachricht", "escribe un mensaje", "mensaje", "ecrire un message",
        "mensagem", "digite uma mensagem", "संदेश", "మెసేజ్", "సందేశం",
    ]);
    (chat || asks_for_a_message).then_some(Risk::Send)
}

// ---------------------------------------------------------------- the control

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Button,
    Link,
    /// Something in a list. Pressing it selects it.
    Item,
    /// Plain words or a picture that may or may not do something.
    Words,
    Switch,
    Tab,
    /// A place to type or to scroll.
    Field,
    Unknown,
}

impl Kind {
    fn from_word(word: &str) -> Option<Kind> {
        Some(match word {
            "button" | "split button" | "menuitem" | "menu item" | "btn" => Kind::Button,
            "link" | "hyperlink" => Kind::Link,
            "item" | "list item" | "listitem" | "tree item" | "treeitem" | "row" | "cell" | "data item" | "option" => Kind::Item,
            "text" | "image" | "heading" | "group" | "control" | "pane" | "graphic" => Kind::Words,
            "checkbox" | "check box" | "radio" | "radio button" | "switch" | "toggle switch" | "toggle button" => Kind::Switch,
            "tab" | "tab item" | "tabitem" => Kind::Tab,
            "edit" | "dropdown" | "combo box" | "combobox" | "text box" | "textbox" | "search box" | "document" | "slider" | "number" | "spinner"
            | "list" | "menu" | "tree" | "table" | "toolbar" | "progress" => Kind::Field,
            _ => return None,
        })
    }

    /// Longer than this, it is a headline or a file name and not a command.
    fn most_words(self) -> usize {
        match self {
            Kind::Button => usize::MAX,
            Kind::Unknown => 14,
            Kind::Link => 7,
            Kind::Words => 4,
            _ => 3,
        }
    }
}

/// The words of `Hands::describe`, taken apart.
pub(super) struct Control {
    kind: Kind,
    /// The words on the control itself.
    pub own: String,
    /// The same with everything behind a divider: "Upgrade · $20".
    line: String,
    /// The words around it, closest first.
    pub around: Vec<String>,
}

impl Control {
    pub fn read(words: &str) -> Control {
        let mut lines = words.lines().map(str::trim).filter(|l| !l.is_empty());
        let (mut kind, first, beside) = read_line(lines.next().unwrap_or_default());
        let mut own = first.split(['\t', '|', '·']).next().unwrap_or_default().trim().to_string();
        if let Some(name) = from_code_name(&own) {
            own = name;
            kind = Kind::Button;
        }
        let mut around: Vec<String> = first.split(['\t', '|', '·']).skip(1).map(|s| s.trim().to_string()).collect();
        around.extend(beside);
        for line in lines {
            let (kind, text, beside) = read_line(line);
            // Other buttons say nothing about this one.
            if !matches!(kind, Kind::Button | Kind::Link | Kind::Switch | Kind::Tab | Kind::Item) {
                around.push(text);
                around.extend(beside);
            }
        }
        Control { kind, own: without_hint(&own), line: first, around }
    }
}

/// Reads `[12] button "Send" in "New message"` as well as plain `Send`.
/// Gives the kind, the words, and other quoted words on the same line.
fn read_line(line: &str) -> (Kind, String, Vec<String>) {
    let line = match line.strip_prefix('[').and_then(|l| l.split_once(']')) {
        Some((id, rest)) if id.chars().all(|c| c.is_ascii_digit()) => rest.trim(),
        _ => line,
    };
    let (before, rest) = line.split_at(line.find(['"', '“', ':']).unwrap_or(line.len()));
    let quoted: Vec<String> = pieces_in_quotes(rest);
    let before = before.trim().to_lowercase();
    if let Some(kind) = Kind::from_word(&before) {
        if let Some(words) = rest.strip_prefix(':') {
            return (kind, words.trim().trim_matches(['"', '“', '”']).to_string(), Vec::new());
        }
        if let [words, others @ ..] = quoted.as_slice() {
            return (kind, words.clone(), others.to_vec());
        }
    }
    if let ("", [words, others @ ..]) = (before.as_str(), quoted.as_slice()) {
        let after = rest.rsplit(['"', '”']).next().unwrap_or_default();
        let kind = after.split([',', '(', ')']).map(|w| w.trim().to_lowercase()).find_map(|w| Kind::from_word(&w));
        return (kind.unwrap_or(Kind::Unknown), words.clone(), others.to_vec());
    }
    for ending in [" button", " (button)", ", button", " btn", " menu item"] {
        // `get` because a label may end in the middle of a letter of several bytes.
        if let Some(cut) = line.len().checked_sub(ending.len())
            && line.get(cut..).is_some_and(|end| end.eq_ignore_ascii_case(ending))
        {
            return (Kind::Button, line[..cut].trim().to_string(), Vec::new());
        }
    }
    (Kind::Unknown, line.to_string(), Vec::new())
}

fn pieces_in_quotes(text: &str) -> Vec<String> {
    text.split(['"', '“', '”']).skip(1).step_by(2).map(|s| s.trim().to_string()).collect()
}

/// Buttons without words sometimes only have the name the programmer gave them:
/// "btnSend", "delete-button". Anything else in one piece is a real name.
fn from_code_name(own: &str) -> Option<String> {
    let small = own.to_lowercase();
    let marked = small.starts_with("btn") || small.ends_with("btn") || small.ends_with("button") && small.len() > "button".len();
    if !marked || own.contains(char::is_whitespace) {
        return None;
    }
    let mut out = String::new();
    let mut before = ' ';
    for c in own.chars() {
        if c.is_uppercase() && before.is_lowercase() || matches!(c, '_' | '-' | '.') {
            out.push(' ');
        }
        out.push(c);
        before = c;
    }
    let small = out.to_lowercase();
    let words: Vec<&str> = small.split([' ', '_', '-', '.']).filter(|w| !matches!(*w, "" | "btn" | "button")).collect();
    // "sendbutton" has no visible seam.
    let words = words.join(" ");
    let words = words.strip_suffix("button").or_else(|| words.strip_suffix("btn")).or_else(|| words.strip_prefix("btn")).unwrap_or(&words);
    Some(words.trim().to_string())
}

/// Takes shortcut hints off a label: "Send (Ctrl+Enter)", "Post (3)", "削除(D)".
fn without_hint(own: &str) -> String {
    let own = own.trim();
    if let Some(open) = own.rfind(['(', '['])
        && own.ends_with([')', ']'])
        && plain(&own[open..]).split(' ').all(is_key_name)
    {
        return own[..open].trim().to_string();
    }
    let mut words: Vec<&str> = own.split_whitespace().collect();
    while words.len() > 1 && words.last().is_some_and(|w| w.contains('+') && plain(w).split(' ').all(is_key_name)) {
        words.pop();
    }
    words.join(" ")
}

fn is_key_name(word: &str) -> bool {
    matches!(word, "ctrl" | "strg" | "control" | "alt" | "shift" | "umschalt" | "maj" | "win" | "cmd" | "enter" | "return" | "eingabe" | "del" | "entf" | "suppr" | "and")
        || word.chars().count() <= 1
        || word.chars().all(|c| c.is_ascii_digit())
        || word.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok())
}

/// "Uninstall…" asks again in a window of its own, so nothing happens yet.
/// A long label is only cut off.
fn opens_a_dialog(own: &str, words: usize) -> bool {
    words <= 5 && (own.trim_end().ends_with('…') || own.trim_end().ends_with("..."))
}

// ---------------------------------------------------------------- the tables, ready to compare

/// A phrase as its words, and how to show it.
pub(super) struct Phrase {
    words: Vec<String>,
    /// Counts only when it is the whole label.
    whole: bool,
    /// None = harmless.
    risk: Option<Risk>,
    pub shown: &'static str,
}

impl Phrase {
    fn all(list: &'static str, risk: Option<Risk>) -> impl Iterator<Item = Phrase> {
        list.split(',').map(str::trim).filter(|p| !p.is_empty()).map(move |entry| {
            let shown = entry.trim_end_matches('!');
            let words = plain(shown).split(' ').map(str::to_string).collect();
            Phrase { words, whole: entry.ends_with('!'), risk, shown }
        })
    }

    fn table(risky: Phrases, harmless: &'static str) -> Vec<Phrase> {
        risky.iter().flat_map(|(risk, list)| Phrase::all(list, Some(*risk))).chain(Phrase::all(harmless, None)).collect()
    }

    fn starts(&self, label: &[&str]) -> bool {
        label.len() >= self.words.len() && self.words.iter().zip(label).all(|(a, b)| a == b)
    }

    fn ends(&self, label: &[&str]) -> bool {
        label.len() >= self.words.len() && self.starts(&label[label.len() - self.words.len()..])
    }
}

/// One language, ready for comparing.
struct Tongue {
    fillers: Vec<Phrase>,
    joins: Vec<String>,
    first: Vec<Phrase>,
    last: Vec<Phrase>,
    calm: Vec<Phrase>,
    yes: Vec<Phrase>,
    no: Vec<Phrase>,
    asks: Vec<String>,
    /// Beginnings of words in questions. None = it is about saving.
    about: Vec<(Option<Risk>, String)>,
}

impl Tongue {
    fn new(words: &'static Language) -> Tongue {
        let list = |list| Phrase::all(list, None).collect::<Vec<_>>();
        let plain_list = |list: &str| list.split(',').map(plain).collect::<Vec<_>>();
        let mut about: Vec<(Option<Risk>, String)> = Vec::new();
        for (risk, stems) in words.about {
            about.extend(plain_list(stems).into_iter().map(|s| (Some(*risk), s)));
        }
        about.extend(plain_list(words.save).into_iter().map(|s| (None, s)));
        Tongue {
            fillers: list(words.fillers),
            joins: plain_list(words.joins),
            first: Phrase::table(words.first, if words.first.is_empty() { "" } else { words.harmless }),
            last: Phrase::table(words.last, if words.last.is_empty() { "" } else { words.harmless }),
            calm: list(words.calm),
            yes: list(words.yes),
            no: list(words.no),
            asks: plain_list(words.asks),
            about,
        }
    }
}

static TONGUES: LazyLock<Vec<Tongue>> = LazyLock::new(|| LANGUAGES.iter().map(|l| Tongue::new(l)).collect());
static GUARD_NAMES: LazyLock<Vec<Phrase>> = LazyLock::new(|| Phrase::all(GUARDS, None).collect());
static WEAKENING: LazyLock<Vec<Phrase>> = LazyLock::new(|| Phrase::all(WEAKENS, None).collect());
static GUARDED: LazyLock<Vec<Phrase>> = LazyLock::new(|| Phrase::all(GUARD_WORDS, None).collect());
static COMMIT_VERBS: LazyLock<Vec<Phrase>> = LazyLock::new(|| Phrase::all(COMMITS, None).collect());
static NEARBY_VERBS: LazyLock<Vec<Phrase>> = LazyLock::new(|| Phrase::all(COMMITS_NEARBY, None).collect());
static NOT_WORDS: LazyLock<Vec<String>> = LazyLock::new(|| NOT.split(',').map(plain).collect());

// ---------------------------------------------------------------- the judgement

pub(super) enum Verdict {
    Risky(Risk, &'static Phrase),
    /// The label is known and does no harm.
    Harmless,
    /// The label alone says too little: "OK", "Next", or a name.
    Unclear,
}

impl Verdict {
    fn risk(&self) -> Option<Risk> {
        match self {
            Verdict::Risky(risk, _) => Some(*risk),
            _ => None,
        }
    }
}

/// Reads a label as a command.
pub(super) fn judge(own: &[&str]) -> Verdict {
    let mut best: Option<&'static Phrase> = None;
    let mut harmless = false;
    for tongue in TONGUES.iter() {
        for phrase in [tongue.command_first(own), tongue.command_last(own)].into_iter().flatten() {
            harmless |= phrase.risk.is_none();
            if phrase.risk.is_some() && best.is_none_or(|b| b.words.len() < phrase.words.len()) {
                best = Some(phrase);
            }
        }
    }
    match best.and_then(|phrase| Some((phrase.risk?, phrase))) {
        Some((risk, phrase)) => Verdict::Risky(risk, phrase),
        None if harmless => Verdict::Harmless,
        None => Verdict::Unclear,
    }
}

impl Tongue {
    /// "Send message", "Yes, delete it", "Save and publish".
    fn command_first(&self, own: &[&str]) -> Option<&Phrase> {
        // Where commands may also come last, "nicht" can stand anywhere.
        if !self.last.is_empty() && self.is_calm_somewhere(own) {
            return None;
        }
        let found = self.command_at_start(own);
        if found.is_some() || self.calm.iter().any(|c| c.starts(own)) {
            return found;
        }
        let parts = own.iter().enumerate().filter(|(_, w)| self.joins.iter().any(|j| j == *w));
        parts.filter_map(|(at, _)| self.command_at_start(&own[at + 1..])).find(|p| p.risk.is_some())
    }

    fn is_calm_somewhere(&self, own: &[&str]) -> bool {
        (0..own.len()).any(|at| self.calm.iter().any(|c| c.starts(&own[at..])))
    }

    fn command_at_start(&self, mut own: &[&str]) -> Option<&Phrase> {
        while !own.is_empty() {
            if let Some(phrase) = longest(self.first.iter().filter(|p| p.starts(own) && (!p.whole || p.words.len() == own.len()))) {
                return Some(phrase);
            }
            let skip = longest(self.fillers.iter().filter(|p| p.starts(own))).map(|p| p.words.len());
            let number = own[0].chars().all(|c| c.is_ascii_digit());
            own = &own[skip.or(number.then_some(1))?..];
        }
        None
    }

    /// "Nachricht senden", "फ़ाइल हटाएं", "ఫైల్ తొలగించు".
    fn command_last(&self, own: &[&str]) -> Option<&Phrase> {
        let found = self.command_at_end(own);
        if let Some(phrase) = found {
            // "nicht speichern" is a command of its own. "nicht senden" is not.
            let rest = &own[..own.len() - phrase.words.len()];
            return (!self.is_calm_somewhere(rest)).then_some(phrase);
        }
        let joined = own.iter().rposition(|w| self.joins.iter().any(|j| j == w))?;
        self.command_last(&own[..joined]).filter(|p| p.risk.is_some())
    }

    fn command_at_end(&self, mut own: &[&str]) -> Option<&Phrase> {
        while !own.is_empty() {
            if let Some(phrase) = longest(self.last.iter().filter(|p| p.ends(own) && (!p.whole || p.words.len() == own.len()))) {
                return Some(phrase);
            }
            let skip = longest(self.fillers.iter().filter(|p| p.ends(own))).map(|p| p.words.len());
            own = &own[..own.len() - skip?];
        }
        None
    }
}

/// The phrase that says most wins: "send feedback" over "send".
fn longest<'a>(phrases: impl Iterator<Item = &'a Phrase>) -> Option<&'a Phrase> {
    phrases.max_by_key(|p| p.words.len())
}

/// "Real-time protection", with or without "On" or "Off".
fn guards_the_pc(own: &[&str]) -> bool {
    let end = own.iter().rposition(|w| !matches!(*w, "on" | "off" | "toggle" | "switch")).map_or(0, |at| at + 1);
    GUARD_NAMES.iter().any(|g| g.words.len() == end && g.starts(&own[..end]))
}

/// "Turn off Windows Defender Firewall".
fn weakens_the_pc(own: &[&str]) -> bool {
    WEAKENING.iter().any(|w| w.starts(own)) && (1..own.len()).any(|at| GUARDED.iter().any(|g| g.starts(&own[at..])))
}

fn is_store(app: &str) -> bool {
    app.starts_with("winstore") || app.split(' ').any(|w| w == "store")
}

/// Words that only mean something risky in one app.
fn in_a_special_app(own: &[&str], app: &str) -> Option<Risk> {
    let starts = |list: &[&str]| list.contains(&own[0]);
    if is_store(app) && own.len() <= 2 && starts(&["get", "update", "free"]) {
        return Some(Risk::Install);
    }
    let guard = app.contains("sechealth") || app.contains("windows security");
    let weakens = starts(&["off", "restore", "allow", "remove", "dismiss", "exclusions"]) || own.starts_with(&["turn", "off"]) || own.starts_with(&["add", "an", "exclusion"]);
    (guard && weakens).then_some(Risk::Security)
}

/// A price together with a verb that accepts it: "Subscribe for $9.99", or "Confirm"
/// next to "Total ₹499". "Up to 20% off above ₹499" is only advertising.
fn on_the_bill(control: &Control, own: &[&str], store: bool) -> Option<Risk> {
    let any = |list: &str, words: &[&str]| list.split(',').map(plain).any(|w| words.contains(&w.as_str()));
    if has_price(&control.line) {
        let verb = COMMIT_VERBS.iter().any(|v| v.starts(own));
        let only_price = (store || control.kind == Kind::Button) && !own.iter().any(|w| w.chars().count() > 3 && w.chars().all(char::is_alphabetic));
        return ((verb || only_price) && own.len() <= 9 && !any(ADVERTS, own)).then_some(Risk::Pay);
    }
    if !NEARBY_VERBS.iter().any(|v| v.starts(own)) || own.len() > 4 {
        return None;
    }
    let billed = control.around.iter().any(|line| {
        let words = plain(line);
        has_price(line) && any(BILLS, &words.split(' ').collect::<Vec<_>>())
    });
    billed.then_some(Risk::Pay)
}

/// A number next to a sign or a short name for money.
pub(super) fn has_price(text: &str) -> bool {
    const SIGNS: &[char] = &['₹', '$', '€', '£', '¥', '₩', '₺', '₽', '₴', '₦', '₫', '฿', '₱', '₪', '₿'];
    let chars: Vec<char> = text.chars().collect();
    let digit_near = |at: usize, step: isize| {
        let mut at = at as isize + step;
        while chars.get(at as usize).is_some_and(|c| c.is_whitespace() || *c == '.') && at >= 0 {
            at += step;
        }
        at >= 0 && chars.get(at as usize).is_some_and(char::is_ascii_digit)
    };
    if (0..chars.len()).any(|at| SIGNS.contains(&chars[at]) && (digit_near(at, 1) || digit_near(at, -1))) {
        return true;
    }
    let small = text.to_lowercase();
    let words: Vec<&str> = small.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let number = |w: Option<&&str>| w.is_some_and(|w| w.starts_with(|c: char| c.is_ascii_digit()));
    let code = |w: &str| matches!(w, "rs" | "inr" | "usd" | "eur" | "gbp" | "jpy" | "cad" | "aud" | "brl" | "mxn" | "chf" | "aed" | "sgd" | "euro" | "euros");
    let glued = |w: &str| w.strip_prefix("rs").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    words.iter().enumerate().any(|(at, w)| glued(w) || code(w) && (number(words.get(at + 1)) || at > 0 && number(words.get(at - 1))))
}

/// The label is exactly one of these phrases.
fn is_one_of(own: &[&str], pick: fn(&Tongue) -> &Vec<Phrase>) -> bool {
    TONGUES.iter().any(|t| pick(t).iter().any(|p| p.words.len() == own.len() && p.starts(own)))
}

/// "OK", "Yes", "No": words that say nothing without the question.
pub(super) fn is_only_an_answer(own: &[&str]) -> bool {
    is_one_of(own, |t| &t.yes) || is_one_of(own, |t| &t.no)
}

/// "Yes", "OK" or "Leave" take their meaning from the question of the window.
fn answers_a_question(own: &[&str], around: &[String]) -> Option<Risk> {
    let (yes, no) = (is_one_of(own, |t| &t.yes), is_one_of(own, |t| &t.no));
    if !yes && !no {
        return None;
    }
    let mut saving = false;
    for line in around {
        match question(line) {
            Some(Asked::About(risk)) if yes => return Some(risk),
            Some(Asked::LosesWork) if yes => return Some(Risk::Delete),
            Some(Asked::ToSave) => saving = true,
            _ => {}
        }
    }
    (no && saving).then_some(Risk::Delete)
}

enum Asked {
    About(Risk),
    /// "Leave without saving?": yes throws work away.
    LosesWork,
    /// "Do you want to save?": no throws work away.
    ToSave,
}

/// Finds out what a window asks: a title such as "Delete file", or a sentence such as
/// "Are you sure you want to delete these 4 items?".
fn question(line: &str) -> Option<Asked> {
    let text = plain(line);
    let words: Vec<&str> = text.split(' ').collect();
    if words.len() <= 5
        && let Verdict::Risky(risk, _) = judge(&words)
    {
        return Some(Asked::About(risk));
    }
    if words == ["run"] {
        // The Run box of Windows starts whatever was typed into it.
        return Some(Asked::About(Risk::Command));
    }
    for tongue in TONGUES.iter() {
        let asked = tongue.asks.iter().filter_map(|a| Some(find_phrase(&text, a)? + a.len())).min();
        let is_question = asked.is_some() || line.contains(['?', '¿']);
        if !is_question {
            continue;
        }
        // What follows "Do you want to" says more than the sentences before it.
        let after = asked.and_then(|at| tongue.topic(&text[at..]));
        if let Some(topic) = after.or_else(|| tongue.topic(&text)) {
            return Some(topic);
        }
    }
    None
}

/// Finds a phrase at the start of a word.
fn find_phrase(text: &str, phrase: &str) -> Option<usize> {
    text.match_indices(phrase).map(|(at, _)| at).find(|at| *at == 0 || text.as_bytes()[at - 1] == b' ')
}

impl Tongue {
    /// The first word in a question that says what it is about.
    fn topic(&self, text: &str) -> Option<Asked> {
        let (at, risk) = self.about.iter().filter_map(|(risk, stem)| Some((find_phrase(text, stem)?, *risk))).min_by_key(|(at, _)| *at)?;
        if let Some(risk) = risk {
            return Some(Asked::About(risk));
        }
        let unsaved = text[at..].starts_with("un");
        let mut before = text[..at].split(' ').rev().filter(|w| !w.is_empty()).take(3);
        Some(if unsaved || before.any(|w| NOT_WORDS.iter().any(|n| n == w)) { Asked::LosesWork } else { Asked::ToSave })
    }
}
