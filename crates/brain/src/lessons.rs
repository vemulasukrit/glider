//! How to explain something with pictures.

use glider_core::Scene;

use crate::words::plain;

/// How to explain something. Not in the fixed prompt, because most wishes are none of this.
pub const LESSON: &str = "LESSON: explain it with draw on your own canvas. A white sheet is on the screen already. Do not plan, write the first line at once: the drawing grows while you write. Never paint for this, also if it \
should look realistic: then draw it like a textbook plate, with true proportions, shading, metal, fluids. Not with words alone. Write 4 to 7 draw blocks one after another, without a place, all with the same viewBox=\"0 0 1600 900\": \
they become one big picture.\n\
The sheet: title at x 60 y 70, font 40 bold, no other words above y 110. The thing itself is large in the middle, x 440 to 1160, y 130 to 860. Captions left at x 60 and right at x 1200, at most 360 wide, five on each side, at y 170, 310, 450, 590, 730: \
a badge (circle r 18, white number in it), beside it the name in bold 24, below it one or two lines of 20 with at most 32 letters each. The same badge sits on the part itself, so no lines go across the picture.\n\
First block: the title and the biggest shapes. Then block by block one part after the other, the way a good teacher tells it: first its shapes, then its badge and caption. Nothing may cover a caption or a badge: later shapes stay clear of them. Be right in the subject: every part \
that matters, real names, real numbers, arrows for what flows where, one colour for one thing. Last line: say with one sentence and what you could go into next.";
pub const LESSON_AGAIN: &str = "LESSON: as before, draw blocks on your own canvas, never paint. Same subject: add to the sheet. Another one: first cover it, rect 0 0 1600 900 rx 22 fill #fdfdfb";
/// The first thing on the screen, before any model has said a word.
pub const SHEET: &str = "<svg viewBox=\"0 0 1600 900\"><rect x=\"0\" y=\"0\" width=\"1600\" height=\"900\" rx=\"22\" fill=\"#fdfdfb\"/></svg>";

/// "Explain it in the whiteboard", "draw it here": he named a program that is open, or this one, so it is drawn there.
pub fn draws_there(said: &str, scene: &Scene) -> bool {
    let words = plain(said);
    let own = |w: &str| ["your own", "your canvas", "own canvas"].iter().any(|o| w.contains(o));
    if own(&words) {
        return false;
    }
    let all: Vec<&str> = words.split(' ').collect();
    let names: Vec<String> = scene.window.iter().chain(&scene.others).flat_map(|w| [plain(&w.title), plain(&w.app)]).collect();
    let is_open = |w: &&str| w.len() > 3 && names.iter().any(|n| n.split(' ').any(|x| x == *w));
    let after = |at: usize| all[at + 1..].iter().take(4).any(is_open) || all.get(at + 1).is_some_and(|w| ["here", "this"].contains(w));
    all.last() == Some(&"here") || all.iter().enumerate().any(|(at, w)| ["in", "into", "on", "inside", "with", "using", "open", "to"].contains(w) && after(at))
}

/// The user wants to understand something. "How do I send this?" is not that: then he is shown where to press.
pub fn is_lesson(said: &str) -> bool {
    const WORDS: [&str; 14] =
        ["explain", "explanation", "visualize", "visualise", "visualization", "visualisation", "lecture", "lesson", "diagram", "teach", "samjhao", "samjha", "sikhao", "canvas"];
    let words = plain(said);
    if ["how to ", "how do i ", "how can i ", "clear ", "erase ", "remove ", "delete ", "close "].iter().any(|w| format!("{words} ").contains(w)) {
        return false;
    }
    // Who wants it short, or in words, wants no sheet full of them.
    const SHORT: [&str; 11] = ["one line", "one sentence", "a sentence", "two sentences", "one word", "few words", "in short", "shortly", "briefly", "quickly", "just tell"];
    if SHORT.iter().any(|w| words.contains(w)) && !["draw", "canvas", "diagram", "visual"].iter().any(|w| words.contains(w)) {
        return false;
    }
    let all: Vec<&str> = words.split(' ').collect();
    all.iter().any(|w| WORDS.contains(w)) || all.contains(&"how") && all.iter().any(|w| ["work", "works", "working", "made", "happens", "happen"].contains(w)) && !words.starts_with("how are")
}

#[cfg(test)]
mod tests {
    use glider_core::WindowInfo;

    use super::*;

    #[test]
    fn whoever_wants_to_understand_gets_a_drawing() {
        for text in [
            "draw a complete visualization of how a rocket engine works and how many types of rocket engines there are",
            "I want visual explanation",
            "I want you to use your own canvas and draw like a realistic picture",
            "use the canvas to teach me the complete explanation",
            "how does a jet engine work",
            "quickly draw me a diagram of a heat pump",
        ] {
            assert!(is_lesson(text), "{text}");
        }
        for text in ["teach me how to use Blender", "how do I export this", "clear the canvas", "paint a cat", "send the mail to Tom", "how is the weather", "work on this", "explain in one line how a heat pump works", "briefly explain this page"] {
            assert!(!is_lesson(text), "{text}");
        }
    }

    #[test]
    fn it_is_drawn_where_he_says() {
        let window = |title: &str, app: &str| WindowInfo { title: title.into(), app: app.into(), ..WindowInfo::default() };
        let scene = Scene { window: Some(window("Plonkboard - my sketches", "browser")), others: vec![window("Letter", "scribe")], ..Scene::default() };
        for text in ["explain how a pump works in plonkboard", "teach me this and draw it here", "draw a diagram of it into scribe"] {
            assert!(draws_there(text, &scene), "{text}");
        }
        for text in ["explain how a pump works", "use your own canvas in plonkboard", "teach me how a heart works"] {
            assert!(!draws_there(text, &scene), "{text}");
        }
    }
}
