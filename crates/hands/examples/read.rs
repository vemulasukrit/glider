//! Reads a window and tells how much it found and how long that took.
//!
//! ```text
//! cargo run -p glider-hands --example read                  the window in front
//! cargo run -p glider-hands --example read -- notepad       one by its title or program
//! cargo run -p glider-hands --example read -- --find save   only what fits these words
//! ```
//!
//! `--times 5` reads several times, `--limit 300` lists more than usual. What stands in
//! the window may be private, so the list itself is only printed with `--show`.

use std::collections::BTreeMap;
use std::time::Instant;

use anyhow::{Context, bail};
use glider_core::{Hands, Read, Scene, Target};
use glider_hands::{DeskHands, HandsOptions};

struct Wish {
    read: Read,
    times: usize,
    show: bool,
}

fn main() -> anyhow::Result<()> {
    let wish = wish_from(std::env::args().skip(1))?;
    let started = Instant::now();
    let hands = DeskHands::start(HandsOptions { hidden_apps: Vec::new(), ignore_pid: std::process::id() })?;
    println!("the hands started in {:.1} ms", ms_since(started));
    let mut last = Scene::default();
    for n in 1..=wish.times {
        last = match hands.read(&wish.read) {
            Ok(scene) => scene,
            Err(why) if wish.show => bail!(why),
            // The reason can name other windows.
            Err(_) => bail!("that window cannot be read; --show tells why, with the titles of open windows"),
        };
        println!("reading {n}: {}", in_short(&last));
    }
    println!("{}", asked_one_by_one(&hands, &last));
    if wish.show {
        println!("\n{}", last.text(None));
    }
    Ok(())
}

fn wish_from(mut args: impl Iterator<Item = String>) -> anyhow::Result<Wish> {
    let mut wish = Wish { read: Read::default(), times: 3, show: false };
    while let Some(arg) = args.next() {
        let mut next = || args.next().with_context(|| format!("{arg} needs something after it"));
        match arg.as_str() {
            "--show" => wish.show = true,
            "--find" => wish.read.find = Some(next()?),
            "--limit" => wish.read.limit = next()?.parse().context("--limit takes a number")?,
            "--times" => wish.times = next()?.parse::<usize>().context("--times takes a number")?.max(1),
            flag if flag.starts_with("--") => bail!("there is no option {flag}"),
            window => wish.read.window = Some(window.to_owned()),
        }
    }
    Ok(wish)
}

/// Numbers only, nothing of what stands there.
fn in_short(scene: &Scene) -> String {
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for item in &scene.items {
        *kinds.entry(item.kind.word()).or_default() += 1;
    }
    let kinds: Vec<String> = kinds.iter().map(|(kind, count)| format!("{count} {kind}")).collect();
    let picture = if scene.thin { ", a picture is needed as well" } else { "" };
    format!("{} ms, {} lines ({}), {} more{picture}", scene.ms, scene.items.len(), kinds.join(", "), scene.more)
}

/// How long it takes to ask for the place of a control, for the words around it, and for
/// what has to be black in a picture.
fn asked_one_by_one(hands: &DeskHands, scene: &Scene) -> String {
    let some: Vec<Target> = scene.items.iter().filter(|i| i.enabled).step_by(7).take(9).map(|i| Target::Id(i.id)).collect();
    let middle = |ask: &dyn Fn(Target) -> bool| {
        let mut times: Vec<f64> = some.iter().map(|&on| timed(|| ask(on))).collect();
        times.sort_by(f64::total_cmp);
        times.get(times.len() / 2).copied().unwrap_or_default()
    };
    let place = middle(&|on| hands.locate(on).is_some());
    let words = middle(&|on| hands.describe(on).is_some());
    let private = timed(|| hands.private_areas());
    let private_again = timed(|| hands.private_areas());
    format!("asked {} controls: place {place:.1} ms, words around it {words:.1} ms; private areas {private:.1} ms, again {private_again:.1} ms", some.len())
}

fn timed<T>(ask: impl FnOnce() -> T) -> f64 {
    let started = Instant::now();
    ask();
    ms_since(started)
}

fn ms_since(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}
