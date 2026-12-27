//! Words that the ear got wrong. A name that is nowhere is compared by its sound with the names that are there: the
//! open tabs and windows, the usual programs and sites, and the names of the last talk. Where only one fits closely,
//! code goes by it. Where a guess could be wrong, the model is told what sounds alike. What was repaired once is kept
//! on this PC, so the same mistake costs no second thought.
//!
//! A repaired word only helps to find what was meant. A "yes" is only ever what was really heard.

use glider_core::{Kind, Scene};
use serde::{Deserialize, Serialize};

use crate::words::{cut, plain};

/// From here on two names sound the same to somebody who listens in a hurry.
const SAME: f32 = 0.8;
/// And from here on it is worth a thought.
const NEAR: f32 = 0.56;
/// The next best one has to be this much worse.
const MARGIN: f32 = 0.08;

/// Letters by the way they sound: "ph" is f, "ck" is k, a soft g is j.
fn sounds(name: &str) -> Vec<char> {
    let all: Vec<char> = name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    let mut out: Vec<char> = Vec::new();
    let mut at = 0;
    while at < all.len() {
        let (c, next) = (all[at], all.get(at + 1).copied().unwrap_or(' '));
        let (sound, long): (&[char], usize) = match (c, next) {
            ('p', 'h') => (&['f'], 2),
            ('c', 'k') => (&['k'], 2),
            ('c', 'h') | ('s', 'h') | ('t', 'h') => (&[c, 'h'], 2),
            ('g', 'h') => (&['g'], 2),
            ('w', 'h') => (&['w'], 2),
            ('c', 'e' | 'i' | 'y') => (&['s'], 1),
            ('c' | 'q', _) => (&['k'], 1),
            ('g', 'e' | 'i' | 'y' | 'm') => (&['j'], 1),
            ('x', _) => (&['k', 's'], 1),
            ('z', _) => (&['s'], 1),
            _ => (std::slice::from_ref(&all[at]), 1),
        };
        for s in sound {
            // Twice the same letter is one sound.
            if out.last() != Some(s) || s.is_numeric() {
                out.push(*s);
            }
        }
        at += long;
    }
    out
}

fn weight(c: char) -> f32 {
    match c {
        'a' | 'e' | 'i' | 'o' | 'u' | 'y' => 0.3,
        'h' => 0.4,
        _ => 1.0,
    }
}

/// What it costs to take one sound for the other.
fn apart(a: char, b: char) -> f32 {
    const ALIKE: [&str; 7] = ["bp", "dt", "gkj", "fvw", "mn", "sj", "lnr"];
    if a == b {
        0.0
    } else if weight(a) < 0.35 && weight(b) < 0.35 {
        0.15
    } else if ALIKE.iter().any(|g| g.contains(a) && g.contains(b)) {
        0.45
    } else {
        weight(a).max(weight(b))
    }
}

/// 1 = the same sound, 0 = nothing alike.
pub fn alike(a: &str, b: &str) -> f32 {
    let (a, b) = (sounds(a), sounds(b));
    let all = |s: &[char]| s.iter().map(|c| weight(*c)).sum::<f32>();
    let long = all(&a).max(all(&b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut row: Vec<f32> = std::iter::once(0.0).chain(b.iter().scan(0.0, |sum, c| { *sum += weight(*c); Some(*sum) })).collect();
    for x in &a {
        let mut corner = row[0];
        row[0] += weight(*x);
        for (n, y) in b.iter().enumerate() {
            let new = (corner + apart(*x, *y)).min(row[n + 1] + weight(*x)).min(row[n] + weight(*y));
            corner = std::mem::replace(&mut row[n + 1], new);
        }
    }
    (1.0 - row[b.len()] / long).max(0.0)
}

/// "Inbox (3) - me@gmail.com - Gmail - Google Chrome": what people would call it.
fn parts(title: &str) -> impl Iterator<Item = String> + '_ {
    let split = title.split(" - ").flat_map(|p| p.split(" | ")).flat_map(|p| p.split(" – ")).flat_map(|p| p.split(" — ")).flat_map(|p| p.split(" · "));
    split.map(|p| p.trim_start_matches(|c: char| !c.is_alphanumeric()).trim().to_string()).filter(|p| (2..=40).contains(&p.chars().count()) && !p.starts_with("Memory usage"))
}

/// The names of the tabs and windows that are open now.
pub fn open_names(scene: &Scene) -> Vec<String> {
    let titles = scene.items.iter().filter(|i| i.kind == Kind::Tab).map(|i| i.name.as_str()).chain(scene.window.iter().chain(&scene.others).map(|w| w.title.as_str()));
    let mut names: Vec<String> = Vec::new();
    for name in titles.flat_map(parts).chain(scene.others.iter().map(|w| w.app.clone())) {
        if !names.contains(&name) && names.len() < 80 {
            names.push(name);
        }
    }
    names
}

/// "Open eggs calidraw", "switch to the no pad window": the same order with the name that is meant. Only for orders
/// that show something, and only if exactly one name is that close.
pub fn repaired(text: &str, scene: &Scene) -> Option<String> {
    const SHOWS: [&str; 12] = ["open up ", "open ", "go to ", "switch to ", "switch over to ", "go back to ", "take me to ", "bring up ", "pull up ", "launch ", "start ", "jump to "];
    let words = crate::instant::bare(text);
    let (verb, name) = SHOWS.iter().find_map(|v| words.strip_prefix(v).map(|n| (*v, n)))?;
    let name = ["the ", "my "].iter().find_map(|s| name.strip_prefix(s)).unwrap_or(name);
    let (name, kind) = [" tab", " window", " app", " website"].iter().find_map(|k| name.strip_suffix(k).map(|n| (n, *k))).unwrap_or((name, ""));
    // "The Gemini tab" speaks of a tab that is there. If none is called so and one sounds like it, it is that one: a look
    // at the wrong tab costs nothing, and a button that has the word somewhere is not what he asked for.
    if kind == " tab" {
        return tab_by_sound(name, scene).map(|there| format!("{verb}the {there} tab"));
    }
    if name.split(' ').count() > 3 || name.chars().filter(|c| c.is_alphanumeric()).count() < 5 {
        return None;
    }
    let open = open_names(scene);
    let known = crate::reflex::names();
    let mut fits: Vec<(f32, String)> = Vec::new();
    for there in open.into_iter().chain(known) {
        let is = plain(&there);
        // It is there just as it was said, so nothing was misheard.
        if is.split(' ').collect::<Vec<_>>().windows(name.split(' ').count()).any(|w| w.join(" ") == name) {
            return None;
        }
        if !is.is_empty() && !fits.iter().any(|(_, f)| *f == is) {
            fits.push((alike(name, &is), is));
        }
    }
    fits.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (best, next) = (fits.first()?, fits.get(1).map_or(0.0, |f| f.0));
    (best.0 >= SAME && best.0 - next >= MARGIN).then(|| format!("{verb}{}{kind}", best.1))
}

fn tab_by_sound(name: &str, scene: &Scene) -> Option<String> {
    const OTHER: [&str; 14] = ["new", "next", "last", "first", "second", "third", "previous", "other", "another", "right", "left", "same", "a", "every"];
    /// Between the best and the second best tab.
    const CLEAR: f32 = 0.1;
    // Stutters come through as "g-gemini".
    let name = name.split_once('-').filter(|(a, b)| a.len() <= 2 && b.starts_with(a)).map_or(name, |(_, b)| b);
    if name.chars().count() < 4 || name.split(' ').any(|w| OTHER.contains(&w)) || crate::reflex::names().any(|n| n == name) {
        return None;
    }
    let tabs = scene.items.iter().filter(|i| i.kind == Kind::Tab);
    let mut fits: Vec<(f32, String)> = Vec::new();
    for tab in tabs {
        // Said just as it is there: then nothing was misheard.
        if format!(" {} ", plain(&tab.name)).contains(&format!(" {name} ")) {
            return None;
        }
        let best = parts(&tab.name).map(|p| plain(&p)).filter(|p| !p.is_empty()).map(|p| (alike(name, &p), p)).max_by(|a, b| a.0.total_cmp(&b.0));
        // Two tabs of the same site are one name.
        if let Some(best) = best.filter(|b| !fits.iter().any(|f| f.1 == b.1)) {
            fits.push(best);
        }
    }
    fits.sort_by(|a, b| b.0.total_cmp(&a.0));
    let best = fits.first()?;
    (best.0 >= NEAR && best.0 - fits.get(1).map_or(0.0, |f| f.0) >= CLEAR).then(|| best.1.clone())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Pair {
    heard: String,
    meant: String,
    times: u32,
}

/// What was repaired before, the newest last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Learned(Vec<Pair>);

const FILE: &str = "misheard.json";
const MOST: usize = 200;

impl Learned {
    /// Tests keep nothing.
    pub fn load() -> Learned {
        if !glider_core::trail::is_open() {
            return Learned::default();
        }
        std::fs::read(glider_core::paths::file(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// The model wrote down what was really meant. What is different between the two sentences is kept, if it sounds alike:
    /// everything else was no mishearing but another thought.
    pub fn learn(&mut self, heard: &str, meant: &str) -> Option<(String, String)> {
        let (is, was) = (plain(meant), plain(heard));
        let (is, was): (Vec<&str>, Vec<&str>) = (is.split(' ').collect(), was.split(' ').collect());
        let start = is.iter().zip(&was).take_while(|(a, b)| a == b).count();
        let end = is[start..].iter().rev().zip(was[start..].iter().rev()).take_while(|(a, b)| a == b).count();
        let (new, old) = (is[start..is.len() - end].join(" "), was[start..was.len() - end].join(" "));
        let is_short = |t: &str| (1..=4).contains(&t.split(' ').filter(|w| !w.is_empty()).count());
        if !is_short(&new) || !is_short(&old) || old.len() < 3 || alike(&new, &old) < 0.55 {
            return None;
        }
        let times = self.0.iter().find(|p| p.heard == old && p.meant == new).map_or(0, |p| p.times);
        self.0.retain(|p| p.heard != old);
        self.0.push(Pair { heard: old.clone(), meant: new.clone(), times: times + 1 });
        if self.0.len() > MOST {
            self.0.remove(0);
        }
        if glider_core::trail::is_open()
            && let Ok(bytes) = serde_json::to_vec(self)
        {
            _ = glider_core::paths::save(&glider_core::paths::file(FILE), &bytes);
        }
        Some((old, new))
    }

    /// Names that were heard wrong before: the ear should expect them.
    pub fn names(&self) -> impl Iterator<Item = String> + '_ {
        self.0.iter().rev().take(20).map(|p| p.meant.clone())
    }

    /// For the model: which words may be other ones. Empty if nothing sounds like anything.
    pub fn doubts(&self, text: &str, scene: &Scene, lately: &[String]) -> String {
        let said = plain(text);
        let has = |text: &str, name: &str| format!(" {text} ").contains(&format!(" {name} "));
        let mut out: Vec<String> = self.0.iter().rev().filter(|p| has(&said, &p.heard)).take(2).map(|p| format!("\"{}\" was \"{}\" before", p.heard, p.meant)).collect();
        let open = open_names(scene);
        let there: Vec<String> = open.iter().chain(lately).map(|n| plain(n)).filter(|n| !n.is_empty() && n.split(' ').count() <= 3).collect();
        // Names have a large letter. The first word has one anyway.
        let names = text.split_whitespace().enumerate().filter(|(n, w)| *n > 0 && w.trim_start_matches(|c: char| !c.is_alphanumeric()).starts_with(char::is_uppercase)).map(|(_, w)| plain(w));
        for name in names.filter(|n| n.chars().count() >= 3) {
            // Stutters come through as "G-Gemini".
            let name = name.rsplit('-').next().unwrap_or(&name).to_string();
            if there.iter().any(|t| has(t, &name)) || crate::instant::is_filler(&name) {
                continue;
            }
            let best = there.iter().map(|t| (alike(&name, t), t)).max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, there)) = best.filter(|b| b.0 >= NEAR) {
                let one = format!("\"{name}\" sounds like \"{}\"", cut(there, 40));
                if out.len() < 3 && !out.contains(&one) {
                    out.push(one);
                }
            }
        }
        out.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use glider_core::{Item, WindowInfo};

    use super::*;

    fn scene() -> Scene {
        let window = |app: &str, title: &str| WindowInfo { app: app.into(), title: title.into(), ..WindowInfo::default() };
        let tab = |name: &str| Item { kind: Kind::Tab, name: name.into(), enabled: true, ..Item::default() };
        Scene {
            window: Some(window("chrome", "Inbox (3) - me@example.com - Gmail - Google Chrome")),
            others: vec![window("notepad", "Untitled - Notepad"), window("excalidraw", "Excalidraw | Hand-drawn look")],
            items: vec![tab("Inbox (3) - me@example.com - Gmail"), tab("IPL 2026 results - ESPNcricinfo")],
            ..Scene::default()
        }
    }

    #[test]
    fn names_are_compared_by_their_sound() {
        for (a, b) in [("note pad", "notepad"), ("what's up", "whatsapp"), ("eggs calidraw", "excalidraw"), ("you tube", "youtube"), ("git hub", "github"), ("spotty fi", "spotify"), ("fotoshop", "photoshop"), ("dis cord", "discord")] {
            assert!(alike(a, b) >= SAME, "{a} {b} {}", alike(a, b));
        }
        for (a, b) in [("gemini", "gmail"), ("ipo", "ipl"), ("uber", "goober")] {
            assert!((NEAR..SAME).contains(&alike(a, b)), "{a} {b} {}", alike(a, b));
        }
        for (a, b) in [("spotify", "gmail"), ("notes", "chrome"), ("maya", "excel"), ("report", "reddit")] {
            assert!(alike(a, b) < NEAR, "{a} {b} {}", alike(a, b));
        }
    }

    #[test]
    fn only_a_clear_case_is_repaired_by_code() {
        let s = scene();
        assert_eq!(repaired("Open eggs calidraw.", &s).as_deref(), Some("open excalidraw"));
        assert_eq!(repaired("switch to the note bad window", &s).as_deref(), Some("switch to notepad window"));
        assert_eq!(repaired("open what's up", &s).as_deref(), Some("open whatsapp"));
        assert_eq!(repaired("open G-Gemini tab", &s).as_deref(), Some("open the gmail tab"));
        assert_eq!(repaired("Switch to the Gemini tab.", &s).as_deref(), Some("switch to the gmail tab"));
        for text in ["open Gemini", "open a new tab", "open the YouTube tab", "open the results tab", "open the banking tab", "close the Gemini tab", "open notepad", "open the last mail from Tom", "delete eggs calidraw", "close the note bad window", "open it", "go to the kitchen"] {
            assert_eq!(repaired(text, &s), None, "{text}");
        }
    }

    #[test]
    fn the_model_hears_what_sounds_alike() {
        let mut l = Learned::default();
        assert!(l.doubts("Open Chrome and open G-Gemini tab", &scene(), &[]).contains("\"gemini\" sounds like \"gmail\""));
        assert_eq!(l.doubts("Open the mail from Tom", &scene(), &[]), "");
        assert_eq!(l.learn("find out if the IPO trades have been done", "find out if the IPL trades have been done"), Some(("ipo".into(), "ipl".into())));
        assert_eq!(l.learn("open the red folder", "open the holiday folder"), None);
        assert!(l.doubts("show me the ipo table", &scene(), &[]).contains("\"ipo\" was \"ipl\" before"));
    }
}
