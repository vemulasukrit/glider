//! "Turn on dark mode", "a bit louder", "brightness to 40": the small controls of the PC, for the tool "pc".
//! Code understands them, so they happen the moment they are said. Who speaks of the dark mode of a website or
//! the sound of a video says more words than these, and then the model reads them.

use serde_json::{Value, json};

const ON: [&str; 9] = ["on", "enable", "activate", "start", "use", "make", "go", "want", "chalu"];
const OFF: [&str; 7] = ["off", "disable", "deactivate", "stop", "kill", "remove", "band"];
const SMALL: [&str; 27] = [
    "turn", "switch", "set", "put", "change", "the", "my", "to", "it", "mode", "theme", "windows", "computer", "laptop", "pc", "a", "into", "back", "again", "for", "is", "of", "this", "system", "in", "do", "karo",
];

/// What to ask of the tool. `words` are in small letters, without "please" and the like.
pub fn knob(words: &str) -> Option<Value> {
    let words = words.replace("wi fi", "wifi").replace("wi-fi", "wifi").replace("blue tooth", "bluetooth").replace('%', " percent");
    let all: Vec<&str> = words.split(' ').filter(|w| !w.is_empty()).collect();
    if all.len() > 9 {
        return None;
    }
    switch(&all).or_else(|| level(&all))
}

fn switch(all: &[&str]) -> Option<Value> {
    let has = |list: &[&str]| all.iter().any(|w| list.contains(w));
    let only = |noun: &str| all.iter().all(|w| *w == noun || ON.contains(w) || OFF.contains(w) || SMALL.contains(w));
    let off = has(&OFF);
    let is_said = off || has(&["on", "enable", "activate", "chalu"]);
    for (noun, name) in [("bluetooth", "bluetooth"), ("wifi", "wifi")] {
        if has(&[noun]) && only(noun) && is_said {
            return Some(json!({"do": name, "to": if off { "off" } else { "on" }}));
        }
    }
    // "Dark" alone, or "make it dark", may be about a picture.
    let is_mode = has(&["mode", "theme"]) || matches!(all, ["go", "dark"]);
    let (dark, light) = (has(&["dark"]), has(&["light"]));
    if is_mode && dark != light && only(if dark { "dark" } else { "light" }) {
        return Some(json!({"do": "dark", "to": if dark != off { "on" } else { "off" }}));
    }
    None
}

fn level(all: &[&str]) -> Option<Value> {
    const UP: [&str; 9] = ["up", "louder", "brighter", "increase", "raise", "higher", "more", "boost", "badhao"];
    const DOWN: [&str; 13] = ["down", "quieter", "softer", "dimmer", "darker", "dim", "lower", "decrease", "reduce", "less", "kam", "ghatao", "drop"];
    const SOUND: [&str; 5] = ["volume", "sound", "louder", "quieter", "awaaz"];
    const LIGHT: [&str; 5] = ["brightness", "brighter", "dimmer", "dim", "roshni"];
    const REST: [&str; 27] = [
        "turn", "set", "put", "make", "the", "my", "to", "it", "at", "by", "percent", "a", "bit", "little", "lot", "much", "screen", "computer", "laptop", "pc", "of", "this", "again", "way", "all", "level", "change",
    ];
    const ENDS: [&str; 10] = ["max", "maximum", "full", "min", "minimum", "half", "zero", "lowest", "highest", "loudest"];
    let has = |list: &[&str]| all.iter().any(|w| list.contains(w));
    let numbers: Vec<u8> = all.iter().filter_map(|w| number(w)).collect();
    let is_known = |w: &&str| [&UP[..], &DOWN, &SOUND, &LIGHT, &REST, &ENDS].iter().any(|l| l.contains(w)) || number(w).is_some();
    let what = match (has(&SOUND), has(&LIGHT)) {
        (true, false) => "volume",
        (false, true) => "brightness",
        _ => return None,
    };
    // "The volume" and "the sound of the sea" order nothing.
    if !all.iter().all(is_known) || numbers.len() > 1 {
        return None;
    }
    let (up, down) = (has(&UP), has(&DOWN));
    let (most, least) = (has(&["max", "maximum", "full", "highest", "loudest"]), has(&["min", "minimum", "zero", "lowest"]));
    let sign = if up { '+' } else { '-' };
    let to = match numbers[..] {
        // "Down to 20" is 20, "down by 20" is 20 less.
        [n] if (up || down) && has(&["by"]) => format!("{sign}{n}"),
        [n] => n.to_string(),
        _ if most || (up && has(&["all"])) => "100".into(),
        _ if least || (down && has(&["all"])) => "0".into(),
        _ if has(&["half"]) => "50".into(),
        _ if up != down => {
            let step = match (has(&["bit", "little"]), has(&["lot", "much", "way"])) {
                (true, _) => 6,
                (_, true) => 30,
                _ if what == "brightness" => 20,
                _ => 10,
            };
            format!("{sign}{step}")
        }
        _ => return None,
    };
    // Nobody wants to look at a black screen.
    let to = if what == "brightness" && to == "0" { "5".into() } else { to };
    Some(json!({"do": what, "to": to}))
}

fn number(word: &str) -> Option<u8> {
    const TENS: [(&str, u8); 12] = [("ten", 10), ("twenty", 20), ("thirty", 30), ("forty", 40), ("fifty", 50), ("sixty", 60), ("seventy", 70), ("eighty", 80), ("ninety", 90), ("hundred", 100), ("five", 5), ("fifteen", 15)];
    TENS.iter().find(|(w, _)| *w == word).map(|(_, n)| *n).or_else(|| word.parse().ok()).filter(|n| *n <= 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_controls_need_no_model() {
        for (words, does, to) in [
            ("turn on dark mode", "dark", "on"),
            ("dark mode", "dark", "on"),
            ("switch to dark mode", "dark", "on"),
            ("turn dark mode off", "dark", "off"),
            ("switch to light mode", "dark", "off"),
            ("turn off light mode", "dark", "on"),
            ("turn off bluetooth", "bluetooth", "off"),
            ("turn the wi-fi on", "wifi", "on"),
            ("enable bluetooth", "bluetooth", "on"),
            ("volume 30", "volume", "30"),
            ("set the volume to 30 percent", "volume", "30"),
            ("turn the volume down", "volume", "-10"),
            ("turn the volume up a bit", "volume", "+6"),
            ("lower the volume by 20", "volume", "-20"),
            ("turn the volume down to twenty", "volume", "20"),
            ("make it louder", "volume", "+10"),
            ("full volume", "volume", "100"),
            ("brightness to 40%", "brightness", "40"),
            ("make the screen brighter", "brightness", "+20"),
            ("dim the screen a little", "brightness", "-6"),
            ("turn the brightness all the way down", "brightness", "5"),
        ] {
            assert_eq!(knob(words), Some(json!({"do": does, "to": to})), "{words}");
        }
        for words in ["turn on dark mode in gmail", "bluetooth", "open bluetooth settings", "make it dark", "make the title brighter", "the volume", "turn it down", "volume of the video to 30", "connect my bluetooth headphones", "lower the price to 20", "light"] {
            assert_eq!(knob(words), None, "{words}");
        }
    }
}
