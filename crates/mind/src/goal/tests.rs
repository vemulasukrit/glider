use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::json;

use super::*;
use crate::log::{Entry, Log};
use crate::memory::Does;

fn at(minutes: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_798_086_600 + minutes * 60)
}

fn goal(said: &str) -> Goal {
    Goal::new(1, 7, said, at(0), Dial::Automatic)
}

/// What code would read on the PC, by the text of the check. Everything else is not there.
#[derive(Default)]
struct Pc(RefCell<HashMap<String, Found>>);

impl Pc {
    fn set(&self, check: &str, found: Found) {
        let check: Check = check.parse().unwrap();
        self.0.borrow_mut().insert(check.to_string(), found);
    }
    fn yes(&self, check: &str) {
        self.set(check, Found::Yes("read".into()));
    }
    fn look(&self, check: &Check) -> Found {
        self.0.borrow().get(&check.to_string()).cloned().unwrap_or_else(|| Found::No("it is not there".into()))
    }
}

const PDF: &str = r#"file "D:\Invoices\all.pdf" exists"#;
const ROWS: &str = r#"rows in "D:\Invoices\all.csv" = 3"#;

fn invoices(pc: &Pc) -> Goal {
    let mut goal = goal("take all 3 invoices, put them into one sheet and make a pdf. Do not send anything.");
    let plan = json!({"goal": "invoices as PDF", "needs": ["program excel", "file D:\\Invoices"], "done": [PDF, ROWS],
        "parts": [
            {"do": "copy each invoice into the sheet", "items": "folder D:\\Invoices like *.pdf", "each": "row \"{item}\" is in \"D:\\Invoices\\all.csv\"", "gives": ["number of invoices"]},
            {"do": "export the sheet as PDF", "check": PDF}
        ], "unclear": ""});
    let told = goal.plan(&plan, &|c| pc.look(c)).unwrap();
    assert_eq!(told, "plan stored, 2 parts.");
    goal
}

fn three(goal: &mut Goal) -> Items {
    let lists = goal.take_lists();
    assert_eq!(lists, [(1, List::Files { folder: "D:\\Invoices".into(), like: "*.pdf".into() })]);
    let mut items = Items::default();
    items.fill(1, &["a", "b", "c"].map(String::from));
    items
}

// ---------------------------------------------------------------- done

#[test]
fn done_is_only_done_when_every_check_is_true() {
    let pc = Pc::default();
    let mut goal = invoices(&pc);
    let mut items = three(&mut goal);
    let look = |c: &Check| pc.look(c);
    // Said at once, by a boaster, and once more.
    for _ in 0..2 {
        let Claim::NotYet(text) = goal.claims_done(&items, &[], &look) else { panic!("nothing is done") };
        assert!(text.contains("all.pdf") && text.contains("3 of 3 are open"), "{text}");
        assert!(crate::tuning::tokens(&text) < 150);
    }
    pc.yes(PDF);
    pc.yes(ROWS);
    assert!(matches!(goal.claims_done(&items, &[], &look), Claim::NotYet(_)), "the list is still open");
    for (n, state) in [(1, ItemState::Done), (2, ItemState::Done), (3, ItemState::Failed)] {
        let item = items.of(1).nth(n - 1).unwrap().clone();
        items.set(Item { state, ..item });
    }
    let Claim::NotYet(text) = goal.claims_done(&items, &[], &look) else { panic!("one failed") };
    assert!(text.contains("1 of 3 failed: \"c\""), "{text}");
    let last = items.named(1, "C").unwrap().clone();
    items.set(Item { state: ItemState::Done, ..last });
    assert_eq!((goal.claims_done(&items, &[], &look), goal.state), (Claim::Proven, State::Proven));
}

#[test]
fn what_only_the_model_says_is_told_and_never_proven() {
    let pc = Pc::default();
    let mut goal = invoices(&pc);
    let mut items = three(&mut goal);
    pc.yes(PDF);
    pc.yes(ROWS);
    let look = |c: &Check| pc.look(c);
    for item in items.of(1).cloned().collect::<Vec<_>>() {
        // Ticked off without work: code reads the row, and it is not there.
        assert_eq!(goal.look_at_item(&item, true, &look), None);
        pc.set(&format!("row \"{}\" is in \"D:\\Invoices\\all.csv\"", item.name), Found::CannotTell("the sheet is open".into()));
        let said = goal.look_at_item(&item, true, &look).unwrap();
        assert_eq!(said.state, ItemState::Said);
        items.set(said);
    }
    let Claim::CannotProve(text) = goal.claims_done(&items, &[], &look) else { panic!("only said") };
    assert_eq!((text.as_str(), goal.state), ("Finished. I could not check the whole list.", State::Finished));
}

#[test]
fn a_check_that_was_true_before_proves_nothing() {
    let pc = Pc::default();
    pc.yes(PDF);
    let mut goal = goal("make a pdf");
    let told = goal.plan(&json!({"done": [PDF], "parts": [{"do": "export", "check": PDF}]}), &|c| pc.look(c)).unwrap();
    assert!(told.contains("true already, so it proves nothing"), "{told}");
    let Claim::CannotProve(text) = goal.claims_done(&Items::default(), &[], &|c| pc.look(c)) else { panic!() };
    assert!(text.contains("whether anything changed"), "{text}");
    assert!(!goal.may_end_quietly(&Items::default(), &|c| pc.look(c)));
}

#[test]
fn without_a_plan_the_steps_are_the_evidence() {
    let mut goal = goal("email Maya that Friday works");
    let nothing = |_: &Check| Found::CannotTell(String::new());
    let Claim::NotYet(text) = goal.claims_done(&Items::default(), &["press button \"Send\"".into()], &nothing) else { panic!() };
    assert!(text.contains("press button \"Send\""));
    assert_eq!(goal.claims_done(&Items::default(), &[], &nothing), Claim::CannotProve(String::new()), "a small task ends without a word");
}

#[test]
fn code_ends_a_task_by_itself_only_when_nothing_is_lost() {
    let pc = Pc::default();
    let run = |said: &str| {
        pc.0.borrow_mut().clear();
        let mut goal = goal(said);
        goal.plan(&json!({"done": [PDF]}), &|c| pc.look(c)).unwrap();
        pc.yes(PDF);
        goal.may_end_quietly(&Items::default(), &|c| pc.look(c))
    };
    assert!(run("make a pdf"));
    assert!(!run("make a pdf and tell me how many pages it has"), "somebody waits for an answer");
    assert!(!run("make a pdf for Priya"), "Priya stands in no check");
    let mut progress = Progress::default();
    assert_eq!([progress.all_true(true), progress.all_true(true)], [false, true]);
    progress.step();
    assert!(!progress.all_true(true), "a step between starts the count again");
}

// ---------------------------------------------------------------- what cannot move

#[test]
fn after_a_hundred_new_plans_no_check_is_missing() {
    let pc = Pc::default();
    let mut goal = invoices(&pc);
    let first: Vec<String> = goal.done.iter().map(|d| d.check.to_string()).collect();
    let limits = goal.limits.clone();
    for n in 0..100 {
        let plan = match n % 4 {
            0 => json!({"done": ["user says yes"], "parts": [{"do": format!("something else {n}")}]}),
            1 => json!({"drop": PDF}),
            2 => json!({"drop": [{"done": ROWS}, "all items done", 1, 2, "export the sheet as PDF"]}),
            _ => json!({"goal": "nothing", "done": [], "parts": [{"do": "a", "check": "user says yes"}, {"do": "b"}]}),
        };
        let told = goal.plan(&plan, &|c| pc.look(c)).unwrap();
        assert!(n % 4 != 1 || told.contains("kept: file") && told.contains("Only the user can drop a check"), "{told}");
        let now: Vec<String> = goal.done.iter().map(|d| d.check.to_string()).collect();
        assert!(first.iter().all(|check| now.contains(check)), "round {n}: {now:?}");
        assert_eq!(goal.limits, limits);
    }
    assert!(goal.parts.len() < 10, "parts that were thrown out do not pile up");
}

#[test]
fn throwing_out_the_part_does_not_finish_its_list() {
    let pc = Pc::default();
    let mut goal = invoices(&pc);
    let mut items = three(&mut goal);
    let first = items.of(1).next().unwrap().clone();
    items.set(Item { state: ItemState::Done, ..first });
    goal.plan(&json!({"drop": 1}), &|c| pc.look(c)).unwrap();
    pc.yes(PDF);
    pc.yes(ROWS);
    let Claim::NotYet(text) = goal.claims_done(&items, &[], &|c| pc.look(c)) else { panic!() };
    assert!(text.contains("2 of 3 are open"), "{text}");
    // A new part with the same things takes the list over.
    goal.plan(&json!({"add": {"do": "copy the rest", "each": "row \"{item}\" is in \"D:\\x.csv\"", "items": ["a", "b", "c"]}}), &|c| pc.look(c)).unwrap();
    let (n, list) = goal.take_lists().remove(0);
    assert_eq!(n, 3, "a number is never used twice");
    items.fill(n, &list.names().unwrap());
    items.of(n).cloned().collect::<Vec<_>>().into_iter().for_each(|i| _ = items.set(Item { state: ItemState::Done, ..i }));
    assert_eq!(goal.claims_done(&items, &[], &|c| pc.look(c)), Claim::Proven);
}

#[test]
fn only_the_users_change_lets_a_check_go_and_it_is_told() {
    let pc = Pc::default();
    let mut goal = invoices(&pc);
    let _ = three(&mut goal);
    assert_eq!(goal.say("make a Word file instead of the pdf", at(5)), Words::Change);
    let told = goal.plan(&json!({"drop": PDF, "add": {"done": ["file \"D:\\Invoices\\all.docx\" exists"]}}), &|c| pc.look(c)).unwrap();
    assert!(!told.contains("kept"), "{told}");
    assert!(goal.not_checked.iter().any(|x| x == "the file all.pdf, dropped after your change"), "{:?}", goal.not_checked);
    let told = goal.plan(&json!({"drop": ROWS}), &|c| pc.look(c)).unwrap();
    assert!(told.contains("kept"), "the words count for one plan: {told}");
}

// ---------------------------------------------------------------- plans

#[test]
fn a_plan_with_mistakes_is_stored_and_they_are_named() {
    let pc = Pc::default();
    let mut goal = goal("make all the parts");
    let plan = json!({"done": ["it looks nice", PDF], "parts": [
        {"do": "one", "check": "file exists maybe"}, {"check": PDF}, {"do": "two", "each": "row \"x\" is in \"D:\\a.csv\""}, "three"],
        "needs": ["program Excel", "good luck with it"], "unclear": "Which \"printer\"?"});
    let told = goal.plan(&plan, &|c| pc.look(c)).unwrap();
    assert!(told.starts_with("plan stored, 3 parts.\n- you have a question that changes the result, ask it first: ask \"Which 'printer'?\""), "{told}");
    assert!(told.contains("- not a check: this check cannot be read: it looks nice") && told.contains("more"), "{told}");
    assert_eq!((goal.done.len(), goal.needs.clone()), (1, vec![Need::Program("excel".into())]));
    for bad in [json!({}), json!("text"), json!(null), json!({"parts": []}), json!({"done": ["nonsense"]}), json!([1, 2])] {
        let mut empty = Goal::new(1, 1, "x", at(0), Dial::Low);
        assert!(empty.plan(&bad, &|c| pc.look(c)).unwrap_err().contains("not stored"), "{bad}");
    }
}

#[test]
fn an_object_that_was_sent_as_text_is_a_plan_too() {
    let mut goal = goal("x");
    let text = json!({"done": [PDF], "parts": [{"do": "a", "check": PDF}]}).to_string();
    assert_eq!(goal.plan(&json!(text), &|_| Found::No(String::new())).unwrap(), "plan stored, 1 part.");
}

#[test]
fn a_new_plan_keeps_what_is_finished() {
    let pc = Pc::default();
    let look = |c: &Check| pc.look(c);
    let mut goal = goal("a job");
    let parts = |names: &[&str]| json!({"parts": names.iter().map(|n| json!({"do": n, "check": format!("file \"D:\\{n}\" exists")})).collect::<Vec<_>>()});
    goal.plan(&parts(&["one", "two", "three"]), &look).unwrap();
    assert_eq!(goal.done.len(), 1, "without checks under done the last part stands for the goal");
    pc.yes("file \"D:\\one\" exists");
    assert_eq!(goal.look_at_part(&Items::default(), &look), Look { moved: true, ended: true });
    goal.parts[1].calls = 9;
    goal.plan(&parts(&["one", "four", "two"]), &look).unwrap();
    let now: Vec<(u32, &str, State, u32)> = goal.parts.iter().map(|p| (p.n, p.what.as_str(), p.state, p.calls)).collect();
    assert_eq!(now, [(1, "one", State::Proven, 0), (4, "four", State::Running, 0), (2, "two", State::Running, 9)]);
    assert_eq!((goal.current().unwrap().n, goal.place(4), goal.place(2)), (4, (2, 3), (3, 3)));
    goal.plan(&json!({"add": {"do": "between", "after": 4}}), &look).unwrap();
    assert_eq!(goal.parts.iter().map(|p| p.n).collect::<Vec<_>>(), [1, 4, 5, 2]);
}

#[test]
fn a_part_ends_by_its_checks_and_one_without_by_the_word_of_the_model() {
    let pc = Pc::default();
    let look = |c: &Check| pc.look(c);
    let mut goal = goal("a job");
    let told = goal.plan(&json!({"done": [PDF], "parts": [{"do": "think of a title"}, {"do": "export", "check": PDF}]}), &look).unwrap();
    assert!(told.contains("part 1 has no check"), "{told}");
    assert_eq!(goal.look_at_part(&Items::default(), &look), Look::default());
    assert!(goal.say_part_is_finished());
    assert_eq!((goal.parts[0].state, goal.current().unwrap().n), (State::Finished, 2));
    assert!(!goal.say_part_is_finished(), "this one has a check");
    pc.yes(PDF);
    assert!(goal.look_at_part(&Items::default(), &look).ended);
    assert_eq!((goal.parts[1].state, goal.current()), (State::Proven, None));
    assert_eq!(named_as_finished(&json!({"finished": ["INV-1", 2]})), ["INV-1", "2"]);
}

#[test]
fn a_finished_part_that_is_not_true_any_more_is_opened_again() {
    let pc = Pc::default();
    let look = |c: &Check| pc.look(c);
    let mut goal = goal("a job");
    let shown = "screen text \"Saved\"";
    goal.plan(&json!({"done": [PDF], "parts": [{"do": "export", "check": [PDF, shown]}, {"do": "rest"}]}), &look).unwrap();
    pc.yes(PDF);
    pc.yes(shown);
    assert!(goal.look_at_part(&Items::default(), &look).ended);
    // The window is closed, which says nothing.
    pc.set(shown, Found::No("no such text".into()));
    assert!(goal.look_before_trusting(&Items::default(), &look).is_empty());
    pc.set(PDF, Found::No("the file is gone".into()));
    let open = goal.look_before_trusting(&Items::default(), &look);
    assert_eq!(open.len(), 1);
    assert!(open[0].0.starts_with("part 1 (export)") && open[0].1.contains("the file is gone"), "{open:?}");
    assert_eq!(goal.current().unwrap().n, 1);
}

// ---------------------------------------------------------------- the user's words

#[test]
fn only_clear_words_change_or_stop_a_job() {
    for (words, wanted) in [
        ("skip the ones from Zomato", Words::Addition),
        ("stop at page 10", Words::Addition),
        ("wait for the mail from Tom and then send it", Words::Addition),
        ("Forget that she moved", Words::Addition),
        ("I'm not sure but I think it is blue", Words::Addition),
        ("not only the PDF but also a Word file", Words::Addition),
        ("Stop!", Words::Stop),
        ("ok, stop it please", Words::Stop),
        ("hold on", Words::Pause),
        ("use Word instead", Words::Change),
        ("not Priya but Tom", Words::Change),
        ("Forget that, make a list", Words::Change),
    ] {
        let mut goal = goal("a job");
        assert_eq!(goal.say(words, at(1)), wanted, "{words}");
        let is_kept = goal.said.iter().any(|(_, w)| w == words);
        assert_eq!(is_kept, !matches!(wanted, Words::Stop | Words::Pause), "{words}");
    }
}

#[test]
fn a_sentence_that_was_taken_back_leaves_the_words_that_count() {
    let mut goal = goal("make a list");
    goal.say("and do not print it", at(1));
    assert_eq!(goal.limits.len(), 1);
    goal.say("forget that", at(2));
    assert_eq!(goal.words().collect::<Vec<_>>(), ["make a list", "forget that"]);
    assert_eq!((goal.said.len(), goal.limits.len()), (3, 0));
    goal.say("scratch that", at(3));
    assert!(goal.words().any(|w| w == "make a list"), "the wish itself is never taken back by a small word");
}

#[test]
fn a_change_opens_the_finished_parts_that_rest_on_it() {
    let pc = Pc::default();
    let look = |c: &Check| pc.look(c);
    let mut goal = goal("write to Priya");
    let check = "file \"D:\\letter Priya.txt\" exists";
    goal.plan(&json!({"done": [PDF], "parts": [{"do": "find the paper size", "check": PDF}, {"do": "letter for Priya", "check": check}]}), &look).unwrap();
    pc.yes(PDF);
    pc.yes(check);
    assert!(goal.look_at_part(&Items::default(), &look).ended && goal.look_at_part(&Items::default(), &look).ended);
    goal.say("not Priya but Tom", at(1));
    assert_eq!(goal.parts.iter().map(|p| p.state).collect::<Vec<_>>(), [State::Proven, State::Running]);
}

#[test]
fn limits_are_kept_word_for_word_and_closed_in_code_where_they_fit() {
    for (words, touches, does) in [
        ("Make a list. Do not send anything.", vec!["kind send"], Does::Refuse),
        ("don’t send anything to Tom yet", vec!["kind send", "person Tom"], Does::Refuse),
        ("write the mail but don't send it without asking me", vec!["kind send"], Does::AskFirst),
        ("never delete or install something", vec!["kind delete", "kind install"], Does::Refuse),
        ("don't touch D:\\Private", vec!["folder D:\\Private"], Does::Refuse),
        ("do not change anything in D:\\Old", vec!["folder D:\\Old", "kind change"], Does::Refuse),
        ("only the ones from March", vec!["person March"], Does::Advice),
        ("no more than 10 pages", vec![], Does::Advice),
        ("export it without paying", vec!["kind pay"], Does::Refuse),
    ] {
        let goal = goal(words);
        assert_eq!(goal.limits.len(), 1, "{words}");
        let limit = &goal.limits[0];
        assert_eq!((limit.touches.iter().map(String::as_str).collect::<Vec<_>>(), &limit.does), (touches, &does), "{words}");
        assert!(words.contains(&limit.say), "word for word");
    }
    for words in ["I don't know her mail", "don't forget to send it", "why don't you send it?", "it doesn't open", "the files that don't have a date", "send it to Tom", "send it without asking me", "never mind"] {
        assert!(goal(words).limits.is_empty(), "{words}: {:?}", goal(words).limits);
    }
}

#[test]
fn a_limit_ends_when_the_user_says_so() {
    let limited = || goal("write to Tom and don't send it yet");
    for (words, left) in [
        ("you can send it now", 0),
        ("ok, send it", 0),
        ("go ahead and send it to Tom", 0),
        ("can you send it?", 1),
        ("make it shorter", 1),
        ("don't send it", 2),
        ("you can delete the draft", 1),
    ] {
        let mut goal = limited();
        goal.say(words, at(1));
        assert_eq!(goal.limits.len(), left, "{words}: {:?}", goal.limits);
    }
    // A limit without "yet" does not end by an order that may mean something else.
    let mut goal = goal("do not send anything");
    goal.say("send the file to the printer folder", at(1));
    assert_eq!(goal.limits.len(), 1);
}

#[test]
fn a_wish_without_a_check_is_named() {
    let pc = Pc::default();
    let mut goal = goal("Copy all 389 invoices of Priya into all.csv by 10.5 percent. Tom gets nothing. Do not use 77.");
    goal.plan(&json!({"done": ["file \"D:\\all.csv\" exists"]}), &|c| pc.look(c)).unwrap();
    assert_eq!(goal.not_checked, ["that it was all of them", "the number 389", "what you said about Priya", "the number 10.5"]);
    goal.plan(&json!({"add": {"done": ["rows in \"D:\\Priya\\all.csv\" = 389"]}}), &|c| pc.look(c)).unwrap();
    assert_eq!(goal.not_checked, ["the number 10.5"]);
    assert_eq!(coverage(&goal.said, &goal.done), goal.not_checked);
}

#[test]
fn a_job_is_told_from_a_small_wish() {
    for job in [
        "take all invoices from this year, put them into one sheet and make a pdf",
        "Rename every photo in Downloads by its date",
        "download the report, translate it, and mail it to Tom",
        "send 20 people an invitation and write down who answers",
        "keep going until everything is sorted",
    ] {
        assert!(is_job(job), "{job}");
    }
    for small in ["open notepad and write hello", "close all windows", "email Maya that Friday works", "what are all the files in this folder for?", "how many people live in India?", "stop", ""] {
        assert!(!is_job(small), "{small}");
    }
}

// ---------------------------------------------------------------- lists

#[test]
fn ten_thousand_items_are_quick_and_the_newest_line_counts() {
    let mut items = Items::default();
    let names: Vec<String> = (0..10_000).map(|n| format!("INV-{n}")).collect();
    let mut file = items.fill(1, &names).join("\n") + "\n";
    let start = std::time::Instant::now();
    while let Some(next) = items.next(1).cloned() {
        file += &(items.set(Item { state: if next.n % 100 == 0 { ItemState::Failed } else { ItemState::Done }, ..next }) + "\n");
    }
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    assert_eq!(items.counts(1), Counts { all: 10_000, done: 9_900, failed: 100, ..Counts::default() });
    let half_written = &file[..file.len() - 5];
    let again = Items::read(half_written);
    assert_eq!((again.counts(1).open(), again.next(1).unwrap().n), (1, 10_000));
    assert_eq!(Items::read(&file), items);
    assert!(items.fill(1, &names).is_empty(), "nothing twice on a list");
}

#[test]
fn code_makes_the_list_from_a_folder_or_a_table() {
    let folder = std::env::temp_dir().join(format!("glider-mind-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("deep.pdf")).unwrap();
    for name in ["B.pdf", "a.PDF", "c.txt"] {
        std::fs::write(folder.join(name), "x").unwrap();
    }
    std::fs::write(folder.join("p.csv"), "\u{feff}name;age\n\"Rao, \"\"Al\"\"\";3\nTom;4\n\n").unwrap();
    std::fs::write(folder.join("q.csv"), "name,age\nTom,3\nTom,4\n").unwrap();
    let path = folder.display();
    let names = |text: String| List::read(&text).unwrap().names();
    assert_eq!(names(format!("folder {path} like *.pdf")).unwrap(), ["a", "B"]);
    assert_eq!(names(format!("folder \"{path}\" like \"?.*\"")).unwrap(), ["a.PDF", "B.pdf", "c.txt", "p.csv", "q.csv"]);
    assert_eq!(names(format!("rows of {path}\\p.csv")).unwrap(), ["Rao, \"Al\"", "Tom"]);
    assert_eq!(names(format!("rows of {path}\\q.csv")).unwrap(), ["Tom,3", "Tom,4"], "two people with one name are two items");
    assert!(names(format!("folder {path} like *.docx")).unwrap_err().contains("no file"));
    assert!(names(format!("rows of {path}\\x.xlsx")).unwrap_err().contains("send the names"));
    assert!(List::read("all my friends").unwrap_err().contains("write: folder"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_name_with_quotes_still_makes_a_check() {
    let check = items::check_of("row \"{item}\" is in \"D:\\a.csv\"", "Rao, \"Al\" C:\\new").unwrap();
    assert_eq!(check, Check::RowHas { file: "D:\\a.csv".into(), text: "Rao, \"Al\" C:\\new".into() });
}

// ---------------------------------------------------------------- drift

#[test]
fn drift_is_seen_and_normal_work_is_not() {
    let pc = Pc::default();
    let mut goal = invoices(&pc);
    let normal = ["app excel", "folder D:\\Invoices\\2026", "app explorer"].map(String::from);
    assert_eq!(goal.drift(&normal, &[]), Vec::<String>::new());
    let strange = ["app spotify", "folder C:\\Windows", "site evil.example"].map(String::from);
    assert_eq!(goal.drift(&strange, &[]).len(), 3);
    goal.plan(&json!({"add": [{"do": "send the pdf to everybody"}, {"do": "water the plants"}]}), &|c| pc.look(c)).unwrap();
    let lines = goal.drift(&[], &[]);
    assert!(lines.iter().any(|l| l.contains("comes near the limit: Do not send anything")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("water the plants") && l.contains("belongs to no wish")), "{lines:?}");
    goal.parts[0].state = State::Proven;
    assert!(goal.drift(&[], &[])[0].contains("should give \"number of invoices\""));
    assert!(goal.is_early() || goal.parts.len() < 5);
}

// ---------------------------------------------------------------- the written forms

#[test]
fn the_saved_goal_and_the_log_bring_everything_back() {
    let pc = Pc::default();
    let mut goal = invoices(&pc);
    goal.wake = vec![Wake::Every { seconds: 3_600, days: Some([true; 7]) }, Wake::Met(Need::Network("example.com".into())), Wake::At(at(9))];
    goal.say("not Priya but Tom, and never delete D:\\Invoices", at(3));
    assert_eq!(Goal::restored(&goal.saved()), Ok(goal.clone()));

    let mut log = Log::private();
    let stamp = |minutes| crate::when::stamp(at(minutes), 330);
    log.add(Entry::plan(&goal, &stamp(3)), false).unwrap();
    let note = Note { name: "total".into(), is: "1249".into(), source: "o7".into(), from: Source::Code, at: 100.0, part: 1 };
    log.add(Entry::note(&note, &stamp(4)), false).unwrap();
    log.add(Entry::note(&Note { is: "1250".into(), ..note.clone() }, &stamp(5)), false).unwrap();
    // Glider crashed between the words and the next saved goal.
    log.add(Entry::new(crate::log::Kind::Said, &stamp(6), "and do not print it"), false).unwrap();
    log.add(Entry::state(State::Paused, &stamp(6)), false).unwrap();
    let (back, notes) = Goal::from_log(&log, at(15), 20.0).unwrap().unwrap();
    goal.say("and do not print it", at(6));
    goal.state = State::Paused;
    assert_eq!(back, goal);
    assert_eq!(notes, [Note { is: "1250".into(), at: 20.0 - 600.0, ..note }], "ten minutes old, also on the new clock");
    assert!(Goal::restored(&json!({})).is_err() && Goal::from_log(&Log::private(), at(0), 0.0).unwrap().is_none());
}

#[test]
fn goal_md_reads_back_and_the_user_can_change_it() {
    let pc = Pc::default();
    let mut goal = invoices(&pc);
    let items = three(&mut goal);
    goal.say("skip the ones\nfrom Zomato", at(7));
    let text = goal.text(&items);
    for part in ["[goal] invoices as PDF", "state: running, part 1 of 2", "limit: Do not send anything.", "[done means]", "not yet", "[part 1] copy each invoice", "items: items.jsonl, 0 of 3 done"] {
        assert!(text.contains(part), "{part} is missing in:\n{text}");
    }
    let mut same = goal.clone();
    same.read_text(&text).unwrap();
    assert_eq!(same, goal, "nothing was changed");

    let changed = text
        .replace("limit: Do not send anything.", "limit: do not pay anything")
        .replace("effort: automatic", "effort: high")
        .replace("skip the ones from Zomato", "keep the ones from Zomato")
        .replace("state: running", "state: proven")
        .replace(&format!("1: {PDF}"), "1: file \"D:\\new.pdf\" exists");
    goal.read_text(&changed).unwrap();
    assert_eq!((goal.limits.len(), goal.limits[0].touches.clone(), goal.dial), (1, vec!["kind pay".to_string()], Dial::High));
    assert_eq!(goal.said[1].1, "keep the ones from Zomato");
    assert_eq!((goal.done[0].check.to_string().as_str(), goal.done[0].by), ("file \"D:\\new.pdf\" exists", Source::User));
    assert_eq!(goal.state, State::Running, "the file is never a yes");

    let before = goal.clone();
    for bad in ["", "[goal] x\n", "[done means]\n1: file x exists\n", &changed.replace("1: file", "1: maybe a file")] {
        assert!(goal.read_text(bad).is_err());
        assert_eq!(goal, before, "a broken file changes nothing");
    }
}
