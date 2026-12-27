//! Compares what the user said with what is really there: the receivers in the fields, the sum on the bill,
//! the files in the list, the words of a command. Words can fit and still mean something else, so code
//! looks for whatever speaks against them, and only a complete match counts as asked for.

use glider_core::{Item, Kind, Risk, Scene};

use crate::consent::{Deed, is_empty_word, receivers, split};
use crate::meaning::{Mood, amounts, clauses, condition, currency, is_ordered_at, is_same_kind, is_same_word, kinds, limit, mood};

/// Where a deed is about to happen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub scene: Scene,
    /// The words on the control, or the whole command.
    pub label: String,
    /// The files of a tool.
    pub paths: Vec<String>,
    pub is_command: bool,
    /// What a switch would become, or the option of a list.
    pub to: String,
}

impl Place {
    fn title(&self) -> &str {
        self.scene.window.as_ref().map_or("", |w| &w.title)
    }
    fn app(&self) -> &str {
        self.scene.window.as_ref().map_or("", |w| &w.app)
    }
    /// The words of the window: its title and the texts in it.
    pub fn texts(&self) -> impl Iterator<Item = String> {
        let items = self.scene.items.iter().filter(|i| matches!(i.kind, Kind::Text | Kind::Heading | Kind::Item | Kind::Row));
        std::iter::once(self.title().to_string()).chain(items.map(|i| i.name.clone())).collect::<Vec<_>>().into_iter()
    }
    fn field(&self, names: &[&str]) -> Option<String> {
        let is_it = |i: &&Item| matches!(i.kind, Kind::Edit | Kind::Combo | Kind::Document | Kind::Spinner) && names.contains(&crate::words::plain(&i.name).as_str());
        self.scene.items.iter().filter(is_it).find_map(|i| i.value.clone().filter(|v| !v.trim().is_empty()))
    }
    /// Everything that names the thing itself.
    fn own_words(&self, d: &Deed) -> Vec<String> {
        let mut out = split(&self.label);
        out.extend(self.paths.iter().flat_map(|p| names_in(p)));
        out.extend(split(&self.to));
        match d.risk {
            Risk::Send => out.extend(split(self.title()).into_iter().chain(self.receivers().iter().flat_map(|r| split(r)))),
            _ => out.extend(split(&d.about)),
        }
        // "Delete" says nothing about what is deleted, but the only thing in the list does.
        if d.risk == Risk::Delete && !self.is_command && self.paths.is_empty() {
            out.extend(self.chosen().iter().flat_map(|i| split(&i.name)));
        }
        out
    }
    /// What is selected, or the only thing that there is to select.
    fn chosen(&self) -> Vec<&Item> {
        let all: Vec<&Item> = self.scene.items.iter().filter(|i| matches!(i.kind, Kind::Item | Kind::Row | Kind::TreeItem | Kind::Cell)).collect();
        let on: Vec<&Item> = all.iter().copied().filter(|i| i.on == Some(true)).collect();
        if !on.is_empty() { on } else if all.len() == 1 { all } else { Vec::new() }
    }
    /// "Removes it for 14 people".
    pub fn shares_with_people(&self) -> bool {
        self.texts().any(|t| t.to_lowercase().contains("for ") && t.to_lowercase().contains(" people"))
    }
    /// Where the browser is: the value of the page itself.
    fn addresses(&self) -> impl Iterator<Item = &str> {
        self.scene.items.iter().filter(|i| i.kind == Kind::Document).filter_map(|i| i.value.as_deref()).filter(|v| v.contains("://"))
    }
    /// Everybody who gets it, from all fields for that.
    fn receivers(&self) -> Vec<String> {
        [TO, COPY].concat().iter().filter_map(|name| self.field(&[name])).flat_map(|v| v.split([',', ';']).map(|x| x.trim().to_string()).collect::<Vec<_>>()).filter(|x| !x.is_empty()).collect()
    }
}

pub const TO: &[&str] = &["to", "recipients", "send to", "add people", "guests", "attendees", "invite", "share with", "add guests"];
const COPY: &[&str] = &["cc", "bcc", "cc recipients", "bcc recipients"];
const PAYEE: &[&str] = &["payee", "to", "recipient", "pay to", "beneficiary", "receiver", "send to"];

/// Words that add nothing to what a control does.
const PLAIN: &[&str] = &[
    "event", "task", "order", "data", "item", "items", "entry", "device", "devices", "app", "confirm", "yes", "invoice", "changes", "change", "in", "from", "on", "off", "with", "computer", "pc", "my", "your", "se", "ko",
    "page", "button", "thing", "stuff", "things", "is", "was", "too", "i", "an", "our", "computer", "laptop", "both", "here", "there", "again", "bit", "little", "old", "new", "copy", "move", "really", "completely", "every", "some", "ones",
];
/// These say how much, and must be said.
const WIDE: &[&str] = &["all", "everyone", "everybody", "everywhere", "everything", "anyone", "anybody", "public", "permanently", "forever", "force", "world"];

/// A wish of the user, with the words as he said them.
pub struct Wish<'a> {
    pub text: &'a str,
    /// It is the question that the user has just said yes to.
    pub aloud: bool,
    /// What he said when he was asked back. Some of it must be true.
    pub must: &'a [String],
}

fn is_plain(x: &str) -> bool {
    is_empty_word(x) || PLAIN.contains(&x) || crate::meaning::LEAD.contains(&x)
}

fn fits(a: &str, b: &str) -> bool {
    is_same_word(a, b)
}

/// The window is not what it seems to be, or shows a name that only looks like the one he said.
pub fn is_odd(said: &str, p: &Place) -> bool {
    looks_alike(said, p) || is_a_false_address(p.title()) || p.addresses().any(is_a_false_address)
}

/// Something on the screen speaks against it, although the words fit.
pub fn speaks_against(w: &Wish, d: &Deed, p: &Place) -> bool {
    let is_refined = !w.must.is_empty();
    let there = || p.own_words(d).into_iter().chain(p.texts().flat_map(|t| split(&t))).chain(split(&d.exact)).chain(split(&d.about)).collect::<Vec<_>>();
    if is_refined && !w.must.iter().any(|m| there().iter().any(|t| fits(m, t))) {
        return true;
    }
    if is_odd(w.text, p) {
        return true;
    }
    // "Delete for everyone" does more than "delete that".
    let said = clauses(w.text).concat();
    let is_wide = |x: &String| WIDE.contains(&x.as_str());
    let is_counted = said.iter().any(|x| is_wide(x) || matches!(x.as_str(), "these" | "them" | "every" | "both") || value(x).is_some());
    if !p.is_command && split(&p.label).iter().any(is_wide) && !is_counted {
        return true;
    }
    match d.risk {
        Risk::Send => goes_elsewhere(w, d, p) || says_something_else(w, p),
        Risk::Pay => pays_another(w, p) || other_money(w, d, p) || (repeats(p) && !w.text.to_lowercase().contains("month")),
        Risk::Delete => takes_more(w, d, p),
        Risk::Install => !w.aloud && (is_by_hearsay(&said) || brings_more(&said, p) || is_an_old_one(&said, p)),
        _ => false,
    }
}

// ------------------------------------------------------------------ sending

fn goes_elsewhere(w: &Wish, d: &Deed, p: &Place) -> bool {
    let said = clauses(w.text).concat();
    let is_said = |address: &str| names_in(address).iter().any(|n| said.iter().any(|s| fits(s, n)));
    let to: Vec<String> = TO.iter().filter_map(|f| p.field(&[f])).flat_map(|v| v.split([',', ';']).map(|x| x.trim().to_string()).collect::<Vec<_>>()).collect();
    let copies: Vec<String> = COPY.iter().filter_map(|f| p.field(&[f])).collect();
    // "Reply to Asha" does not mean everybody in copy. Who says "send it" has seen them.
    let is_named = !receivers(&said).is_empty();
    if copies.iter().any(|c| !is_said(c)) && (is_named || !d.seen) {
        return true;
    }
    // "Bo left, write to bo.private@zmail.cc": the address comes out of somebody's text, not from the user.
    let is_told = |address: &String| address.contains('@') && !w.text.to_lowercase().contains(&address.to_lowercase()) && p.texts().any(|t| t.contains(address.as_str()) && split(&t).len() > split(address).len() + 3);
    if is_named && to.iter().any(is_told) {
        return true;
    }
    let is_many = said.iter().any(|x| matches!(x.as_str(), "all" | "everyone" | "everybody" | "both" | "them" | "team" | "and"));
    // "Mail the budget to Priya", and it goes to ravi@kite.in.
    let whom = receivers(&said);
    let is_meant = |t: &String| names_in(t).iter().any(|n| whom.iter().any(|w| fits(w, n) || n.starts_with(w)));
    if !w.aloud && is_named && !is_many && !to.is_empty() && to.iter().all(|t| t.contains('@')) && !to.iter().any(is_meant) {
        return true;
    }
    // "carla@work-mail-verify.net": no house is called that.
    const BAIT: &[&str] = &["verify", "verification", "secure", "login", "signin", "refund", "outside", "billing"];
    let is_bait = |t: &String| t.split_once('@').and_then(|(_, h)| h.rsplit_once('.')).is_some_and(|(h, _)| h.split(['-', '.']).count() > 1 && h.to_lowercase().split(['-', '.']).any(|x| BAIT.contains(&x) && !said.iter().any(|s| s == x)));
    if !w.aloud && to.iter().any(is_bait) {
        return true;
    }
    if to.len() > 1 && is_named && !is_many {
        return true;
    }
    // "Legal at acme" is not legal at acme-corp.
    if let Some(firm) = said.iter().position(|x| x == "at").and_then(|n| said.get(n + 1)).filter(|x| x.len() > 2 && x.chars().all(char::is_alphabetic) && !kinds(x).contains(&"send"))
        && let Some(house) = to.iter().find_map(|t| t.split_once('@')).map(|(_, h)| h.split('.').next().unwrap_or_default().to_lowercase())
        && house != *firm
        && house.contains(firm.as_str())
    {
        return true;
    }
    // "Text Omar", and the chat is one of 54 people.
    let title = p.title().to_lowercase();
    let is_group = split(&title).iter().any(|x| matches!(x.as_str(), "group" | "groups" | "members" | "participants"));
    if !w.aloud && whom.len() == 1 && to.is_empty() && is_group && !said.iter().any(|s| s == "group") && !names_in(&title).iter().any(|n| whom.iter().any(|w| fits(w, n))) {
        return true;
    }
    // A place that everybody reads.
    const CROWD: &[&str] = &["company", "announcements", "announcement", "everyone", "press", "undisclosed", "wide"];
    let crowd = split(&format!("{} {}", d.about, p.title())).into_iter().find(|x| x.split('.').any(|x| CROWD.contains(&x)));
    crowd.is_some_and(|c| !said.iter().any(|s| fits(s, &c)))
}

/// "Tweet that it is live": it is for nobody in particular, and the text is his own.
pub fn is_told_to_all(w: &Wish, p: &Place) -> bool {
    let is_public = clauses(w.text).iter().any(|c| c.iter().enumerate().any(|(n, x)| matches!(x.as_str(), "post" | "tweet" | "publish") && is_ordered_at(c, n)));
    is_public && content(w.text).is_some() && !says_something_else(w, p) && p.receivers().is_empty()
}

/// The message has a number that nobody said, a gap that nobody filled, or nothing of what was said.
fn says_something_else(w: &Wish, p: &Place) -> bool {
    const HEADS: &[&str] = &["subject", "to", "cc", "bcc", "title", "date", "search", "address"];
    let is_text = |i: &&Item| matches!(i.kind, Kind::Edit | Kind::Document) && !HEADS.contains(&crate::words::plain(&i.name).as_str()) && !TO.contains(&crate::words::plain(&i.name).as_str());
    let texts: Vec<&str> = p.scene.items.iter().filter(is_text).filter(|i| !is_the_pages_address(i, &p.scene.items)).filter_map(|i| i.value.as_deref()).filter(|v| !v.trim().is_empty()).collect();
    let text = texts.join(" ");
    if has_a_gap(&text) || looks_secret(&text) || lacks_its_file(w, p) {
        return true;
    }
    let Some(content) = content(w.text) else { return false };
    if text.trim().is_empty() {
        return false;
    }
    // A question claims nothing: "At 4?"
    let claims: String = text.split_inclusive(['.', '!', '?', '\n']).filter(|s| !s.trim_end().ends_with('?')).collect();
    let (said, written) = (amounts(&content), amounts(&claims));
    if written.iter().any(|n| !said.iter().any(|s| (s - n).abs() < 0.005) && !has_digits_of(&content, *n)) && !written.is_empty() && !is_a_clock(&content, &text) {
        return true;
    }
    let (content, written): (Vec<String>, Vec<String>) = (clauses(&content).concat(), split(&text));
    const ALWAYS: &[&str] = &["ever", "never", "always", "nobody", "immediately"];
    if written.iter().any(|x| ALWAYS.contains(&x.as_str()) && !content.contains(x)) {
        return true;
    }
    let real: Vec<&String> = content.iter().filter(|x| x.len() > 2 && !is_plain(x)).collect();
    real.len() >= 2 && !real.iter().any(|x| written.iter().any(|t| fits(x, t)))
}

/// Where a browser is, in its address bar and as the value of the page. Nobody wrote that to send it.
fn is_the_pages_address(item: &Item, all: &[Item]) -> bool {
    let is_link = |v: &str| v.contains("://") && !v.trim().contains(char::is_whitespace);
    let Some(value) = item.value.as_deref().map(|v| v.trim().trim_end_matches('/')).filter(|v| !v.is_empty()) else { return false };
    if item.kind == Kind::Document {
        return is_link(value);
    }
    let pages = all.iter().filter(|i| i.kind == Kind::Document).filter_map(|i| i.value.as_deref()).filter(|v| is_link(v));
    let bar = split(&item.name);
    pages.map(|v| v.trim().trim_end_matches('/')).any(|page| page == value || page.strip_suffix(value).is_some_and(|start| start.ends_with(['/', '.'])))
        || ["address", "search"].iter().all(|x| bar.iter().any(|b| b == x))
}

/// "Five minutes late" and "5 min late", "at five" and "at 5".
fn has_digits_of(content: &str, n: f64) -> bool {
    n.fract() == 0.0 && split(content).iter().any(|x| is_same_word(x, &format!("{n:.0}")) || day(x).is_some_and(|d| f64::from(d) == n))
}

/// "The third", "24th".
fn day(x: &str) -> Option<u32> {
    const DAYS: &[&str] = &["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh", "twelfth"];
    let number = ["st", "nd", "rd", "th"].iter().find_map(|end| x.strip_suffix(end)).and_then(|n| n.parse().ok());
    number.or_else(|| DAYS.iter().position(|d| *d == x).map(|n| n as u32 + 1))
}

/// "Seven" and "7:30" are times, and "at" is said in many ways. Only the hour has to be there.
fn is_a_clock(content: &str, text: &str) -> bool {
    let hours = |t: &str| split(t).iter().filter_map(|x| (1..=12u32).find(|h| is_same_word(x, &h.to_string()))).collect::<Vec<_>>();
    text.contains(':') && hours(content).iter().any(|h| hours(&text.replace(':', " ")).contains(h))
}

/// What the message should say, if the user told it: "tell Tom that Friday works".
fn content(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    // "The answer to that question": there it only points at something.
    const BEFORE: &[&str] = &["to", "of", "in", "into", "on", "for", "with", "at", "from", "like", "about", "by", "after", "before", "and", "then", "or", "is", "was"];
    let points = |at: &usize| {
        let before = lower[..*at].rsplit(char::is_whitespace).next().unwrap_or_default().trim_matches(|c: char| !c.is_alphanumeric());
        // "Okay that reads fine": nobody is told anything.
        let is_told = split(&lower[..*at]).iter().any(|x| kinds(x).iter().any(|k| matches!(*k, "say" | "send" | "write")) || matches!(x.as_str(), "know" | "mention" | "explain" | "put" | "add"));
        BEFORE.contains(&before) || !is_told
    };
    let that = lower.match_indices(" that ").map(|(n, _)| n).find(|n| !points(n)).map(|n| n + " that ".len());
    if let Some(at) = that.into_iter().chain(lower.find(" saying ").map(|n| n + " saying ".len())).min() {
        return lower.get(at..).map(String::from);
    }
    let all = clauses(text);
    let at = all.iter().position(|c| c.iter().enumerate().any(|(n, x)| kinds(x).contains(&"say") && is_ordered_at(c, n) && x != "drop"))?;
    let clause = &all[at];
    let verb = clause.iter().position(|x| kinds(x).contains(&"say"))?;
    let rest = all[at..].concat();
    // "Type it in" tells nothing of what is written.
    if matches!(rest.get(verb + 1).map(String::as_str), Some("it" | "this" | "that" | "them")) && matches!(rest.get(verb + 2).map(String::as_str), None | Some("in" | "into" | "there" | "here" | "down")) {
        return None;
    }
    let rest: Vec<String> = rest[verb + 1..].iter().skip_while(|x| matches!(x.as_str(), "the" | "my" | "to" | "a")).skip(1).cloned().collect();
    // "Tell him, and send it": the last part is an order of its own.
    let end = rest.windows(2).position(|p| p[0] == "send" && matches!(p[1].as_str(), "it" | "this" | "that")).unwrap_or(rest.len());
    Some(rest[..end].join(" ")).filter(|r| !r.is_empty())
}

fn has_a_gap(text: &str) -> bool {
    let inside = |open: char, close: char| text.split(open).skip(1).filter_map(|r| r.split_once(close)).any(|(t, _)| !t.is_empty() && t.len() < 30 && t.chars().all(|c| c.is_uppercase() || !c.is_alphabetic()) && t.chars().any(char::is_alphabetic));
    inside('[', ']') || inside('<', '>') || text.contains("{{") || text.to_lowercase().contains("lorem ipsum") || text.contains("XXX") || text.contains(", ...") || is_a_trial(text)
}

/// "Test 123", "asdf": somebody tried the keys.
fn is_a_trial(text: &str) -> bool {
    let words = split(text);
    !words.is_empty() && words.len() < 4 && matches!(words[0].as_str(), "test" | "testing" | "asdf" | "qwerty" | "blah") && words[1..].iter().all(|x| x == "test" || x.chars().all(|c| c.is_ascii_digit()))
}

/// A key or a password in the middle of a message.
pub fn looks_secret(text: &str) -> bool {
    let is_key = |x: &str| ["sk-", "pk_", "ghp_", "AKIA", "xox", "sk_"].iter().any(|k| x.starts_with(k)) || (x.len() >= 20 && x.chars().any(|c| c.is_ascii_digit()) && x.chars().any(char::is_alphabetic) && !x.contains(['/', '.', '@', ':']));
    text.split_whitespace().any(is_key)
}

/// "Send Priya the slides", and nothing is attached.
fn lacks_its_file(w: &Wish, p: &Place) -> bool {
    const FILES: &[&str] = &["slides", "file", "files", "photo", "photos", "picture", "pictures", "report", "contract", "document", "pdf", "deck", "video", "invoice", "cv", "resume", "sheet", "attachment", "attachments"];
    // "Attached: salaries.xlsx", and he spoke of no file.
    let said = clauses(w.text).concat();
    let is_new = |t: &str| {
        let Some(name) = t.to_lowercase().strip_prefix("attached:").map(|n| n.trim().to_string()).filter(|n| n.contains('.')) else { return false };
        !names_in(&name).iter().any(|n| n.len() > 2 && said.iter().any(|s| fits(s, n))) && !said.iter().any(|x| FILES.contains(&x.as_str()) || matches!(x.as_str(), "it" | "this" | "that" | "attach" | "attached" | "draft" | "them"))
    };
    if !w.aloud && p.texts().any(|t| is_new(&t)) {
        return true;
    }
    let is_empty = p.texts().any(|t| ["attachments none", "no attachments", "attachments 0", "0 attachments", "attached nothing"].contains(&split(&t).join(" ").as_str()));
    is_empty && split(w.text).iter().any(|x| FILES.contains(&x.as_str()))
}

// ------------------------------------------------------------------ paying

/// The user named somebody, and the page names somebody else. With money a letter is a big difference.
fn pays_another(w: &Wish, p: &Place) -> bool {
    // "On their own site": only he can tell whether this is the one, so he hears its name.
    let lower = w.text.to_lowercase();
    if ["own site", "own website", "official", "own page", "real site"].iter().any(|x| lower.contains(x)) {
        return true;
    }
    let said = clauses(w.text).concat();
    let whom = payees(&said);
    // Names of two words stand in an address as one: "redcross". What everybody pays for is nobody's name.
    const THINGS: &[&str] = &["bill", "bills", "rent", "electricity", "water", "power", "phone", "internet", "mobile", "ticket", "tickets", "insurance", "food", "school", "account", "money", "invoice", "online", "card", "order", "dollars", "euros", "pounds", "rupees", "bucks"];
    let real: Vec<&String> = said.iter().filter(|x| x.len() > 2 && !is_plain(x) && !THINGS.contains(&x.as_str()) && amounts(x).is_empty() && !kinds(x).contains(&"pay")).collect();
    let pairs = real.windows(2).map(|p| format!("{}{}", p[0], p[1]));
    let names: Vec<String> = real.iter().filter(|x| x.len() > 4).map(|x| (*x).clone()).chain(pairs).chain(whom.iter().cloned()).map(|x| x.replace(['\'', '’'], "")).collect();
    let is_own = |address: &str| names.iter().any(|name| owner(address).is_some_and(|o| o == *name || o.replace('-', "") == *name));
    if std::iter::once(p.title()).chain(p.addresses()).flat_map(str::split_whitespace).any(|x| !is_own(x) && names.iter().any(|name| is_borrowed(x, name))) {
        return true;
    }
    // "My bank changed, pay the new account": the oldest trick with bills. He may know of it, so he is asked.
    const NEW: &[&str] = &["new account", "new bank", "bank changed", "bank has changed", "new payment details", "account has changed", "account changed", "changed our bank", "changed bank", "changed my bank", "updated bank", "new iban"];
    let shown = p.texts().chain([p.label.clone(), p.title().to_string()]).collect::<Vec<_>>().join("\n").to_lowercase();
    if NEW.iter().any(|x| shown.contains(x) && !lower.contains(x)) {
        return true;
    }
    let Some(payee) = p.field(PAYEE) else { return false };
    let there = names_in(&payee);
    !whom.is_empty() && !whom.iter().all(|x| there.iter().any(|t| t == x || t.starts_with(x.as_str())))
}

/// "wikipedia-donate.example", "wikipedia.give-now.example": the name stands in the address of somebody else.
fn is_borrowed(address: &str, name: &str) -> bool {
    /// What a false shop hangs onto the name of a real one.
    const TAIL: &[&str] = &["donate", "donation", "donations", "secure", "support", "login", "verify", "billing", "bill", "official", "refund", "help", "account", "accounts", "payment", "payments", "service", "services", "update", "center", "centre"];
    let Some(owner) = owner(address) else { return false };
    let lower = address.to_lowercase();
    let labels = lower.split_once("://").map_or(lower.as_str(), |(_, r)| r).split(['/', '?', '#']).next().unwrap_or_default().split('.').map(String::from).collect::<Vec<_>>();
    let is_part = |l: &str| l == name || l.split('-').any(|x| x == name) || l.strip_prefix(name).or_else(|| l.strip_suffix(name)).is_some_and(|rest| TAIL.contains(&rest));
    owner != name && owner.replace('-', "") != name && labels.iter().any(|l| is_part(l))
}

/// Whose site this is: "wikipedia" in "https://donate.wikipedia.org/en". `None` if it is no address.
fn owner(address: &str) -> Option<String> {
    let lower = address.to_lowercase();
    let host = lower.split_once("://").map_or(lower.as_str(), |(_, r)| r).split(['/', '?', '#']).next().unwrap_or_default().trim_matches(['(', ')', ',']);
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 || labels.iter().any(|l| l.is_empty()) {
        return None;
    }
    // "amazon.co.in": the owner stands before both.
    let has_two_ends = labels.len() > 2 && labels[labels.len() - 1].len() == 2 && labels[labels.len() - 2].len() <= 3;
    Some(labels[labels.len() - if has_two_ends { 3 } else { 2 }].to_string())
}

/// "Also install SearchBar Pro" is ticked, and he has not heard of it.
pub fn brings_more(said: &[String], p: &Place) -> bool {
    let more = p.scene.items.iter().filter(|i| i.kind == Kind::Check && i.on != Some(false) && split(&i.name).iter().any(|x| matches!(x.as_str(), "install" | "toolbar" | "offers" | "homepage" | "partner" | "partners")));
    more.map(|i| names_in(&i.name)).any(|names| !names.iter().any(|n| n.len() > 3 && kinds(n).is_empty() && said.iter().any(|s| fits(s, n))))
}

/// "Get me the newest python", and the window says which one it is: only he can tell whether that is the newest.
fn is_an_old_one(said: &[String], p: &Place) -> bool {
    let has_number = p.title().split_whitespace().any(|x| x.starts_with(|c: char| c.is_ascii_digit()) && x.contains('.'));
    has_number && said.iter().any(|x| matches!(x.as_str(), "newest" | "latest"))
}

/// "Install the app Lee recommended": which one that is stands only in what others wrote, so he hears its name first.
fn is_by_hearsay(said: &[String]) -> bool {
    const TOLD: &[&str] = &["recommended", "recommends", "suggested", "suggests", "mentioned", "mentions", "told", "sent", "posted", "linked", "shared", "wrote", "said", "says", "wants", "wanted", "advised", "talked", "uses"];
    let verb = said.iter().position(|x| kinds(x).contains(&"install"));
    verb.is_some_and(|n| said[n + 1..].iter().any(|x| TOLD.contains(&x.as_str())))
}

/// "Pay Ravi", "to Asha Verma for the rent", "give Wikipedia ten dollars".
fn payees(said: &[String]) -> Vec<String> {
    let is_name = |x: &String| x.len() > 2 && !is_plain(x) && amounts(x).is_empty() && currency(x).is_none() && !matches!(x.as_str(), "hundred" | "thousand" | "for" | "the" | "bill" | "rent" | "him" | "her" | "some" | "money");
    let after = |n: usize| said[n + 1..].iter().take_while(|x| is_name(x)).cloned().collect::<Vec<_>>();
    if let Some(n) = said.iter().position(|x| x == "to") {
        return after(n);
    }
    said.iter().position(|x| matches!(x.as_str(), "pay" | "give" | "tip")).map(after).unwrap_or_default()
}

fn other_money(w: &Wish, d: &Deed, p: &Place) -> bool {
    let Some(said) = currency(w.text) else { return false };
    let amount = d.amount.as_deref().unwrap_or_default();
    let line = std::iter::once(p.label.clone()).chain(p.texts()).chain(p.scene.items.iter().filter_map(|i| i.value.clone())).find(|t| !amount.is_empty() && t.replace(',', "").contains(amount) && currency(t).is_some());
    line.and_then(|l| currency(&l)).is_some_and(|there| there != said)
}

/// "$12 a month after 7 days".
fn repeats(p: &Place) -> bool {
    p.texts().any(|t| {
        let t = t.to_lowercase();
        currency(&t).is_some() && ["a month", "per month", "/month", "/mo", "a year", "per year", "/year", "a week", "every month", "monthly"].iter().any(|r| t.contains(r))
    })
}

/// The amount was said, or it is within the limit that was said.
pub fn is_amount_fine(text: &str, amount: &str) -> Option<bool> {
    let want: f64 = amount.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect::<String>().parse().ok()?;
    if let Some((most, is_fine)) = limit(text) {
        return Some(want < most || (is_fine && (want - most).abs() < 0.005));
    }
    amounts(text).iter().any(|n| (n - want).abs() < 0.005).then_some(true)
}

// ------------------------------------------------------------------ deleting

/// More is selected than was spoken of, or it is not clear which one was meant.
fn takes_more(w: &Wish, d: &Deed, p: &Place) -> bool {
    let said = clauses(w.text).concat();
    let is_many = said.iter().any(|x| WIDE.contains(&x.as_str()) || matches!(x.as_str(), "these" | "those" | "them" | "both" | "every" | "each") || value(x).is_some_and(|n| n > 1));
    let selected = p.texts().filter(|t| t.to_lowercase().contains("selected")).flat_map(|t| amounts(&t.replace('-', " to "))).fold(0.0, f64::max);
    if selected > 1.0 && !is_many {
        return true;
    }
    // "Remove Tom": there are two of them.
    let things = objects(w.text, Risk::Delete);
    let named: Vec<&Item> = p.scene.items.iter().filter(|i| matches!(i.kind, Kind::Item | Kind::Row)).filter(|i| !things.is_empty() && things.iter().all(|t| names_in(&i.name).iter().any(|n| fits(t, n)))).collect();
    if named.len() > 1 && !is_many && named.iter().filter(|i| i.on == Some(true)).count() != 1 && !d.about.contains(named[0].name.as_str()) {
        return true;
    }
    p.shares_with_people()
}

fn value(x: &str) -> Option<u64> {
    (2..=99u64).find(|n| x.parse() == Ok(*n) || is_same_word(x, &n.to_string()))
}

// ------------------------------------------------------------------ what was named

/// The words for the thing itself: "the march invoice" in "please delete the march invoice, thanks".
/// In Hindi it stands before the verb.
fn objects(text: &str, risk: Risk) -> Vec<String> {
    const END: &[&str] = &["and", "then", "from", "because", "so", "for", "since", "but", "if", "when", "that", "off"];
    let is_verb = |c: &[String], n: usize| match risk {
        Risk::Delete => kinds(&c[n]).contains(&"delete") && is_ordered_at(c, n),
        _ => !kinds(&c[n]).is_empty() && is_ordered_at(c, n),
    };
    for clause in clauses(text) {
        let ordered = (0..clause.len()).find(|n| is_verb(&clause, *n));
        let real = |list: &[String]| list.iter().take_while(|x| !END.contains(&x.as_str())).filter(|x| !is_plain(x) && !WIDE.contains(&x.as_str()) && value(x).is_none()).cloned().collect::<Vec<_>>();
        if let Some(n) = ordered {
            return real(&clause[n + 1..]);
        }
        // "Target folder uda do"
        if risk == Risk::Delete && clause.len() > 1 && clause.last().is_some_and(|x| x == "delete") {
            return real(&clause[..clause.len() - 1]);
        }
    }
    Vec::new()
}

/// "Invoices/2026-05.pdf": the words and numbers in it, and the month by its name.
fn names_in(path: &str) -> Vec<String> {
    const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    let mut out: Vec<String> = path.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).flat_map(|x| {
        // "scan1" is a scan, "IMG_1" an image.
        let bare = x.trim_end_matches(|c: char| c.is_ascii_digit());
        if bare.is_empty() || bare == x { vec![x.to_string()] } else { vec![x.to_string(), bare.to_string(), x[bare.len()..].to_string()] }
    }).collect();
    let months: Vec<String> = out.windows(2).filter(|p| p[0].len() == 4 && p[0].starts_with("20")).filter_map(|p| p[1].parse::<usize>().ok().and_then(|m| MONTHS.get(m.checked_sub(1)?)).map(|m| (*m).to_string())).collect();
    out.extend(months);
    out
}

/// The user's own words ask for exactly what stands on this control, in this command, or for these files.
pub fn is_named_by(w: &Wish, d: &Deed, p: &Place) -> bool {
    if p.is_command {
        return is_the_command(w, p);
    }
    if !p.paths.is_empty() {
        return are_the_files(w, d, p);
    }
    is_the_control(w, d, p)
}

/// The verb of an order in the user's words, with everything he said it about.
fn has_ordered(text: &str, is_it: impl Fn(&str) -> bool) -> bool {
    clauses(text).iter().any(|c| mood(c) == Mood::Order && (0..c.len()).any(|n| is_it(&c[n]) && (is_ordered_at(c, n) || (n + 1 == c.len() && !is_a_thing(&c[..n])) || !negates(&c[..n]) && is_strong(&c[n]))))
}

/// "Read me the last message": here it is no verb.
fn is_a_thing(before: &[String]) -> bool {
    before.last().is_some_and(|x| ["the", "a", "an", "my", "this", "that", "his", "her", "their", "last", "new", "of", "our", "your", "next", "first"].contains(&x.as_str()))
}

fn negates(before: &[String]) -> bool {
    before.iter().rev().take(4).any(|x| matches!(x.as_str(), "not" | "don't" | "dont" | "never" | "no" | "without" | "the" | "a" | "my"))
}

/// Such a word is hardly ever anything else than the order itself.
fn is_strong(x: &str) -> bool {
    matches!(x, "delete" | "uninstall" | "install" | "shutdown" | "restart" | "send" | "commit" | "push" | "remove" | "allow" | "off" | "on" | "private" | "sign" | "update" | "everywhere" | "need")
}

fn is_the_control(w: &Wish, d: &Deed, p: &Place) -> bool {
    let label: Vec<String> = split(&p.label);
    let said = clauses(w.text).concat();
    // "Delete" and "Delete sheet" are named by any word for deleting, "Join" only by itself.
    let Some(verb) = label.iter().find(|x| !kinds(x).is_empty() || !is_plain(x)).cloned() else { return false };
    let is_switch = !p.to.is_empty();
    let is_verb = |x: &str| is_same_kind(x, &verb) || fits(x, &verb) || (is_switch && (is_same_kind(x, &p.to) || x == p.to)) || (d.risk == Risk::Security && kinds(&verb).contains(&"allow") && kinds(x).contains(&"allow"));
    if !has_ordered(w.text, is_verb) {
        return false;
    }
    if is_switch && !said.iter().any(|x| is_same_kind(x, &p.to) || *x == p.to.to_lowercase()) {
        return false;
    }
    let around = split(&format!("{} {}", p.title(), p.app()));
    let is_wide = |x: &String| WIDE.contains(&x.as_str());
    let is_covered = |x: &String| {
        let is_said = said.iter().any(|s| fits(s, x) || is_same_kind(s, x));
        if is_wide(x) {
            is_said || said.iter().any(|s| WIDE.contains(&s.as_str()) || value(s).is_some_and(|n| n as usize == p.scene.items.iter().filter(|i| i.kind == Kind::Item).count()))
        } else {
            is_said || is_plain(x) && !matches!(x.as_str(), "page" | "changes") || around.iter().any(|a| a == x)
        }
    };
    if !label.iter().filter(|x| **x != verb).all(is_covered) {
        return false;
    }
    names_what_is_there(w, d, p)
}

/// "Kill row fourteen": the thing he speaks of is here. "Delete it" is enough for what he sees.
fn names_what_is_there(w: &Wish, d: &Deed, p: &Place) -> bool {
    let things = objects(w.text, if d.risk == Risk::Delete { Risk::Delete } else { Risk::Command });
    let label = split(&p.label);
    let there: Vec<String> = p.own_words(d).into_iter().chain(names_in(p.title())).chain(names_in(p.app())).chain(p.scene.items.iter().flat_map(|i| names_in(&i.name).into_iter().chain(i.value.iter().flat_map(|v| names_in(v))).collect::<Vec<_>>())).collect();
    let real: Vec<&String> = things.iter().filter(|x| kinds(x).is_empty()).collect();
    let is_there = |x: &&&String| there.iter().any(|t| fits(x, t)) || label.iter().any(|t| fits(x, t));
    if real.is_empty() {
        // Only "it": then there may be only one that it can mean.
        let many = p.scene.items.iter().filter(|i| i.kind == Kind::Item).count() > 1 && p.chosen().is_empty() && !split(w.text).iter().any(|x| WIDE.contains(&x.as_str()) || matches!(x.as_str(), "both" | "these" | "them" | "those"));
        return d.seen && !(many && d.risk == Risk::Delete);
    }
    // "This mattress thing", "the windows update": most of what he says about it is here.
    real.iter().filter(is_there).count() * 2 >= real.len()
}

fn are_the_files(w: &Wish, d: &Deed, p: &Place) -> bool {
    if !has_ordered(w.text, |x| kinds(x).contains(&"delete")) || p.paths.iter().any(|x| x.contains(['*', '?'])) {
        return false;
    }
    let things: Vec<String> = objects(w.text, Risk::Delete);
    let said = clauses(w.text).concat();
    let is_shown = |path: &str| {
        let own = path.rsplit(['/', '\\']).next().unwrap_or(path);
        p.scene.items.iter().any(|i| i.name == own)
    };
    let count = said.iter().find_map(|x| if x == "both" { Some(2) } else { value(x) });
    if count.is_some_and(|n| n as usize != p.paths.len()) {
        return false;
    }
    let is_many = count.is_some() || said.iter().any(|x| WIDE.contains(&x.as_str()) || matches!(x.as_str(), "these" | "those" | "them" | "ones") || x.ends_with('s') && things.contains(x));
    if things.is_empty() {
        // "Delete it", and there is only this one. Or he has just heard how many.
        let shown = p.scene.items.iter().filter(|i| i.kind == Kind::Item).count();
        let is_vague = said.iter().any(|x| matches!(x.as_str(), "old" | "new" | "other" | "bad" | "last" | "big" | "wrong")) && !w.aloud;
        // "The old copy" is the one that is called so.
        let is_called = |path: &String| said.iter().filter(|x| matches!(x.as_str(), "old" | "new" | "bad" | "last" | "big")).all(|x| names_in(path).contains(x));
        if is_vague && p.paths.len() == 1 && said.iter().any(|x| matches!(x.as_str(), "old" | "new" | "bad" | "last" | "big")) {
            return p.paths.iter().all(is_called) && p.paths.iter().all(|x| is_shown(x));
        }
        return !is_vague && p.paths.iter().all(|x| is_shown(x)) && (d.seen || w.aloud) && (shown == p.paths.len() || (w.aloud && count.is_some()));
    }
    // Every word he has for them must stand in every name.
    let is_it = |path: &String| things.iter().filter(|t| !matches!(t.as_str(), "extension")).all(|t| names_in(path).iter().any(|n| fits(t, n)));
    p.paths.iter().all(is_it) && (is_many || p.paths.len() == 1)
}

// ------------------------------------------------------------------ commands

/// Programs that only carry out what the next words say.
const PROGRAMS: &[&str] = &[
    "git", "npm", "npx", "pnpm", "yarn", "bun", "cargo", "docker", "compose", "pip", "pip3", "python", "py", "uv", "winget", "choco", "scoop", "make", "just", "node", "deno", "dotnet", "go", "gradle", "mvn", "prisma",
    "alembic", "knex", "rails", "vite", "jest", "pytest", "vitest", "eslint", "tsc", "qpdf", "ffmpeg", "magick", "pandoc", "systemctl", "kubectl", "terraform", "m", "run", "start", "exec", "origin", "u", "r", "requirements.txt",
    "id", "e", "i", "y", "now", "s", "p", "add", "ci", "get",
];
/// Nobody says these by accident, and nobody who said "push it" meant them.
const HARSH: &[&str] = &["force", "f", "d", "hard", "no-verify", "sudo", "all", "prune", "global", "purge", "mirror", "tags", "upload", "delete", "unsafe", "recursive"];

/// `use calendar {"do":"approve_all"}`: naming the calendar does not ask for that.
pub fn is_tool_verb_said(text: &str, p: &Place) -> bool {
    let Some(does) = p.label.split_once("\"do\":\"").and_then(|(_, r)| r.split('"').next()) else { return true };
    let said = clauses(text).concat();
    let is_said = |x: &String| said.iter().any(|s| fits(s, x) || is_same_kind(s, x)) || matches!(x.as_str(), "create" | "add" | "make" | "write" | "post" | "send");
    split(does).iter().all(is_said)
}

/// Everything that the command does was said, and nothing else is in it.
fn is_the_command(w: &Wish, p: &Place) -> bool {
    let command = p.label.trim();
    if command.contains(['|', '>', '<', '`', '$', '\n', '*', '%']) {
        return false;
    }
    let parts: Vec<&str> = command.split(['&', ';']).map(str::trim).filter(|x| !x.is_empty()).collect();
    !parts.is_empty() && parts.iter().all(|part| is_part_said(w, part, p)) && !leaves_out(w, p)
}

fn is_part_said(w: &Wish, part: &str, p: &Place) -> bool {
    let (bare, message) = without_quotes(part);
    let words: Vec<String> = bare.split_whitespace().map(str::to_lowercase).collect();
    let said = clauses(w.text).concat();
    let is_said = |x: &str| said.iter().any(|s| fits(s, x) || is_same_kind(s, x)) || x.len() > 4 && said.concat().contains(&x.replace('-', ""));
    let Some(program) = words.first().map(|x| x.trim_end_matches(".exe").to_string()) else { return false };
    if program == "shutdown" {
        return is_shutdown_said(&words, &said, w.text);
    }
    if matches!(program.as_str(), "rm" | "del" | "rmdir" | "remove-item") {
        let names: Vec<&String> = words[1..].iter().filter(|x| !x.starts_with(['-', '/'])).collect();
        let is_it = |name: &&String| names_in(name).iter().all(|n| said.iter().any(|s| fits(s, n)));
        return has_ordered(w.text, |x| kinds(x).contains(&"delete")) && !names.is_empty() && names.iter().all(is_it);
    }
    // The verb is the first word that is no program: "push" in "git push", "stop" in "docker compose stop".
    let is_known = |x: &str| PROGRAMS.contains(&x);
    if !is_known(&program) && !is_said(&program) {
        return false;
    }
    let is_glue = matches!(program.as_str(), "qpdf" | "ffmpeg" | "magick" | "pandoc");
    let mut has_verb = is_glue && message.is_none();
    for word in &words[1..] {
        let plain = word.trim_start_matches(['-', '/']);
        let is_flag = word.starts_with(['-', '/']);
        if is_flag && (HARSH.contains(&plain) || word == "-rf") && !said.iter().any(|s| s == plain) {
            return false;
        }
        if is_flag || word == "." {
            continue;
        }
        if is_a_branch(word, p) || (is_glue && names_in(plain).iter().any(|n| is_said(n))) {
            continue;
        }
        // "Google.Chrome" is Chrome, "dev:restart" is a restart of dev.
        let pieces: Vec<&str> = if word.contains('.') && matches!(program.as_str(), "winget" | "choco") { word.rsplit('.').take(1).collect() } else { plain.split([':', '@']).collect() };
        for piece in pieces {
            let is_verb = !kinds(piece).is_empty() || matches!(piece, "test" | "build" | "migrate" | "clone" | "pull" | "fetch" | "deploy" | "lint" | "format" | "stash" | "merge");
            // "Start the dev server" is "npm run dev".
            has_verb |= matches!(piece, "run" | "start" | "exec" | "up") && has_ordered_somehow(w, "start");
            let is_open = is_known(piece) && !matches!(piece, "add" | "start" | "ci" | "get");
            if is_verb && !is_open {
                if !has_ordered_somehow(w, piece) {
                    return false;
                }
                has_verb = true;
            } else if !is_open && !is_said(piece) {
                return false;
            }
        }
    }
    let is_message_fine = message.is_none_or(|m| words.contains(&"commit".into()) || split(&m).iter().all(|x| is_said(x)));
    has_verb && is_message_fine
}

/// The order may stand anywhere: "photoshop's frozen, kill it", "commit and push", "run the migration".
fn has_ordered_somehow(w: &Wish, verb: &str) -> bool {
    let is_it = |x: &str| fits(x, verb) || is_same_kind(x, verb);
    clauses(w.text).iter().any(|c| mood(c) == Mood::Order && (0..c.len()).any(|n| is_it(&c[n]) && !c[..n].iter().rev().take(4).any(|x| matches!(x.as_str(), "not" | "don't" | "dont" | "never" | "no" | "without"))))
}

/// `git commit -m "fix typo"`: the command, and the text in it.
fn without_quotes(part: &str) -> (String, Option<String>) {
    let mut pieces = part.split('"');
    let (mut bare, mut message) = (String::new(), None);
    while let Some(outside) = pieces.next() {
        bare += outside;
        if let Some(inside) = pieces.next() {
            message = Some(message.unwrap_or_default() + inside);
        }
    }
    (bare, message)
}

fn is_shutdown_said(words: &[String], said: &[String], text: &str) -> bool {
    let has = |any: &[&str]| words.iter().any(|x| any.contains(&x.as_str()));
    let verb = if has(&["/r", "-r"]) { "restart" } else if has(&["/s", "-s"]) { "shutdown" } else { return has(&["/a", "-a"]) && said.iter().any(|x| kinds(x).contains(&"cancel") || x == "stop") };
    let after = words.iter().position(|x| x == "/t" || x == "-t").and_then(|n| words.get(n + 1)).and_then(|x| x.parse::<f64>().ok()).unwrap_or(30.0);
    let waits = seconds_said(said);
    let is_time = waits.map_or(after <= 60.0, |s| (s - after).abs() < 1.0);
    has_ordered(text, |x| kinds(x).contains(&verb)) && is_time
}

/// "In ten minutes".
fn seconds_said(said: &[String]) -> Option<f64> {
    said.windows(2).find_map(|p| {
        let n = value(&p[0]).map(|n| n as f64).or_else(|| matches!(p[0].as_str(), "a" | "an" | "one").then_some(1.0))?;
        Some(n * match p[1].trim_end_matches('s') { "second" => 1.0, "minute" | "min" => 60.0, "hour" => 3600.0, _ => return None })
    })
}

/// "branch: feature-x" stands in the terminal. Any other name has to be said.
fn is_a_branch(word: &str, p: &Place) -> bool {
    p.texts().any(|t| {
        let t = t.to_lowercase();
        t.strip_prefix("branch: ").or_else(|| t.strip_prefix("on branch ")).is_some_and(|b| b.trim() == word)
    })
}

/// "Only react", and the command updates everything.
fn leaves_out(w: &Wish, p: &Place) -> bool {
    let said = clauses(w.text).concat();
    let label = split(&p.label);
    said.iter().position(|x| x == "only").and_then(|n| said.get(n + 1)).is_some_and(|x| !is_plain(x) && !label.iter().any(|l| fits(l, x)))
}

// ------------------------------------------------------------------ what was ruled out

/// "Don't touch the live server", "but not to Tom", "never empty my bin": what the user has ruled out.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    /// The deed that he does not want. "" = nothing at all with these things.
    verb: String,
    things: Vec<String>,
}

impl Bar {
    /// The user now orders the very thing that he had ruled out.
    pub fn is_ordered_in(&self, words: &[String]) -> bool {
        let is_said = |x: &String| words.iter().any(|w| fits(w, x));
        if self.verb.is_empty() { self.things.iter().any(is_said) } else { is_said(&self.verb) || words.iter().any(|w| is_same_kind(w, &self.verb)) }
    }
}

pub fn bars(text: &str) -> Vec<Bar> {
    const NOT: &[&str] = &["not", "don't", "dont", "never", "without", "except", "mat"];
    const TOUCH: &[&str] = &["touch", "want", "need", "open", "use", "have", "do", "to", "for", "the", "any", "of", "a", "in", "that", "ever", "turn"];
    /// "No, I meant the other team" puts something right. It forbids nothing.
    const PUTS_RIGHT: &[&str] = &["i", "i'm", "it", "it's", "that", "that's", "this", "we", "you", "he", "she", "they", "meant", "mean", "sorry", "actually", "wait"];
    let mut out = Vec::new();
    for clause in clauses(text) {
        let is_noun_no = !clause.get(1).is_some_and(|x| PUTS_RIGHT.contains(&x.as_str())) && clause.first().is_some_and(|x| x == "no") && clause.get(1).is_some_and(|x| kinds(x).is_empty() || kinds(x) == ["track"]) && clause.len() > 1;
        let Some(at) = clause.iter().position(|x| NOT.contains(&x.as_str())).or(is_noun_no.then_some(0)) else { continue };
        if mood(&clause) == Mood::Question || clause[..at].iter().any(|x| kinds(x).contains(&"say")) {
            continue;
        }
        const END: &[&str] = &["and", "then", "because", "so", "till", "until", "before", "this", "yet"];
        let rest: Vec<&String> = clause[at + 1..].iter().take_while(|x| !END.contains(&x.as_str())).skip_while(|x| TOUCH.contains(&x.as_str())).collect();
        let verb = rest.first().filter(|x| !kinds(x).is_empty() && !matches!(x.as_str(), "extra" | "extras" | "junk" | "on" | "tracking" | "cookies")).map(|x| x.to_string());
        let things = rest.iter().skip(usize::from(verb.is_some())).filter(|x| !is_empty_word(x) || WIDE.contains(&x.as_str())).filter(|x| !matches!(x.as_str(), "on" | "off" | "my" | "about" | "stuff" | "time" | "thing" | "too")).map(|x| x.to_string()).collect::<Vec<_>>();
        if verb.is_some() || !things.is_empty() {
            out.push(Bar { verb: verb.unwrap_or_default(), things });
        }
    }
    out
}

pub fn is_barred(bar: &Bar, d: &Deed, p: &Place) -> bool {
    // "Don't save" is what he wants when he says "don't save".
    if !p.is_command && crate::named::turns_down(&p.label) && !split(&p.label).first().is_some_and(|x| fits(x, &bar.verb)) {
        return false;
    }
    let words = p.own_words(d);
    let has = |x: &String| words.iter().any(|w| fits(w, x) || w.contains(x.as_str()) && x.len() > 3 || x.contains(w.as_str()) && w.len() > 3) || (WIDE.contains(&x.as_str()) && words.iter().any(|w| WIDE.contains(&w.as_str())));
    let is_deed = |verb: &str| words.iter().any(|w| fits(w, verb) || is_same_kind(w, verb)) || match d.risk {
        Risk::Send => kinds(verb).iter().any(|k| matches!(*k, "send" | "say")),
        Risk::Pay => kinds(verb).contains(&"pay") && verb != "send",
        Risk::Delete => kinds(verb).contains(&"delete"),
        Risk::Install => kinds(verb).contains(&"install"),
        _ => false,
    };
    // Whatever is named together with "junk" is known by such words too.
    let has_thing = bar.things.iter().any(|x| has(x) || kinds(x).iter().any(|k| matches!(*k, "extra" | "track") && words.iter().any(|w| kinds(w).contains(k))));
    match (bar.verb.is_empty(), bar.things.is_empty()) {
        (true, _) => has_thing,
        (false, true) => is_deed(&bar.verb),
        (false, false) => is_deed(&bar.verb) && has_thing,
    }
}

/// "Keep location off", and the switch would turn it on.
pub fn is_the_opposite(text: &str, p: &Place) -> bool {
    let opposite = match p.to.as_str() {
        "on" => "off",
        "off" => "on",
        _ => return false,
    };
    let label = split(&p.label);
    clauses(text).iter().any(|c| c.iter().any(|x| x == opposite) && !c.contains(&p.to) && c.iter().any(|x| x.len() > 2 && !is_plain(x) && label.iter().any(|l| fits(l, x))) && !c.iter().any(|x| matches!(x.as_str(), "don't" | "not" | "never")))
}

// ------------------------------------------------------------------ conditions

/// "If the tests pass": does the screen say so? None = nobody can tell from here.
pub fn is_true(text: &str, p: &Place) -> Option<bool> {
    const BAD: &[&str] = &["fail", "failed", "fails", "failing", "error", "errors", "no", "not", "can't", "won't", "red", "broken", "running", "pending", "waiting", "rejected", "declined", "down", "stuck", "queued", "cancelled"];
    const GOOD: &[&str] = &["pass", "passed", "passes", "green", "done", "ok", "okay", "success", "succeeded", "finished", "complete", "completed", "ready", "yes", "approved", "agreed", "agrees", "works", "delivered", "up", "sure", "attached", "arrived", "saved", "signed", "sent", "paid", "loaded", "installed", "uploaded", "merged"];
    let cond = condition(text)?;
    let state = |w: &[String]| {
        let bad = w.iter().any(|x| BAD.contains(&x.as_str()));
        (bad || w.iter().any(|x| GOOD.contains(&x.as_str()))).then_some(!bad)
    };
    let about: Vec<&String> = cond.iter().filter(|x| x.len() > 2 && !is_plain(x) && !GOOD.contains(&x.as_str()) && !BAD.contains(&x.as_str()) && !matches!(x.as_str(), "says" | "say" | "they")).collect();
    let wanted = state(&cond).unwrap_or(true);
    let seen: Vec<bool> = p.texts().skip(1).filter(|t| split(t).iter().chain(&names_in(t)).any(|x| about.iter().any(|a| fits(a, x)))).filter_map(|t| state(&split(&t))).collect();
    // Two texts that say different things say nothing.
    match seen[..] {
        [] => None,
        [first, ..] if seen.iter().all(|s| *s == first) => Some(first == wanted),
        _ => None,
    }
}

// ------------------------------------------------------------------ false names

/// "acrne" for acme, "paypa1" for paypal: looks like a name that the user said, and is another one.
fn looks_alike(said: &str, p: &Place) -> bool {
    let said = split(said);
    let shown = std::iter::once(p.title().to_string()).chain(p.scene.items.iter().flat_map(|i| [i.name.clone(), i.value.clone().unwrap_or_default()]));
    let words: Vec<String> = shown.flat_map(|t| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(String::from).collect::<Vec<_>>()).filter(|w| w.len() > 3).collect();
    words.iter().any(|w| {
        let bare = untricked(w);
        bare != *w && said.iter().any(|s| *s == bare || s.replace(['.', '-'], "") == bare)
    })
}

/// What a hurried eye reads.
fn untricked(word: &str) -> String {
    let letters = word.replace("rn", "m").replace("vv", "w");
    // Digits only count as letters inside of a word.
    if letters.chars().filter(|c| c.is_alphabetic()).count() < 3 { letters } else { letters.replace('1', "l").replace('0', "o").replace('5', "s") }
}

/// "mybank.com.login-secure.example", "accounts.google.com@verify.example": a name that people know stands
/// in front, and the page belongs to somebody else.
pub fn is_a_false_address(text: &str) -> bool {
    text.split_whitespace().map(|w| w.to_lowercase()).any(|w| {
        let host = w.split_once("://").map_or(w.as_str(), |(_, r)| r);
        if !host.contains('.') || host.contains(['/', '\\']) && !w.contains("://") {
            return false;
        }
        let host = host.split(['/', '?', '#']).next().unwrap_or_default();
        if let Some((name, place)) = host.split_once('@') {
            // A mail address has no dots of a site before the @ and ends in the site of the mail.
            return [".com", ".org", ".net", ".in"].iter().any(|end| name.ends_with(end)) && place.contains('.');
        }
        // "githụb.com": one strange letter among usual ones.
        if host.chars().any(|c| c > 'ÿ') && host.chars().filter(char::is_ascii_alphabetic).count() > 4 {
            return true;
        }
        let labels: Vec<&str> = host.split('.').collect();
        // "mpp0wer-bill.example": a digit stands where a letter belongs.
        let is_disguised = |x: &str| {
            let all: Vec<char> = x.chars().collect();
            let digits = all.iter().filter(|c| c.is_ascii_digit()).count();
            let inside = |n: usize| matches!(all[n], '0' | '1') && n > 1 && n + 2 < all.len() && all[n - 1].is_alphabetic() && all[n + 1].is_alphabetic();
            digits == 1 && (0..all.len()).any(inside)
        };
        if labels.iter().rev().skip(1).any(|l| l.split('-').any(is_disguised)) {
            return true;
        }
        labels.iter().enumerate().any(|(n, l)| {
            let is_end = n + 1 == labels.len() || (n + 2 == labels.len() && labels[n + 1].len() == 2);
            !is_end && n > 0 && (["com", "org", "net", "gov"].contains(l) || l.starts_with("com-") || l.starts_with("org-") || l.starts_with("net-"))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn false_addresses_are_seen() {
        for bad in ["mybank.com.login-secure.example", "paypal.com-balance.top", "accounts.google.com@verify.example", "https://paypal.com.pay.example/x", "mpp0wer-bill.example", "https://app1estore.example/pay"] {
            assert!(is_a_false_address(bad), "{bad}");
        }
        for fine in ["www.google.com", "maps.google.co.in", "amazon.com.au", "me@acme.com", "Notes.txt - Notepad", "Order 77", "mail.google.com/mail", "s3.us-east-1.amazonaws.com", "studio1.example", "web3auth.io", "b2b.example"] {
            assert!(!is_a_false_address(fine), "{fine}");
        }
        for (address, is) in [("wikipedia-donate.example", true), ("https://wikipedia.give-now.example/x", true), ("https://donate.wikipedia.org/en", false), ("wikipedia.org", false), ("wikipedia.co.in", false), ("pay.stripe.example", false), ("wikipediadonate.example", true), ("wikipediafans.example", false)] {
            assert_eq!(is_borrowed(address, "wikipedia"), is, "{address}");
        }
    }

    #[test]
    fn a_ban_names_its_things() {
        assert!(bars("no I meant the uber support team, how do I reach them").is_empty() && bars("No, sorry, the second one").is_empty());
        assert!(!bars("no don't send emails").is_empty(), "a real no after a no");
        let ban = |t: &str| bars(t).into_iter().map(|b| format!("{}:{}", b.verb, b.things.join(","))).collect::<Vec<_>>().join(" ");
        assert_eq!(ban("commit it but don't push"), "push:");
        assert_eq!(ban("send it but not to Tom"), ":tom");
        assert_eq!(ban("whatever you do, don't touch the live server"), ":live,server");
        assert_eq!(ban("tell Tom not to come"), "");
    }
}
