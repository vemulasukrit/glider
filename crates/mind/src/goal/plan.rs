//! Reading what the model writes with the tool `task` (MIND.md 9.3 and 10.5). What can be read is stored, and
//! the rest is named, because a refused plan costs a whole turn.

use serde_json::Value;

use super::items::{List, check_of};
use super::{Done, Goal, Part, State, wishes};
use crate::attempt::{By, Need};
use crate::check::{Check, Found};
use crate::memory::Source;
use crate::tuning::cut;
use crate::words::quoted;

type LookAt<'a> = &'a dyn Fn(&Check) -> Found;

/// Most remarks in the answer to a plan.
const REMARKS: usize = 5;

/// Names of items, or numbers of parts, that the model calls finished: `use task {"finished":["INV-1"]}`.
/// The keeper asks `Goal::look_at_item` and `Goal::say_part_is_finished` what is true about it.
pub fn named_as_finished(input: &Value) -> Vec<String> {
    ["finished", "done_items"].iter().flat_map(|field| texts(&input[*field])).collect()
}

impl Goal {
    /// Input of the tool `task` (9.3): a first plan or a change. Ok = the text for the model, "plan stored,
    /// 5 parts". `look` reads a check before the work starts. Checks under "done" never disappear.
    /// Afterwards the keeper makes the lists of [`Goal::take_lists`].
    pub fn plan(&mut self, input: &Value, look: LookAt) -> Result<String, String> {
        // Some models send the object as a text.
        let parsed = input.as_str().and_then(|text| serde_json::from_str::<Value>(text).ok());
        let input = parsed.as_ref().unwrap_or(input);
        let has = |field: &str| !input[field].is_null();
        let is_first = self.parts.is_empty() && self.done.is_empty();
        let mut told = Vec::new();
        let mut known = has("finished");
        if ["goal", "done", "parts", "needs"].iter().any(|field| has(field)) {
            self.whole_plan(input, look, &mut told);
            known = true;
        }
        if has("add") {
            self.add(&input["add"], look, &mut told);
            known = true;
        }
        if has("drop") {
            self.drop_some(&input["drop"], &mut told);
            known = true;
        }
        if has("items") {
            self.set_items(input, &mut told);
            known = true;
        }
        if !known {
            return Err("not stored: write use task {\"goal\":\"...\",\"done\":[\"...\"],\"parts\":[{\"do\":\"...\",\"check\":\"...\"}]}".into());
        }
        if self.parts.is_empty() && self.done.is_empty() {
            told.insert(0, "not stored: no part and no check could be read".into());
            return Err(short_list("", &told, REMARKS));
        }
        self.settle_done(look);
        self.may_drop = false;
        self.count_wishes();
        if let Some(question) = input["unclear"].as_str().map(str::trim).filter(|q| !q.is_empty()) {
            told.insert(0, format!("you have a question that changes the result, ask it first: ask \"{}\"", cut(&question.replace('"', "'"), 160)));
        }
        let word = if is_first { "stored" } else { "changed" };
        let parts = self.parts.len();
        let head = format!("plan {word}, {parts} part{}.", if parts == 1 { "" } else { "s" });
        Ok(short_list(&head, &told, REMARKS))
    }

    /// A plan that was sent whole. Checks under "done" are only added. Parts that are over stay; the others make
    /// room for the new ones, and a part that is in both plans goes on where it was.
    fn whole_plan(&mut self, input: &Value, look: LookAt, told: &mut Vec<String>) {
        if let Some(goal) = input["goal"].as_str().map(str::trim).filter(|g| !g.is_empty()) {
            self.title = cut(goal, 60);
        }
        for text in texts(&input["needs"]) {
            match read_need(&text) {
                Some(need) if !self.needs.contains(&need) => self.needs.push(need),
                Some(_) => {}
                None => told.push(format!("the need {} was not understood", quoted(&text))),
            }
        }
        let wanted = texts(&input["done"]);
        for text in &wanted {
            self.add_done(text, look, told);
        }
        let Value::Array(parts) = &input["parts"] else { return };
        let (over, mut old): (Vec<Part>, Vec<Part>) = std::mem::take(&mut self.parts).into_iter().partition(|p| p.state.is_over());
        self.parts = over;
        for part in parts {
            let name = part_words(part).map(|words| crate::fold::name(&words));
            let same = old.iter().position(|p| Some(crate::fold::name(&p.what)) == name).map(|at| old.remove(at));
            // A part that was finished is not done again only because it stands in the new plan once more.
            if self.parts.iter().any(|p| p.state == State::Proven && Some(crate::fold::name(&p.what)) == name) {
                continue;
            }
            self.add_part(part, same, None, look, told);
        }
    }

    fn add_done(&mut self, text: &str, look: LookAt, told: &mut Vec<String>) {
        match read_check(text, look) {
            Ok(done) if self.done.iter().any(|d| d.check == done.check) => {}
            Ok(done) => {
                if done.before.is_yes() {
                    told.push(format!("{} is true already, so it proves nothing", done.check));
                }
                if self.done.iter().any(|d| d.check.contradicts(&done.check)) {
                    told.push(format!("{} contradicts another check", done.check));
                }
                self.done.push(done);
            }
            Err(why) => told.push(format!("not a check: {why}")),
        }
    }

    /// `after` = the number of the part it comes behind. None = at the end.
    fn add_part(&mut self, input: &Value, same: Option<Part>, after: Option<u32>, look: LookAt, told: &mut Vec<String>) {
        let Some(what) = part_words(input) else {
            told.push("a part without \"do\" was left out".into());
            return;
        };
        let mut part = same.unwrap_or_else(|| {
            self.numbers += 1;
            Part { n: self.numbers, what: String::new(), checks: Vec::new(), state: State::Running, calls: 0, each: None, gives: Vec::new() }
        });
        part.what = cut(&what, 200);
        for text in ["check", "checks", "done"].iter().flat_map(|field| texts(&input[*field])) {
            match read_check(&text, look) {
                Ok(done) if part.checks.iter().all(|d| d.check != done.check) => part.checks.push(done),
                Ok(_) => {}
                Err(why) => told.push(format!("part {}: {why}", part.n)),
            }
        }
        if let Some(each) = input["each"].as_str().map(str::trim).filter(|each| !each.is_empty()) {
            match check_of(each, "x") {
                Ok(_) if each.contains("{item}") => part.each = Some(each.to_string()),
                Ok(_) => told.push(format!("part {}: \"each\" needs {{item}} in it", part.n)),
                Err(why) => told.push(format!("part {}: {why}", part.n)),
            }
        }
        let gives = texts(&input["gives"]).into_iter().filter(|name| !name.trim().is_empty());
        part.gives = gives.map(|name| cut(name.trim(), 60)).collect();
        let list = read_list(&input["items"], part.n, told);
        if part.checks.is_empty() && part.each.is_none() {
            let how = if list.is_some() { "\"finished\":[names]" } else { "\"finished\":true" };
            told.push(format!("part {} has no check: when it is done, write use task {{{how}}}", part.n));
        }
        self.lists.extend(list.map(|list| (part.n, list)));
        let at = after.and_then(|n| self.parts.iter().position(|p| p.n == n)).map_or(self.parts.len(), |at| at + 1);
        self.parts.insert(at, part);
    }

    /// `{"add":{"do":...}}`, `{"add":{"done":["..."]}}`, `{"add":"file F exists"}`, or a list of these.
    fn add(&mut self, input: &Value, look: LookAt, told: &mut Vec<String>) {
        match input {
            Value::Array(all) => all.iter().for_each(|one| self.add(one, look, told)),
            Value::String(text) => self.add_done(text, look, told),
            Value::Object(_) if part_words(input).is_some() => {
                let after = input["after"].as_u64().and_then(|n| u32::try_from(n).ok());
                self.add_part(input, None, after, look, told);
            }
            Value::Object(_) => texts(&input["done"]).iter().for_each(|text| self.add_done(text, look, told)),
            _ => told.push("nothing to add was understood".into()),
        }
    }

    /// A part goes at once. A check under "done" goes only after the user has changed the wish, and then the
    /// user hears about it at the end.
    fn drop_some(&mut self, input: &Value, told: &mut Vec<String>) {
        if let Value::Array(all) = input {
            all.iter().for_each(|one| self.drop_some(one, told));
            return;
        }
        let number = input.as_u64().or_else(|| input["part"].as_u64()).and_then(|n| u32::try_from(n).ok());
        let text = [&input["do"], &input["done"], &input["check"], &input["part"], input].into_iter().find_map(Value::as_str).unwrap_or_default().trim();
        let number = number.or_else(|| text.trim_start_matches("part ").trim().parse().ok());
        let wanted = crate::fold::name(text);
        let part = self.parts.iter().position(|p| Some(p.n) == number || (!wanted.is_empty() && crate::fold::name(&p.what) == wanted));
        if let Some(at) = part {
            if self.parts[at].state.is_over() {
                told.push(format!("part {} is over and stays", self.parts[at].n));
            } else {
                self.parts.remove(at);
            }
            return;
        }
        let check = text.parse::<Check>().ok();
        let done = self.done.iter().position(|d| check.as_ref() == Some(&d.check) || d.check.to_string() == text);
        match done {
            Some(at) if self.may_drop => {
                let gone = self.done.remove(at);
                self.dropped.push(format!("{}, dropped after your change", wishes::for_the_ear(&gone.check)));
            }
            Some(at) => told.push(format!("kept: {}. Only the user can drop a check", self.done[at].check)),
            None => told.push(format!("there is no part or check {}", quoted(text))),
        }
    }

    /// `{"items":["a","b"],"part":3}`. Without a part it is the current one.
    fn set_items(&mut self, input: &Value, told: &mut Vec<String>) {
        let n = input["part"].as_u64().and_then(|n| u32::try_from(n).ok()).or_else(|| self.current().map(|p| p.n));
        let Some(n) = n.filter(|n| self.parts.iter().any(|p| p.n == *n)) else {
            told.push("there is no part for these items, send the plan first".into());
            return;
        };
        self.lists.extend(read_list(&input["items"], n, told).map(|list| (n, list)));
    }

    /// Every goal needs something that cannot be moved later. Without a check under "done" the last part has
    /// to stand for it, and lists always count.
    fn settle_done(&mut self, look: LookAt) {
        if self.done.is_empty() {
            self.done = self.parts.last().map(|p| p.checks.clone()).unwrap_or_default();
        }
        let has_list = !self.lists.is_empty() || self.parts.iter().any(|p| p.each.is_some());
        if has_list && self.done.iter().all(|d| d.check != Check::ItemsDone) {
            self.done.extend(read_check("all items done", look).map(|d| Done { by: Source::Code, ..d }));
        }
    }
}

/// The words of a part, whatever the model calls the field.
fn part_words(input: &Value) -> Option<String> {
    let words = ["do", "what", "part", "name"].iter().find_map(|field| input[*field].as_str()).or(input.as_str())?.trim();
    (!words.is_empty()).then(|| words.to_string())
}

/// One text, or a list of texts.
fn texts(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) if !text.trim().is_empty() => vec![text.trim().to_string()],
        Value::Array(all) => all.iter().flat_map(texts).collect(),
        Value::Number(n) => vec![n.to_string()],
        _ => Vec::new(),
    }
}

/// A check that comes from the model, read once before the work starts.
fn read_check(text: &str, look: LookAt) -> Result<Done, String> {
    let check: Check = text.parse()?;
    let before = match &check {
        Check::ItemsDone => Found::No("nothing is done yet".into()),
        Check::UserSays => Found::CannotTell("the user was not asked yet".into()),
        other => look(other),
    };
    Ok(Done { check, now: before.clone(), before, by: Source::Model })
}

fn read_list(value: &Value, part: u32, told: &mut Vec<String>) -> Option<List> {
    match value {
        Value::Null => None,
        Value::Array(_) => {
            let names = texts(value);
            (!names.is_empty()).then_some(List::Names(names))
        }
        Value::String(text) => List::read(text).map_err(|why| told.push(format!("part {part}: {why}"))).ok(),
        _ => {
            told.push(format!("part {part}: the items must be a list of names"));
            None
        }
    }
}

/// `program excel`, `file D:\x`, `site example.com`, `sign-in example.com`, `write D:\out`.
fn read_need(text: &str) -> Option<Need> {
    let (word, rest) = text.trim().split_once(char::is_whitespace).unwrap_or((text.trim(), ""));
    let rest = rest.trim().trim_matches('"');
    let host = |text: &str| crate::fold::host(text).unwrap_or_else(|| text.to_lowercase());
    Some(match (word.to_lowercase().trim_end_matches(':'), rest) {
        ("network" | "internet", rest) => Need::Network(if rest.is_empty() { String::new() } else { host(rest) }),
        (_, "") if crate::fold::is_path(word) => Need::There(crate::fold::path(word)),
        (_, "") => return None,
        ("program" | "app", name) => Need::Program(crate::fold::name(name)),
        ("file" | "folder", path) => Need::There(crate::fold::path(path)),
        ("site" | "page" | "host", site) => Need::Network(host(site)),
        ("sign-in" | "signin" | "login" | "account" | "signed", site) => Need::SignedIn(host(site.trim_start_matches("in to ").trim_start_matches("in "))),
        ("write" | "right", path) => Need::Right { what: crate::fold::path(path), by: By::Account },
        ("space", drive) => Need::Space(drive.split_whitespace().last()?.to_lowercase()),
        _ => return None,
    })
}

/// A head and at most so many remarks, with a count of what was left out.
pub(super) fn short_list(head: &str, all: &[String], most: usize) -> String {
    let mut out = head.to_string();
    for one in all.iter().take(most) {
        if !out.is_empty() {
            out.push('\n');
        }
        out += &format!("- {}", cut(one, 240));
    }
    if all.len() > most {
        out += &format!("\n- and {} more", all.len() - most);
    }
    out
}
