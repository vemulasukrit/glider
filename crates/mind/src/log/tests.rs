use super::*;
use crate::attempt::Prints;

/// A folder of its own under the temp folder, deleted at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("glider-mind-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
    fn text(&self, file: &str) -> String {
        std::fs::read_to_string(self.0.join(file)).unwrap_or_default()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const AT: &str = "2026-12-24T10:14:03.120+05:30";

fn a_try(way: &str, class: Class) -> Try {
    Try {
        goal: 1,
        part: 2,
        round: 0,
        item: None,
        aim: format!("aim of {way}"),
        part_aim: String::new(),
        app: "outlook".into(),
        version: Some("16.0".into()),
        site: String::new(),
        route: Route::Control,
        way: way.into(),
        object: String::new(),
        class,
        risk: None,
        about: String::new(),
        needs: Vec::new(),
        before: Prints { spot: 1, form: 2, place: 0x7c1f, ..Prints::default() },
        exact: crate::attempt::Exact::default(),
    }
}

fn seen(step: u64, way: &str, class: Class, verdict: Verdict) -> Entry {
    let a = Attempt { step, what: a_try(way, class), after: Prints::default(), verdict, need: Need::NotKnown, sure: Sure::Seen(1), off: None, error: String::new(), at: 0.0, ms: 640 };
    Entry::seen(&a, AT)
}

fn mark(who: &str) -> String {
    send_mark(1, 0, None, Risk::Send, who)
}

// ---------------------------------------------------------------- never twice

/// What a small job does: the words of the step, its class, and the receiver of a send.
const JOB: [(&str, Class, &str); 5] = [
    ("press button \"Export\"", Class::Plain, ""),
    ("press button \"Send\" to Maya", Class::Once, "maya@example.com"),
    ("use shell backup", Class::Lasting, ""),
    ("press button \"Send\" to Tom", Class::Once, "tom@example.com"),
    ("press button \"Close\"", Class::Lasting, ""),
];

/// A PC with a log on its disk, and a list of everything that really happened, each with the length the log
/// had at that moment.
#[derive(Clone, Default)]
struct Pretend {
    disk: Vec<u8>,
    happened: Vec<(usize, usize)>,
    asked: usize,
}

impl Pretend {
    fn count(&self, job: usize) -> usize {
        self.happened.iter().filter(|(_, j)| *j == job).count()
    }

    fn add(&mut self, story: &mut Story, mut e: Entry) {
        e.n = story.last_n + 1;
        self.disk.extend(write_line(&mut e).unwrap().into_bytes());
        self.disk.push(b'\n');
        story.take(e);
    }

    /// Does the job from where the log says it is. `can_look` = the PC can tell whether a step happened.
    fn run(&mut self, can_look: bool) {
        let lines = read_lines(&self.disk);
        self.disk.truncate(lines.end);
        if lines.open {
            self.disk.push(b'\n');
        }
        let mut story = Story::default();
        lines.good.into_iter().for_each(|e| story.take(e));
        for (job, (way, class, to)) in JOB.into_iter().enumerate() {
            let done = story.newest.iter().any(|e| e.way == way && e.verdict == Some(Verdict::Worked));
            let mark = if to.is_empty() { String::new() } else { mark(to) };
            if done {
                continue;
            }
            let open = story.unclear.values().find(|e| e.way == way).map(|e| e.step);
            if let Some(step) = open {
                if !can_look && class != Class::Plain {
                    self.asked += 1;
                    continue;
                }
                let verdict = if self.count(job) > 0 { Verdict::Worked } else { Verdict::Failed };
                self.add(&mut story, seen(step, way, class, verdict));
                if verdict == Verdict::Worked {
                    continue;
                }
            }
            assert!(to.is_empty() || story.sent(&mark) == Sent::Never, "the gate would stop this one");
            let step = story.last_step + 1;
            self.add(&mut story, Entry::planned(step, &a_try(way, class), &mark, AT));
            self.happened.push((self.disk.len(), job));
            self.add(&mut story, seen(step, way, class, Verdict::Worked));
        }
    }

    /// The PC goes off when only `at` bytes had reached the disk. The act comes right after its `planned` line
    /// is safe, so with a cut exactly there it may have happened or not: `lucky`.
    fn cut(&self, at: usize, lucky: bool) -> Pretend {
        let happened = self.happened.iter().copied().filter(|(len, _)| *len < at || (*len <= at + 1 && lucky));
        Pretend { disk: self.disk[..at].to_vec(), happened: happened.collect(), asked: 0 }
    }
}

#[test]
fn cut_at_every_byte_nothing_happens_twice() {
    let mut whole = Pretend::default();
    whole.run(true);
    assert!((0..JOB.len()).all(|job| whole.count(job) == 1));
    let mut cuts = 0;
    for at in 0..=whole.disk.len() {
        for lucky in [false, true] {
            // When the PC can look it up, everything is done exactly once.
            let mut world = whole.cut(at, lucky);
            world.run(true);
            for job in 0..JOB.len() {
                assert_eq!(world.count(job), 1, "job {job}, cut at {at}, {lucky}");
            }
            // When nobody can tell, the user is asked, and it still never happens twice.
            let mut blind = whole.cut(at, lucky);
            blind.run(false);
            for (job, (_, class, _)) in JOB.iter().enumerate().filter(|(_, j)| j.1 != Class::Plain) {
                assert!(blind.count(job) <= 1, "job {job} ({class:?}), cut at {at}");
            }
            assert!(blind.asked <= 1, "only one step can be open");
            cuts += 1;
        }
    }
    assert!(cuts > 2_000, "{cuts}");
}

#[test]
fn two_crashes_in_one_job_do_no_harm_either() {
    let mut whole = Pretend::default();
    whole.run(true);
    for first in (0..whole.disk.len()).step_by(41) {
        let mut second = whole.cut(first, true);
        second.run(true);
        for at in (first..second.disk.len()).step_by(29) {
            let mut third = second.cut(at, true);
            third.run(true);
            assert!((0..JOB.len()).all(|job| third.count(job) == 1), "{first}, {at}");
        }
    }
}

#[test]
fn a_real_file_cut_anywhere_opens_again_and_goes_on() {
    let folder = Folder::new("cut");
    let mut whole = Pretend::default();
    whole.run(true);
    let ends: Vec<usize> = whole.disk.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(n, _)| n).collect();
    let places = (0..whole.disk.len()).step_by(97).chain(ends.iter().flat_map(|n| [n - 1, *n, n + 1]));
    for at in places {
        let _ = std::fs::remove_file(folder.0.join(TORN));
        std::fs::write(folder.0.join(FILE), &whole.disk[..at]).unwrap();
        let mut log = Log::open(&folder.0).unwrap();
        assert_eq!(log.trouble(), None, "a torn last line is normal");
        let good = whole.disk[..at].iter().filter(|b| **b == b'\n').count() + usize::from(ends.contains(&at));
        let crashed = usize::from(good > 0);
        assert_eq!(log.entries().len(), good + crashed, "cut at {at}");
        let n = log.add(Entry::new(Kind::Note, AT, "goes on"), false).unwrap();
        assert_eq!(n as usize, good + crashed + 1);
        drop(log);
        let again = Log::look(&folder.0).unwrap();
        assert_eq!((again.entries().len(), again.trouble()), (good + crashed + 1, None));
        let torn = at > 0 && whole.disk[at - 1] != b'\n' && !ends.contains(&at);
        assert_eq!(!folder.text(TORN).is_empty(), torn, "cut at {at}");
    }
}

#[test]
fn a_send_is_known_unknown_or_new() {
    let mut log = Log::private();
    let (maya, tom) = (mark("maya@example.com"), mark("tom@example.com"));
    assert_eq!(log.sent(&maya), Sent::Never);
    let send = a_try("press button \"Send\"", Class::Once);
    log.add(Entry::planned(1, &send, &maya, AT), true).unwrap();
    assert_eq!(log.sent(&maya), Sent::Unknown { step: 1 });
    log.add(seen(1, &send.way, Class::Once, Verdict::Unknown), false).unwrap();
    assert_eq!((log.sent(&maya), log.unclear().len()), (Sent::Unknown { step: 1 }, 1));
    // The same mail asked for in another job.
    assert!(log.is_effect_open(&send_mark(9, 3, Some(4), Risk::Send, "Maya@Example.com")));
    assert!(!log.is_effect_open(&tom));
    // Looked up: it is in the sent folder.
    log.add(seen(1, &send.way, Class::Once, Verdict::Worked), false).unwrap();
    let at = crate::when::read_stamp(AT).unwrap();
    assert_eq!((log.sent(&maya), log.unclear().len()), (Sent::Yes { step: 1, at }, 0));
    assert!(!log.is_effect_open(&maya));
    // A second one, wanted by the user, that did not go out: the first one still counts.
    log.add(Entry::planned(2, &send, &maya, AT), true).unwrap();
    log.add(seen(2, &send.way, Class::Once, Verdict::Failed), false).unwrap();
    assert_eq!(log.sent(&maya), Sent::Yes { step: 1, at });
    assert_eq!((log.sent(&tom), log.last_step()), (Sent::Never, 2));
}

#[test]
fn a_plain_press_is_forgiven_and_a_send_is_not() {
    for (class, mark, verdict, open) in [
        (Class::Plain, "", Verdict::Unknown, false),
        (Class::Plain, "", Verdict::BrokenOff, false),
        (Class::Lasting, "", Verdict::Unknown, true),
        (Class::Lasting, "", Verdict::NoEffect, false),
        (Class::Once, "m", Verdict::BrokenOff, true),
        (Class::Once, "m", Verdict::NoEffect, true),
        (Class::Once, "m", Verdict::Elsewhere, true),
        (Class::Once, "m", Verdict::Changed, false),
        (Class::Once, "m", Verdict::Refused, false),
    ] {
        let mut log = Log::private();
        log.add(Entry::planned(1, &a_try("x", class), mark, AT), true).unwrap();
        assert_eq!(log.unclear().len(), 1, "planned and not seen is always unclear");
        log.add(seen(1, "x", class, verdict), false).unwrap();
        assert_eq!(log.unclear().len(), usize::from(open), "{class:?} {verdict:?}");
    }
}

#[test]
fn marks_name_the_receiver_and_not_the_words() {
    assert_eq!(send_mark(1, 2, Some(3), Risk::Send, " Maya  Rao "), send_mark(1, 2, Some(3), Risk::Send, "maya rao"));
    assert!(send_mark(1, 2, Some(3), Risk::Send, "Maya").starts_with("1/2/3/send/"));
    assert!(!send_mark(1, 2, None, Risk::Send, "Maya").contains("maya"), "a forgotten name must not stay in the log");
    let many: String = (0..30).map(|n| format!("person{n}@example.com ")).collect();
    assert_ne!(mark(&many), mark(&format!("{many} one@more.com")), "long lists are not cut");
    assert_ne!(send_mark(1, 1, None, Risk::Send, "x"), send_mark(1, 2, None, Risk::Send, "x"), "a standing goal writes every morning");
    assert_eq!(effect(&send_mark(1, 1, None, Risk::Pay, "x")), effect(&send_mark(7, 2, Some(1), Risk::Pay, "X")));
    assert_ne!(effect(&send_mark(1, 1, None, Risk::Pay, "x")), effect(&send_mark(1, 1, None, Risk::Send, "x")));
}

// ---------------------------------------------------------------- crashes

/// One run of Glider over a log on disk: the steps that went out, and whether it was closed well.
fn one_run(folder: &Folder, ways: &[&str], bye: bool) -> Option<(u64, u32)> {
    let mut log = Log::open(&folder.0).unwrap();
    let crashed = log.crashed_at();
    for way in ways {
        let step = log.last_step() + 1;
        log.add(Entry::planned(step, &a_try(way, Class::Plain), "", AT), false).unwrap();
        log.add(seen(step, way, Class::Plain, Verdict::Changed), false).unwrap();
    }
    if bye {
        log.add(Entry::new(Kind::Bye, AT, ""), true).unwrap();
    }
    crashed
}

#[test]
fn two_crashes_at_one_step_are_noticed() {
    let folder = Folder::new("circle");
    assert_eq!(one_run(&folder, &["a", "b"], false), None, "a new log");
    assert_eq!(one_run(&folder, &["b"], false), Some((2, 1)));
    assert_eq!(one_run(&folder, &["b"], false), Some((3, 2)), "the second time at b");
    assert_eq!(one_run(&folder, &["c"], false), Some((4, 3)));
    assert_eq!(one_run(&folder, &["c"], true), Some((5, 1)), "another step");
    assert_eq!(one_run(&folder, &[], false), None, "closed well");
    assert_eq!(one_run(&folder, &[], false), None, "nothing went out, so no step was the reason");
    // A long way later the same button is no circle.
    let long = ["c"; FAR as usize + 5];
    one_run(&folder, &["c"], false);
    one_run(&folder, &long, false);
    assert_eq!(one_run(&folder, &[], true).map(|c| c.1), Some(1));
}

#[test]
fn a_power_cut_while_a_goal_sleeps_is_no_crash_of_a_step() {
    let folder = Folder::new("asleep");
    for _ in 0..3 {
        let mut log = Log::open(&folder.0).unwrap();
        assert_eq!(log.crashed_at(), None);
        log.add(Entry::state(State::Running, AT), false).unwrap();
        log.add(Entry::planned(log.last_step() + 1, &a_try("morning mail", Class::Plain), "", AT), false).unwrap();
        log.add(seen(log.last_step(), "morning mail", Class::Plain, Verdict::Worked), false).unwrap();
        log.add(Entry::state(State::Asleep, AT), true).unwrap();
    }
    let mut log = Log::open(&folder.0).unwrap();
    log.add(Entry::state(State::Proven, AT), true).unwrap();
    let lines = log.entries().len();
    drop(log);
    assert_eq!(Log::open(&folder.0).unwrap().entries().len(), lines, "a finished task gets no new lines");
}

// ---------------------------------------------------------------- the files

#[test]
fn every_field_reads_back_and_every_changed_letter_is_noticed() {
    let mut e = seen(21, "press button \"Export\" 100 ₹", Class::Once, Verdict::Failed);
    e.need = Some(Need::Free("D:\\Invoices\\all.xlsx".into()));
    e.more = serde_json::json!({"distance": 0.25, "sum": "x"});
    e.mark = mark("x");
    e.n = 58;
    let line = write_line(&mut e).unwrap();
    assert_eq!(read_line(line.as_bytes()), Some(e.clone()));
    assert_eq!(read_line(format!("{line}\r").as_bytes()), Some(e));
    for at in 0..line.len() {
        let mut bytes = line.clone().into_bytes();
        bytes[at] ^= 1;
        assert_eq!(read_line(&bytes), None, "changed at {at}");
    }
}

#[test]
fn damage_in_the_middle_costs_one_line_and_is_told() {
    let folder = Folder::new("damage");
    one_run(&folder, &["a", "b"], true);
    let text = folder.text(FILE).replacen("aim of a", "aim of x", 1);
    std::fs::write(folder.0.join(FILE), format!("{text}\0\0\0\0")).unwrap();
    let log = Log::open(&folder.0).unwrap();
    assert_eq!(log.entries().len(), 4);
    assert!(log.trouble().unwrap().contains("1 damaged"));
    assert!(folder.text(TORN).contains('\0'), "zeros at the end are what a power cut leaves");
}

#[test]
fn a_step_does_not_run_when_the_log_cannot_be_written() {
    let folder = Folder::new("full");
    one_run(&folder, &["a"], true);
    let mut only_looking = Log::look(&folder.0).unwrap();
    assert!(only_looking.add(Entry::planned(9, &a_try("b", Class::Once), &mark("x"), AT), true).is_err());
    assert_eq!((only_looking.sent(&mark("x")), only_looking.last_step()), (Sent::Never, 1), "what is not on disk did not happen");
    let _open = Log::open(&folder.0).unwrap();
    assert!(Log::open(&folder.0).is_err(), "two writers would destroy each other's lines");
}

#[test]
fn a_full_file_is_put_aside_and_nothing_is_lost() {
    let folder = Folder::new("big");
    let mut log = Log::open(&folder.0).unwrap();
    log.full = 4_000;
    log.add(Entry::planned(1, &a_try("send", Class::Once), &mark("maya"), AT), true).unwrap();
    for n in 0..200 {
        log.add(Entry::new(Kind::Note, AT, &format!("note {n}")), false).unwrap();
    }
    log.flush().unwrap();
    assert!(folder.0.join("log-3.jsonl").exists());
    drop(log);
    let log = Log::open(&folder.0).unwrap();
    let numbers: Vec<u64> = log.entries().iter().map(|e| e.n).collect();
    assert_eq!(numbers, (1..=202).collect::<Vec<_>>(), "201 lines and the crash");
    assert_eq!(log.sent(&mark("maya")), Sent::Unknown { step: 1 }, "also when it stands in the oldest file");
    assert_eq!(log.find("NOTE 19", 3).iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["note 199", "note 198", "note 197"]);
}

#[test]
fn a_log_without_end_needs_no_endless_memory() {
    let mut log = Log::private();
    log.add(Entry::planned(1, &a_try("send", Class::Once), &mark("maya"), AT), true).unwrap();
    for _ in 0..60_000 {
        log.add(Entry::new(Kind::Note, AT, "x"), false).unwrap();
    }
    assert!(log.entries().len() < IN_MEMORY && log.entries().last().unwrap().n == 60_001);
    assert_eq!(log.sent(&mark("maya")), Sent::Unknown { step: 1 });
}

#[test]
fn long_results_are_kept_and_only_they_can_be_opened() {
    let folder = Folder::new("results");
    let mut log = Log::open(&folder.0).unwrap();
    assert_eq!([log.keep("first").unwrap(), log.keep("second").unwrap()], ["o1", "o2"]);
    drop(log);
    let mut log = Log::open(&folder.0).unwrap();
    assert_eq!(log.keep("third").unwrap(), "o3", "numbers go on after a restart");
    assert_eq!(log.kept("o2").as_deref(), Some("second"));
    for name in ["o9", "o", "", "2", "..\\log", "o../../x", "o-1"] {
        assert_eq!(log.kept(name), None, "{name}");
    }
    let mut hidden = Log::private();
    assert_eq!(hidden.keep("x").unwrap(), "o1");
    assert_eq!(hidden.kept("o1").as_deref(), Some("x"));
}

#[test]
fn a_forgotten_name_is_gone_from_every_file_and_still_never_gets_two_mails() {
    let folder = Folder::new("forget");
    let words = ["Priya".to_string()];
    let priya = mark("priya@example.com");
    let mut log = Log::open(&folder.0).unwrap();
    log.full = 1_500;
    log.add(Entry::new(Kind::Said, AT, "write to PRIYA that Friday works"), false).unwrap();
    log.add(Entry { more: serde_json::json!({"title": "Mail to Priya", "parts": [{"what": "find priya's address"}]}), ..Entry::new(Kind::Plan, AT, "") }, false).unwrap();
    log.add(Entry::planned(1, &a_try("press button \"Send\" to priya@example.com", Class::Once), &priya, AT), true).unwrap();
    log.add(Entry { need: Some(Need::There("priya.txt".into())), ..seen(1, "send", Class::Once, Verdict::Worked) }, false).unwrap();
    log.add(Entry::new(Kind::Note, AT, "Tom said hello"), false).unwrap();
    let kept = [log.keep("Priya Sharma, 12 Main Street").unwrap(), log.keep("Tom").unwrap()];
    let item = crate::goal::Item { part: 1, n: 1, name: "Priya".into(), state: crate::goal::ItemState::Done, note: String::new() };
    log.add_item(&serde_json::to_string(&item).unwrap()).unwrap();
    std::fs::write(folder.0.join("goal.md"), "[goal] Mail to Priya\n").unwrap();

    assert_eq!(log.forget(&words).unwrap(), 4);
    assert_eq!((log.kept(&kept[0]), log.kept(&kept[1]).as_deref()), (None, Some("Tom")));
    assert!(matches!(log.sent(&priya), Sent::Yes { step: 1, .. }), "she got her mail, and that still counts");
    assert_eq!(log.entries().iter().map(|e| e.n).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
    assert_eq!(log.entries()[1].more["title"], "Mail to [forgotten]");
    assert_eq!(log.read_items().counts(1).done, 1);
    log.add(Entry::new(Kind::Bye, AT, ""), true).unwrap();
    drop(log);
    let mut files = vec![folder.0.clone()];
    while let Some(path) = files.pop() {
        if path.is_dir() {
            files.extend(std::fs::read_dir(path).unwrap().map(|f| f.unwrap().path()));
        } else {
            let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
            assert!(!text.contains("priya"), "{}", path.display());
        }
    }
    assert_eq!(Log::open(&folder.0).unwrap().trouble(), None, "the sums are right again");
}

#[test]
fn short_names_are_only_forgotten_when_they_stand_alone() {
    let gone = |text: &str, word: &str| without(text, &[word.to_string()]);
    assert_eq!(gone("Al also called", "al").as_deref(), Some("[forgotten] also called"));
    assert_eq!(gone("also", "al"), None);
    assert_eq!(gone("PriyaSharma.pdf", "priya").as_deref(), Some("[forgotten]Sharma.pdf"));
    assert_eq!(gone("नमस्ते प्रिया!", "प्रिया").as_deref(), Some("नमस्ते [forgotten]!"));
    assert_eq!((gone("text", ""), gone("text", " ")), (None, None));
}

/// How long a line takes, printed and not judged: the PC may be busy.
#[test]
#[ignore = "only measures, run it with --ignored --nocapture"]
fn how_fast() {
    let folder = Folder::new("speed");
    let mut log = Log::open(&folder.0).unwrap();
    for (now, times) in [(false, 5_000_u32), (true, 100)] {
        let start = std::time::Instant::now();
        for n in 0..times {
            log.add(Entry::planned(u64::from(n), &a_try("press button \"Export\"", Class::Plain), "", AT), now).unwrap();
        }
        println!("add, on disk first = {now}: {:?} a line", start.elapsed() / times);
    }
    let start = std::time::Instant::now();
    drop(log);
    let lines = Log::open(&folder.0).unwrap().entries().len();
    println!("opening {lines} lines: {:?}", start.elapsed());
}
