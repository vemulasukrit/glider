use super::*;
use crate::ledger::Cache;

const QUICK: &str = "claude-haiku-5-5";
const STRONG: &str = "claude-opus-5-6";

fn lanes(highest: Dial) -> Lanes {
    Lanes { quick: QUICK.into(), strong: STRONG.into(), highest }
}

fn lane(model: &str, effort: Effort) -> Lane {
    Lane { model: model.into(), effort, fast: false }
}

/// Every lane from the first one until the user is asked, when the same trouble comes again and again.
fn climb(dial: Dial, t: Trouble, stake: bool, l: &Lanes) -> Vec<(bool, Effort)> {
    let mut now = first(dial, l);
    let mut out = vec![(now.model == l.strong, now.effort)];
    for tries in 0.. {
        assert!(tries < 5, "the ladder has no end");
        let Some(up) = next(&now, t, tries, dial, stake, l) else { break };
        out.push((up.model == l.strong, up.effort));
        now = up;
    }
    out
}

#[test]
fn a_wrong_result_first_thinks_harder_and_a_blocked_way_gets_another_head() {
    use Effort::{Extra, High, Low, Max, Medium};
    let l = lanes(Dial::Extra);
    let wrong = |dial| climb(dial, Trouble::ResultWrong, false, &l);
    let blocked = |dial| climb(dial, Trouble::WayBlocked, false, &l);
    assert_eq!(wrong(Dial::Automatic), [(false, Low), (false, High), (true, High)]);
    assert_eq!(blocked(Dial::Automatic), [(false, Low), (true, Medium), (true, High)]);
    assert_eq!(wrong(Dial::Medium), [(false, Medium), (false, High), (true, High)]);
    assert_eq!(wrong(Dial::Low), [(false, Low), (false, High)], "one step up at most, then ask");
    assert_eq!(wrong(Dial::High), [(false, High), (true, High)]);
    assert_eq!(blocked(Dial::High), [(false, High), (true, High)], "never less than the user has set");
    assert_eq!(blocked(Dial::Extra), [(true, Extra), (true, Extra)], "a fresh start once");
    assert_eq!(climb(Dial::Max, Trouble::Circle, false, &lanes(Dial::Max)), [(true, Max), (true, Max)]);
    assert_eq!(climb(Dial::Automatic, Trouble::ResultWrong, true, &l), [(false, Low), (true, Medium), (true, High)], "never cheap at the price of wrong");
}

#[test]
fn after_a_harder_think_a_blocked_way_still_gets_the_strong_model() {
    let l = lanes(Dial::Extra);
    assert_eq!(next(&lane(QUICK, Effort::High), Trouble::WayBlocked, 1, Dial::Automatic, false, &l), Some(lane(STRONG, Effort::Medium)));
    assert_eq!(next(&lane(STRONG, Effort::Medium), Trouble::NoProgress, 2, Dial::Automatic, false, &l), Some(lane(STRONG, Effort::High)));
    assert_eq!(next(&lane(STRONG, Effort::High), Trouble::NoProgress, 2, Dial::Automatic, false, &l), None);
}

#[test]
fn the_lid_and_a_missing_strong_model_hold_everywhere() {
    for highest in [Dial::Low, Dial::Medium, Dial::High, Dial::Extra, Dial::Max] {
        for dial in [Dial::Automatic, Dial::Low, Dial::Medium, Dial::High, Dial::Extra, Dial::Max] {
            for t in [Trouble::WayBlocked, Trouble::ResultWrong, Trouble::NoProgress, Trouble::Circle] {
                for stake in [false, true] {
                    let all = climb(dial, t, stake, &lanes(highest));
                    assert!(all.iter().all(|(_, e)| height(*e) <= height(highest.effort())), "{highest:?} {dial:?} {t:?}: {all:?}");
                    assert!((2..=4).contains(&all.len()), "{all:?}");
                    let never = Lanes { strong: String::new(), ..lanes(highest) };
                    assert!(climb(dial, t, stake, &never).iter().all(|(strong, _)| !strong));
                }
            }
        }
    }
}

#[test]
fn the_dial_understands_wishes_and_no_accidents() {
    for (said, dial) in [
        ("Quickly make a list of my files", Some(Dial::Low)),
        ("think hard about this one", Some(Dial::High)),
        ("Take your time, and do it as good as you can.", Some(Dial::Extra)),
        ("use max effort", Some(Dial::Max)),
        ("open the quick settings", None),
        ("no need to think hard", None),
        ("don't take your time", None),
        ("write a hard question", None),
        ("", None),
    ] {
        assert_eq!(Dial::from_words(said), dial, "{said}");
    }
    assert!(Dial::High.always_plans() && !Dial::Automatic.always_plans());
    assert_eq!([Dial::Low.looks_at_end(true), Dial::Automatic.looks_at_end(false), Dial::Automatic.looks_at_end(true), Dial::Max.looks_at_end(false)], [0, 0, 1, 2]);
    assert_eq!([loan(0), loan(1), loan(200)], [10, 20, 160]);
}

fn row(what: What, thread: u64, input: u64) -> Row {
    let used = Usage { input, ..Usage::default() };
    Row { at: String::new(), task: 1, part: 0, what, thread, door: String::new(), model: String::new(), effort: Dial::Low, used, ms: 0, cache: Cache::Kept }
}

#[test]
fn the_mind_stops_what_it_can_when_it_gets_too_dear() {
    let t = Tuning::default();
    let work: Vec<Row> = (0..20).map(|n| row(What::Work, n / 10, 1_000)).collect();
    assert!(!over_own_share(&[], 5_000, &t));
    assert!(!over_own_share(&work, 0, &t));
    // Two pages of 800 tokens: 1,600 x (1.25 + 0.45) = 2,720 of 20,000.
    assert!(!over_own_share(&work, 1_600, &t));
    assert!(over_own_share(&work, 2_000, &t));
    let mut with_look = work.clone();
    with_look.push(row(What::Look, 9, 4_000));
    assert!(over_own_share(&with_look, 0, &t));
    with_look.push(row(What::Helper, 10, 20_000));
    assert!(!over_own_share(&with_look, 0, &t), "helpers do work");
}

#[test]
fn a_high_stake_has_its_three_reasons() {
    assert!(!Stake { files: 20, ..Stake::default() }.is_high());
    assert!(Stake { files: 21, ..Stake::default() }.is_high());
    assert!(Stake { unseen_content: true, ..Stake::default() }.is_high() && Stake { unchecked_wish: true, ..Stake::default() }.is_high());
}
