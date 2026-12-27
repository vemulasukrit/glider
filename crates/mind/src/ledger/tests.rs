use super::*;

/// A folder of its own under the temp folder, deleted at the end.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let path = std::env::temp_dir().join(format!("glider-mind-ledger-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Home(path)
    }
    fn file(&self, now: SystemTime) -> PathBuf {
        self.0.join("usage").join(format!("{}.jsonl", month_of(&stamp(now))))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const DAY: Duration = Duration::from_secs(86_400);

fn noon() -> SystemTime {
    when::read_stamp("2026-12-24T12:00:00+05:30").unwrap()
}

fn row(task: u64, what: What, tokens: u64, at: SystemTime) -> Row {
    let used = Usage { input: tokens, cache_read: 10 * tokens, cache_write: 0, output: tokens / 10, cost: 0.5 };
    let (door, model) = ("claude code".into(), "claude-haiku-5-5".into());
    Row { at: stamp(at), task, part: 1, what, thread: 1, door, model, effort: Dial::Low, used, ms: 900, cache: Cache::Kept }
}

#[test]
fn usage_is_counted_for_each_confirmed_result_and_survives_a_restart() {
    let home = Home::new("round");
    let (mut ledger, trouble) = Ledger::open(&home.0, noon());
    assert_eq!((trouble, ledger.seen().per_confirmed), (None, None));
    // Three tries, two of them failed, for two results.
    for (task, tokens) in [(1, 1_000), (2, 3_000), (2, 5_000)] {
        ledger.add(row(task, What::Work, tokens, noon()), false).unwrap();
    }
    ledger.add(row(2, What::Helper, 1_000, noon()), false).unwrap();
    ledger.confirmed(1, noon(), false).unwrap();
    ledger.confirmed(2, noon(), false).unwrap();
    ledger.without_model(noon(), false).unwrap();
    let before = ledger.seen();
    assert_eq!((before.calls, before.confirmed, before.without_model, before.helpers.input), (4, 2, 1, 1_000));
    let shared = before.per_confirmed.unwrap();
    assert_eq!((shared.input, shared.cache_read, shared.output, shared.cost), (5_000, 50_000, 500, 1.0));

    let (again, trouble) = Ledger::open(&home.0, noon());
    assert_eq!((again.seen(), trouble), (before, None));
    assert_eq!((again.of_task(2).input, again.of_task(9)), (9_000, Usage::default()));
    assert_eq!(again.rows_of(2).len(), 3);
}

#[test]
fn a_new_day_starts_from_zero_and_the_tasks_keep_their_sums() {
    let home = Home::new("day");
    let (mut ledger, _) = Ledger::open(&home.0, noon());
    ledger.add(row(1, What::Work, 1_000, noon()), false).unwrap();
    ledger.confirmed(1, noon(), false).unwrap();
    ledger.new_day(noon() + DAY);
    assert_eq!((ledger.seen().calls, ledger.seen().confirmed, ledger.of_task(1).input), (0, 0, 1_000));
    // The month changes: the file is another one, and the sum still holds.
    let january = noon() + 9 * DAY;
    ledger.add(row(1, What::Work, 500, january), false).unwrap();
    assert!(home.file(noon()).exists() && home.file(january).exists() && home.file(noon()) != home.file(january));
    let (again, _) = Ledger::open(&home.0, january);
    assert_eq!((again.seen().calls, again.of_task(1).input), (1, 1_500));
}

#[test]
fn a_private_call_is_counted_and_never_written() {
    let home = Home::new("private");
    let (mut ledger, _) = Ledger::open(&home.0, noon());
    ledger.add(row(1, What::Work, 1_000, noon()), true).unwrap();
    ledger.confirmed(1, noon(), true).unwrap();
    assert_eq!((ledger.seen().calls, ledger.seen().confirmed), (1, 1));
    assert!(!home.0.join("usage").exists());
}

#[test]
fn a_torn_line_is_normal_and_a_damaged_one_is_named() {
    let home = Home::new("torn");
    let (mut ledger, _) = Ledger::open(&home.0, noon());
    ledger.add(row(1, What::Work, 1_000, noon()), false).unwrap();
    let path = home.file(noon());
    let whole = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{whole}{}", &whole[..40])).unwrap();
    let (mut ledger, trouble) = Ledger::open(&home.0, noon());
    assert_eq!((trouble, ledger.seen().calls), (None, 1));
    ledger.add(row(1, What::Work, 1_000, noon()), false).unwrap();
    let (ledger, trouble) = Ledger::open(&home.0, noon());
    assert_eq!(ledger.seen().calls, 2, "the new line is not glued to the torn one");
    assert!(trouble.unwrap().contains("1 lines cannot be read"));
}

#[test]
fn usual_is_a_table_first_and_then_the_middle_of_what_was_seen() {
    let home = Home::new("usual");
    let (mut ledger, _) = Ledger::open(&home.0, noon());
    assert_eq!((ledger.usual_calls("save"), ledger.usual_calls("never heard of")), (Some(4), None));
    for calls in [2, 90, 7, 6] {
        ledger.part_over("save", calls, noon(), false).unwrap();
    }
    assert_eq!(ledger.usual_calls("save"), Some(4), "four are not enough");
    ledger.part_over("save", 8, noon(), false).unwrap();
    assert_eq!(ledger.usual_calls("save"), Some(7), "one bad day does not count much");
    assert_eq!(Ledger::open(&home.0, noon()).0.usual_calls("save"), Some(7));
}

#[test]
fn a_lost_cache_has_a_reason() {
    let used = |read, write| Usage { cache_read: read, cache_write: write, ..Usage::default() };
    let running = Circumstances { first: false, new_lane: false, idle_s: 10.0, cache_s: 300.0 };
    assert_eq!(Cache::of(&used(900, 20), &running), Cache::Kept);
    assert_eq!(Cache::of(&used(0, 900), &running), Cache::StartChanged);
    assert_eq!(Cache::of(&used(0, 900), &Circumstances { idle_s: 301.0, ..running }), Cache::TooLongAgo);
    assert_eq!(Cache::of(&used(0, 0), &running), Cache::NotTold);
    assert_eq!(Cache::of(&used(0, 900), &Circumstances { first: true, ..running }), Cache::NewThread);
    assert_eq!(Cache::of(&used(0, 900), &Circumstances { first: true, new_lane: true, ..running }), Cache::NewLane);
}

#[test]
fn meters_are_shown_as_the_service_reports_them() {
    let home = Home::new("meter");
    let (mut ledger, _) = Ledger::open(&home.0, noon());
    for window in [0.2, 0.3] {
        ledger.meter(Meter { service: "claude".into(), window: Some(window), ..Meter::default() });
    }
    assert_eq!(ledger.seen().meters, [Meter { service: "claude".into(), window: Some(0.3), ..Meter::default() }]);
}
