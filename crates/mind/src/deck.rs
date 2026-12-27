//! The tools `task`, `note`, `recall`, `helper` and `timer` for the model (MIND.md 10.5). `report` belongs to
//! the loop of the helpers. Nothing here calls a model or waits for one.

use async_trait::async_trait;
use glider_core::{CallResult, Deck, Scene, Stop, Tool};
use serde_json::{Value, json};

use crate::Keeper;
use crate::check::Check;
use crate::goal::{Goal, ItemState, Wake, named_as_finished};
use crate::inside::{Everything, Out, Time, write, write_plan, write_view};
use crate::log::Entry;
use crate::memory::{Kept, Propose, Source};
use crate::page::{Note, keep_note};
use crate::tasks::Kind;
use crate::tuning::cut;
use crate::{timer, when};

/// Most letters of an opened result. The rest is reached with `from` or `find`.
const PIECE: usize = 6_000;

pub struct MindDeck {
    pub keeper: Keeper,
}

const TASK: &str = "The plan of a longer job. Glider keeps it, reads the checks itself and shows you where you are. \
Input: {\"goal\":\"one sentence\",\"needs\":[\"program excel\",\"file D:\\\\a\"],\"done\":[check],\"parts\":[{\"do\":\"...\",\"check\":check,\"items\":\"folder D:\\\\a like *.pdf\" or [names],\"each\":\"check with {item}\",\"gives\":[\"value\"]}],\"unclear\":\"one question or empty\"}. \
Change it with {\"add\":{part}} {\"drop\":[numbers]} {\"items\":[names]}. Say {\"finished\":[\"item or part number\"]} for what has no check. \
Checks: file F exists|changed|has \"text\"; folder D has N files like \"*.pdf\"; rows in F = N; row \"text\" is in F; all items done; measure F WANT; command \"...\" says \"text\"; user says yes. \
Comes back: \"plan stored, 5 parts\", or what is wrong with a check, or \"kept: only the user can drop a check\".";

const NOTE: &str = "Keeps a value for later, because old messages disappear. Input: {\"name\":\"total of May\",\"is\":\"389.50\",\"source\":\"D:\\\\a.pdf page 2, or o7\"}. \
Or keeps something about the user for other days: {\"remember\":{\"about\":\"Priya\",\"what\":\"mail\",\"is\":\"p@example.com\"}}, only what the user said himself. \
Comes back: \"noted\", \"noted, but this is not in o7\", \"not stored: the user did not say this\", or \"asked the user\".";

const RECALL: &str = "Looks up what happened before. Input: {\"find\":\"words\"} for up to 5 one-line hits from earlier jobs, the user's cards and recipes; \
{\"find\":\"ruled out\"} for all ways that failed in this job, with the reason; \
{\"open\":\"o7\",\"from\":40,\"find\":\"word\"} for a long result or a hit, from that line or around that word. Comes back: the hits, the piece, or \"nothing found\".";

const HELPER: &str = "Gives one bounded piece of work to a helper that runs beside you, and costs extra. Only for looking through a lot, or for work that needs no screen. \
Input: {\"kind\":\"look\"|\"do\"|\"check\",\"order\":\"one sentence with everything it must know\",\"places\":[\"D:\\\\a\"],\"check\":\"what is true at the end\"}. look and check can only read. \
Comes back at once: a number. The report comes later by itself as a NOTE. Go on with your own work meanwhile.";

const TIMER: &str = "Does something later, or again and again, also when this chat is over. Input: {\"every\":\"5 minutes\"|\"monday\"|\"day\",\"at\":\"8:00\"|\"in 20 minutes\"|\"tomorrow 9:00\",\
\"when\":\"file D:\\\\a changes\"|\"program excel opens\"|\"task 4 ends\"|\"screen \\\"text\\\"\",\"do\":\"one sentence with everything it must know\"}. Give every or at or when, and always do. Comes back: the next time it runs.";

fn schema(fields: &[(&str, &str)]) -> Value {
    let all: serde_json::Map<String, Value> = fields.iter().map(|(name, kind)| ((*name).to_string(), if kind.is_empty() { json!({}) } else { json!({ "type": kind }) })).collect();
    json!({ "type": "object", "properties": all })
}

#[async_trait]
impl Deck for MindDeck {
    /// Always the same list in the same order, or every start would lose the provider's cache.
    fn tools(&self) -> Vec<Tool> {
        let tool = |name: &str, about: &str, fields: &[(&str, &str)]| Tool { name: name.into(), about: about.into(), schema: schema(fields) };
        vec![
            tool("task", TASK, &[("goal", "string"), ("needs", "array"), ("done", "array"), ("parts", "array"), ("unclear", "string"), ("add", ""), ("drop", ""), ("items", ""), ("finished", "array")]),
            tool("note", NOTE, &[("name", "string"), ("is", "string"), ("source", "string"), ("remember", "object")]),
            tool("recall", RECALL, &[("find", "string"), ("open", "string"), ("from", "integer")]),
            tool("helper", HELPER, &[("kind", "string"), ("order", "string"), ("places", "array"), ("check", "string")]),
            tool("timer", TIMER, &[("every", "string"), ("at", "string"), ("when", "string"), ("do", "string")]),
        ]
    }

    async fn call(&self, name: &str, input: Value, _stop: &Stop) -> CallResult {
        let answer = match name {
            "task" => self.keeper.with(|all, t, out| all.take_plan(&input, t, out)),
            "note" => self.keeper.with(|all, t, out| all.take_note(&input, t, out)),
            "recall" => self.keeper.with(|all, t, _| all.recall(&input, t)),
            "helper" => self.start(&input),
            "timer" => self.keeper.with(|all, t, out| all.take_timer(&input, t, out)),
            _ => Err(format!("There is no tool called {name}.")),
        };
        let failed = answer.is_err();
        CallResult { text: answer.unwrap_or_else(|why| why), failed, ..CallResult::default() }
    }
}

impl MindDeck {
    fn start(&self, input: &Value) -> Result<String, String> {
        let kind = match text(input, "kind") {
            "look" | "" => Kind::Look,
            "do" => Kind::Do,
            "check" => Kind::Check,
            other => return Err(format!("not started: there is no kind \"{}\". Use look, do or check", cut(other, 20))),
        };
        let order = text(input, "order");
        if order.is_empty() {
            return Err("not started: \"order\" is missing, one sentence with everything the helper must know".into());
        }
        let id = self.keeper.start_helper(kind, order, texts(&input["places"]), text(input, "check")).map_err(|why| format!("not started: {why}. Do it yourself"))?;
        Ok(format!("helper {id} started. Its report comes by itself."))
    }
}

fn text<'a>(input: &'a Value, field: &str) -> &'a str {
    input[field].as_str().unwrap_or_default().trim()
}

fn texts(value: &Value) -> Vec<String> {
    match value {
        Value::String(one) if !one.trim().is_empty() => vec![one.trim().to_string()],
        Value::Array(all) => all.iter().filter_map(Value::as_str).map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect(),
        _ => Vec::new(),
    }
}

impl Everything {
    // ------------------------------------------------------------ task

    fn take_plan(&mut self, input: &Value, t: &Time, out: &mut Out) -> Result<String, String> {
        if let Some(id) = self.current.filter(|id| self.tasks.get(id).is_some_and(crate::tasks::Task::is_live)) {
            out.is_changed = true;
            return self.plan(id, input, t);
        }
        // It came before the request it is for. It is read now, because the model has to hear what is wrong.
        let world = self.world.clone();
        let mut goal = Goal::new(0, 0, "", t.wall, self.prefs.dial(None));
        let answer = goal.plan(input, &|c| world.check(c, &Scene::default()))?;
        self.next.plan = Some(input.clone());
        Ok(answer)
    }

    /// Stores a plan or a change of it, makes the lists, and looks at what is said to be finished.
    pub fn plan(&mut self, id: u64, input: &Value, t: &Time) -> Result<String, String> {
        let world = self.world.clone();
        let task = self.tasks.get_mut(&id).ok_or("there is no job any more")?;
        let scene = task.seen.clone().unwrap_or_default();
        let look = |c: &Check| world.check(c, &scene);
        let before = task.goal.current().map(|p| p.n);
        let is_first = task.goal.parts.is_empty();
        let mut answer = task.goal.plan(input, &look)?;
        for (part, list) in task.goal.take_lists() {
            match list.names() {
                Ok(names) => {
                    for line in task.items.fill(part, &names) {
                        let _ = task.log.add_item(&line);
                    }
                    answer += &format!(" Part {part}: {} items.", task.items.counts(part).all);
                }
                Err(why) => answer += &format!(" The list of part {part} could not be read: {why}."),
            }
        }
        for name in named_as_finished(input) {
            answer += &finished(task, &name, &look);
        }
        // Checks that are true already, and items that are there, need no step.
        let mut over = Vec::new();
        while let Some((n, kind)) = task.goal.current().map(|p| (p.n, p.kind())) {
            let has_checks = task.goal.current().is_some_and(|p| !p.checks.is_empty() || p.each.is_some());
            if !has_checks || is_first || !task.goal.look_at_part(&task.items, &look).ended {
                break;
            }
            over.push((n, kind));
        }
        let now = task.goal.current().map(|p| p.n);
        task.had_plan_card = true;
        // A new plan is something new, but the same one again must not keep a circle alive.
        if is_first || now != before {
            task.moved();
        }
        write_plan(task, t);
        write_view(task);
        for (n, kind) in over {
            self.part_is_over(id, n, kind, t);
        }
        Ok(answer)
    }

    // ------------------------------------------------------------ note

    fn take_note(&mut self, input: &Value, t: &Time, out: &mut Out) -> Result<String, String> {
        let about = &input["remember"];
        if !about.is_null() {
            return self.take_fact(about, t, out);
        }
        let (name, is, source) = (text(input, "name"), value_of(&input["is"]), text(input, "source"));
        if name.is_empty() || is.is_empty() {
            return Err("not noted: give {\"name\":\"...\",\"is\":\"...\",\"source\":\"...\"}".into());
        }
        let task = self.current().ok_or("not noted: there is no job it belongs to")?;
        // A value that is said to come from a kept result can be looked up there at once.
        let kept = source.split(|c: char| !c.is_alphanumeric()).find_map(|word| Some((word, task.log.kept(word)?)));
        let stands = kept.as_ref().map(|(_, text)| crate::page::stands_in(&is, text));
        let note = Note {
            name: cut(name, 60),
            is: cut(&is, 300),
            source: cut(source, 120),
            // What code has found at its source is more than the word of a model.
            from: if stands == Some(true) { Source::Code } else { Source::Model },
            at: t.run,
            part: task.goal.current().map_or(0, |p| p.n),
        };
        write(task, Entry::note(&note, &t.at));
        keep_note(&mut task.notes, note);
        out.is_changed = true;
        Ok(match (kept, stands) {
            (Some((place, _)), Some(false)) => format!("noted, but this is not in {place}"),
            _ => "noted".into(),
        })
    }

    /// Something about the user, for other days. His own sentence has to prove it.
    fn take_fact(&mut self, fact: &Value, t: &Time, out: &mut Out) -> Result<String, String> {
        if self.is_private {
            return Err("not stored: this chat is private".into());
        }
        let (about, what, is) = (text(fact, "about"), text(fact, "what"), value_of(&fact["is"]));
        let kept = match fact.as_str() {
            Some(sentence) => self.memory.propose(Propose::Sentence(sentence), false, t.wall),
            None => {
                let on_screen = self.current().is_some_and(|task| wants_it_kept(&task.goal) && task.seen.as_ref().is_some_and(|s| is_on(s, &is)));
                self.memory.propose(Propose::Fact { about, what, is: &is }, on_screen, t.wall)
            }
        };
        self.tell_kept(&kept, t, out);
        match kept {
            Kept::Stored(_) | Kept::Replaced { .. } => Ok("noted".into()),
            Kept::AskFirst { .. } => Ok("asked the user".into()),
            Kept::NotYourWords => Err("not stored: the user did not say this".into()),
            Kept::Private(what) => Err(format!("not stored: it holds a {what}")),
            Kept::Off => Err("not stored: the user has switched the memory off".into()),
        }
    }

    // ------------------------------------------------------------ recall

    fn recall(&mut self, input: &Value, t: &Time) -> Result<String, String> {
        // Models forget the names of fields more often than what they want.
        let find = ["find", "query", "about", "what", "words"].into_iter().map(|f| text(input, f)).find(|f| !f.is_empty()).unwrap_or_default();
        let open = text(input, "open");
        if !open.is_empty() {
            let from = input["from"].as_u64().unwrap_or(1).max(1) as usize;
            return self.opened(open).map(|whole| piece(&whole, from, find)).ok_or(format!("there is no {} any more", cut(open, 20)));
        }
        if find.is_empty() {
            return Err("give {\"find\":\"words\"} or {\"open\":\"o7\"}".into());
        }
        if crate::fold::name(find) == "ruled out" {
            let all = self.newest().map(|task| [task.book.ruled_out(true), task.book.ruled_out(false)].concat()).unwrap_or_default();
            return Ok(if all.is_empty() { "nothing is ruled out".into() } else { all.join("\n") });
        }
        // What is paused is not read either.
        let hits = if self.prefs.remembers() && !self.is_private { self.index.find(find, t.wall, 5) } else { Vec::new() };
        let mut lines: Vec<String> = hits.iter().map(|hit| format!("{}: {}", hit.id, hit.line)).collect();
        for hit in &hits {
            self.index.used(&hit.id, true);
        }
        if let Some(task) = self.current() {
            let own = task.log.find(find, 5).into_iter().map(|e| format!("this job, {}: {}", when::read_stamp(&e.at).map(|at| when::clock(at, when::offset(at))).unwrap_or_default(), in_a_line(e)));
            lines.extend(own.take(5usize.saturating_sub(hits.len())));
        }
        Ok(if lines.is_empty() { "nothing found".into() } else { lines.into_iter().map(|l| cut(&l, 300)).collect::<Vec<_>>().join("\n") })
    }

    /// A kept result, a card, a recipe, or an earlier job.
    fn opened(&mut self, name: &str) -> Option<String> {
        if let Some(whole) = self.current().and_then(|task| task.log.kept(name)) {
            return Some(whole);
        }
        if let Some(line) = self.memory.line(name) {
            return Some(line);
        }
        if let Some(r) = self.recipes.all().iter().find(|r| r.id == name) {
            return Some(r.steps.iter().map(|s| format!("{}   expect {}", s.line, s.check)).collect::<Vec<_>>().join("\n"));
        }
        if let Some(app) = name.strip_prefix("guide ") {
            return crate::recipe::guide(&self.home, app);
        }
        let old = self.old.iter().find(|o| o.folder == name)?;
        Some(format!("{}\nstate: {:?}, {}\nasked for: {}\nwith: {}\n{}", old.title, old.state, old.at, old.words, old.apps, old.rest))
    }

    // ------------------------------------------------------------ timer

    fn take_timer(&mut self, input: &Value, t: &Time, out: &mut Out) -> Result<String, String> {
        let what = text(input, "do");
        if what.is_empty() {
            return Err("not set: \"do\" is missing, one sentence with everything that has to be known then".into());
        }
        let (wake, last) = match text(input, "when") {
            "" => timer::read_fields(text(input, "every"), text(input, "at"), t.wall).ok_or("not set: the time was not understood. Examples: every \"5 minutes\", every \"monday\" at \"9:00\", at \"in 20 minutes\"")?,
            when => (condition(when).ok_or("not set: write when as: file D:\\a changes | program excel opens | task 4 ends | screen \"text\"")?, t.wall),
        };
        let id = self.new_timer(what, wake.clone(), last, t, out);
        Ok(match crate::tasks::next_time(&wake, last) {
            Some(at) => format!("set, number {id}. It runs {}, the next time {} {}", timer::spoken(&wake, last, t.wall), when::day(at, when::offset(at)), when::clock(at, when::offset(at))),
            None => format!("set, number {id}. It runs {}", timer::spoken(&wake, last, t.wall)),
        })
    }
}

/// "file D:\a changes", "program excel opens", "task 4 ends", "screen \"Paid\""
fn condition(when: &str) -> Option<Wake> {
    let (first, rest) = when.trim().split_once(' ')?;
    let without = |ends: &[&str]| ends.iter().find_map(|end| rest.trim().strip_suffix(end)).unwrap_or(rest).trim().trim_matches('"').to_string();
    let wake = match first.to_lowercase().as_str() {
        "file" | "folder" => Wake::Changed(without(&[" changes", " is changed", " changed"]).into()),
        "program" | "app" => Wake::Opened(without(&[" opens", " is opened", " starts"])),
        "task" | "job" | "helper" => Wake::After(without(&[" ends", " is done", " is over"]).parse().ok()?),
        "screen" | "window" => {
            let line = glider_brain::lines::read_line(&format!("expect {}", rest.trim())).ok()?;
            let glider_brain::lines::Line::Expect { cond } = line else { return None };
            Wake::Screen(cond.to_string())
        }
        _ => return None,
    };
    Some(wake)
}

/// The model calls an item or a part finished. Code looks, and says what it found.
fn finished(task: &mut crate::tasks::Task, name: &str, look: &dyn Fn(&Check) -> crate::check::Found) -> String {
    let Some(n) = task.goal.current().map(|p| p.n) else { return String::new() };
    if let Some(item) = task.items.named(n, name).cloned() {
        let Some(new) = task.goal.look_at_item(&item, true, look) else { return format!(" {name}: still open.") };
        let word = match new.state {
            ItemState::Done => "done",
            ItemState::Said => "written down, no check has seen it",
            _ => "not there yet",
        };
        let line = task.items.set(new);
        let _ = task.log.add_item(&line);
        return format!(" {name}: {word}.");
    }
    let is_this = name.trim_start_matches(|c: char| !c.is_ascii_digit()).trim() == n.to_string() || crate::fold::name(name) == task.goal.current().map(|p| crate::fold::name(&p.what)).unwrap_or_default();
    if is_this && task.goal.say_part_is_finished() {
        task.part_done = true;
        return format!(" part {n} is finished, by your word.");
    }
    format!(" {}: its check decides, not your word.", cut(name, 40))
}

/// Numbers may come without quotes.
fn value_of(value: &Value) -> String {
    value.as_str().map_or_else(|| if value.is_null() { String::new() } else { value.to_string() }, |t| t.trim().to_string())
}

fn wants_it_kept(goal: &Goal) -> bool {
    goal.words().any(|w| w.to_lowercase().split(|c: char| !c.is_alphabetic()).any(|w| matches!(w, "remember" | "note" | "save" | "keep")))
}

fn is_on(scene: &Scene, value: &str) -> bool {
    !value.is_empty() && scene.items.iter().filter(|i| !i.password).any(|i| i.name.contains(value) || i.value.as_deref().is_some_and(|v| v.contains(value)))
}

fn in_a_line(e: &Entry) -> String {
    let verdict = e.verdict.map(|v| format!(" -> {v:?}").to_lowercase()).unwrap_or_default();
    [e.way.as_str(), e.text.as_str()].iter().filter(|t| !t.is_empty()).map(ToString::to_string).collect::<Vec<_>>().join(": ") + &verdict
}

/// Lines from a number on, or around the first place of a word behind it.
fn piece(whole: &str, from: usize, find: &str) -> String {
    let lines: Vec<&str> = whole.lines().collect();
    let mut start = (from - 1).min(lines.len());
    if !find.is_empty() {
        let small = find.to_lowercase();
        match lines.iter().skip(start).position(|l| l.to_lowercase().contains(&small)) {
            Some(at) => start = (start + at).saturating_sub(2),
            None => return format!("\"{find}\" does not stand there from line {from} on"),
        }
    }
    let mut out = String::new();
    let mut at = start;
    while at < lines.len() && out.len() < PIECE {
        out += &format!("{}: {}\n", at + 1, cut(lines[at], PIECE));
        at += 1;
    }
    if at < lines.len() {
        out += &format!("({} more lines, go on with \"from\":{})", lines.len() - at, at + 1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_card_is_short_and_says_what_comes_back() {
        for (name, card) in [("task", TASK), ("note", NOTE), ("recall", RECALL), ("helper", HELPER), ("timer", TIMER)] {
            assert!(card.len() <= 1_600 && card.contains("Comes back"), "{name}: {}", card.len());
        }
    }

    #[test]
    fn pieces_of_long_results() {
        let whole = (1..=1_000).map(|n| format!("row {n} {}", if n == 700 { "Priya" } else { "-----------------" })).collect::<Vec<_>>().join("\n");
        assert!(piece(&whole, 40, "").starts_with("40: row 40 ") && piece(&whole, 40, "").contains("go on with \"from\":"));
        assert!(piece(&whole, 1, "priya").starts_with("698: row 698"));
        assert!(piece(&whole, 800, "priya").contains("does not stand there"));
        assert_eq!(piece("one", 5, ""), "");
    }

    #[test]
    fn conditions_to_wait_for() {
        assert_eq!(condition(r"file D:\a b.txt changes"), Some(Wake::Changed(r"D:\a b.txt".into())));
        assert_eq!(condition("program Excel opens"), Some(Wake::Opened("Excel".into())));
        assert_eq!(condition("task 4 ends"), Some(Wake::After(4)));
        assert!(matches!(condition("screen \"Paid\""), Some(Wake::Screen(_))));
        assert_eq!(condition("sometime"), None);
    }
}
