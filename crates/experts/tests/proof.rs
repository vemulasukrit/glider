//! Real parts from the real programs on this PC, measured by the judge. They take a
//! while and need the programs, so they only run when asked:
//! `cargo test -p glider-experts --test proof -- --ignored --nocapture`

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use glider_core::{Deck, Risk, Stop};
use glider_experts::ExpertDeck;
use glider_experts::judge::{Part, Want, compare, measure};
use serde_json::{Value, json};

/// Runs a script the way a model does, and returns the folder with the results.
async fn run(deck: &ExpertDeck, input: Value) -> PathBuf {
    // One that only builds something new starts at once.
    if let Some(ask) = deck.risk("expert", &input) {
        assert_eq!(ask.risk, Risk::Command);
        println!("The user is asked: {} {}", ask.title, ask.detail);
    }
    let answer = deck.call("expert", input, &Stop::new()).await;
    println!("{}\n", answer.text);
    assert!(!answer.failed);
    let file = answer.text.lines().find(|l| l.contains("right.")).and_then(|l| l.split(" (").next()).expect("a file");
    PathBuf::from(file).parent().unwrap().into()
}

fn deck() -> ExpertDeck {
    // Not the folder of the real Glider. Both tests may do this, with the same value.
    // SAFETY: nothing else reads the environment at this moment, as every test starts here.
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe { std::env::set_var("GLIDER_HOME", std::env::temp_dir().join("glider-experts-proof")) });
    ExpertDeck::new(Some(Arc::new(|line| println!("  | {line}"))))
}

/// What was ordered: every number of the plate.
fn plate(tolerance: f64) -> Value {
    json!([
        {"size": [60, 60, 6], "wall": 6, "tol": tolerance},
        {"bodies": 1, "watertight": true, "through_holes": 5},
        {"radius": 5, "count": 4, "tol": tolerance},
        {"hole": 22.5, "at": [0, 0], "through": true, "depth": 6, "round": 0.01, "tol": tolerance},
        {"hole": 3.4, "at": [[15.5, 15.5], [-15.5, 15.5], [-15.5, -15.5], [15.5, -15.5]], "through": true, "depth": 6, "round": 0.01, "tol": tolerance}
    ])
}

fn print_errors(name: &str, part: &Part) {
    let um = |v: f64| v * 1000.0;
    let size = part.size();
    println!("{name}: size off by {:+.4} {:+.4} {:+.4} µm", um(size.x - 60.0), um(size.y - 60.0), um(size.z - 6.0));
    for r in part.rounds.iter().filter(|r| r.is_hole) {
        let wanted = if r.diameter > 10.0 { 22.5 } else { 3.4 };
        let (x, y) = if wanted > 10.0 { (0.0, 0.0) } else { (15.5f64.copysign(r.centre.x), 15.5f64.copysign(r.centre.y)) };
        println!(
            "  ⌀{wanted}: corners {:+.4} µm, flat sides {:+.3} µm ({} of them), place {:.4} µm, out of round {:.4} µm",
            um(r.diameter - wanted),
            um(r.flats - wanted),
            r.sides,
            um((r.centre.x - x).hypot(r.centre.y - y)),
            um(r.roundness)
        );
    }
    for b in &part.bends {
        println!("  radius 5: corners {:+.4} µm, flat sides {:+.3} µm ({} of them)", um(b.radius - 5.0), um(b.flats - 5.0), b.sides);
    }
    // The true plate, with true circles.
    let pi = std::f64::consts::PI;
    let true_volume = 6.0 * (3600.0 - 100.0 + 25.0 * pi - pi * 11.25f64.powi(2) - 4.0 * pi * 1.7f64.powi(2));
    let volume = part.solid.as_ref().unwrap().volume;
    println!("  volume {volume:.4} mm³, a perfect one has {true_volume:.4} ({:+.5} %)", (volume / true_volume - 1.0) * 100.0);
}

#[tokio::test]
#[ignore = "needs Blender and takes up to a few minutes"]
async fn a_motor_plate_from_blender() {
    let deck = deck();
    let folder = run(&deck, json!({"program": "blender", "script": include_str!("scripts/plate.py")})).await;
    for name in ["right", "fine", "coarse"] {
        let started = Instant::now();
        let part = measure(&folder.join(format!("{name}.stl")), None).unwrap();
        let took = started.elapsed();
        print_errors(name, &part);
        println!("  measured in {:.0} ms ({} triangles)", took.as_secs_f64() * 1000.0, part.solid.as_ref().unwrap().triangles);
    }
    let checks = |name: &str, tolerance: f64| {
        let (checks, extra) = compare(&measure(&folder.join(format!("{name}.stl")), None).unwrap(), &Want::read(&plate(tolerance)).unwrap());
        assert!(extra.is_empty(), "{extra:?}");
        checks
    };
    assert_eq!(checks("right", 0.005).iter().filter(|c| !c.is_right).count(), 0);
    let coarse: Vec<_> = checks("coarse", 0.05).into_iter().filter(|c| !c.is_right).collect();
    assert!(coarse.len() == 1 && coarse[0].text.contains("use at least 48 sides"), "{coarse:#?}");
    let answer = deck.call("measure", json!({"file": folder.join("wrong.stl"), "want": plate(0.05)}), &Stop::new()).await;
    println!("\nThe wrong one:\n{}", answer.text);
    let wrong: Vec<_> = checks("wrong", 0.05).into_iter().filter(|c| !c.is_right).map(|c| c.text).collect();
    for fault in ["size z: wanted 6", "wall: wanted 6", "ways through the part: wanted 5, is 4", "22.4 (-100 µm)", "300 µm off its place", "does not go through"] {
        assert!(wrong.iter().any(|w| w.contains(fault)), "{fault} was not caught: {wrong:#?}");
    }
}

#[tokio::test]
#[ignore = "needs KiCad and takes up to a few minutes"]
async fn a_small_board_from_kicad() {
    let deck = deck();
    let folder = run(&deck, json!({"program": "kicad", "script": include_str!("scripts/board.py")})).await;
    let want = json!([
        {"size": [50, 30], "outlines": 1, "tol": 0.001},
        {"radius": 3, "count": 4, "tol": 0.001},
        {"hole": 3.2, "at": [[4, 4], [46, 4], [4, 26], [46, 26]], "from": "corner", "tol": 0.001},
        {"hole": 1.0, "count": 2, "tol": 0.001}
    ]);
    let right = deck.call("measure", json!({"file": folder.join("right.kicad_pcb"), "want": want}), &Stop::new()).await;
    println!("{}\n", right.text);
    assert!(right.text.starts_with("KiCad's own check: passed. 0 errors, 0 missing connections, 0 warnings.\nRIGHT:"));
    let wrong = deck.call("measure", json!({"file": folder.join("wrong.kicad_pcb"), "want": want}), &Stop::new()).await;
    println!("{}", wrong.text);
    assert!(wrong.text.contains("own check: FAILED") && wrong.text.contains("NOT CONNECTED") && wrong.text.contains("500 µm off its place"));
    // The check worked on a copy and left nothing next to the boards.
    let left = std::fs::read_dir(&folder).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "kicad_prl")).count();
    assert_eq!(left, 0);
}
