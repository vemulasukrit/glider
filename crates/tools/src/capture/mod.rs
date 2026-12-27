//! The "capture" tool: a photo of a part of the screen, a short film of it, or one look through the camera. What was
//! taken is a file, and lies on the clipboard too, so that Ctrl+V puts it into a mail or a document.

mod camera;
mod clip;
mod mf;
mod preview;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use glider_core::{Approval, Area, CallResult, Deck, Eyes, Look, LookAt, Risk, Stop, Tool};
use serde_json::{Value, json};

use crate::ask::Ask;
use crate::files::places;
use crate::{Answer, NOT_ASKED, clipboard, on_its_own_thread};

/// Seconds of film. Longer ones are too big for a mail, and Windows has a recorder for them.
const USUAL: f32 = 3.0;
const MOST: f32 = 60.0;

pub struct CaptureDeck {
    eyes: Arc<dyn Eyes>,
    /// The user has said yes to the camera since Glider was started.
    may_see: AtomicBool,
    /// The question was handed out.
    asked: AtomicBool,
}

impl CaptureDeck {
    pub fn new(eyes: Arc<dyn Eyes>) -> CaptureDeck {
        CaptureDeck { eyes, may_see: AtomicBool::new(false), asked: AtomicBool::new(false) }
    }
}

fn is_camera(input: &Value) -> bool {
    input["do"].as_str().is_some_and(|d| d.eq_ignore_ascii_case("camera"))
}

#[async_trait]
impl Deck for CaptureDeck {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool {
            name: "capture".into(),
            about: "photo: a sharp picture file of a part of the screen. clip: a short film of it. Both also lie on the clipboard, so ctrl+v attaches \
                    them. camera: you see what the user holds up or shows. Example: {\"do\":\"clip\",\"at\":\"14\",\"seconds\":3}"
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "do": {"type": "string", "enum": ["photo", "clip", "camera"]},
                    "at": {"type": "string", "description": "a number of the list, or @x,y,w,h in the last picture. Leave out for the whole screen"},
                    "seconds": {"type": "number", "description": "clip: 1 to 60"},
                    "name": {"type": "string", "description": "of the file"}
                },
                "required": ["do"]
            }),
        }]
    }

    async fn call(&self, _: &str, input: Value, stop: &Stop) -> CallResult {
        if is_camera(&input) {
            // Whoever forgets to ask gets nowhere. A no never comes here.
            if !self.may_see.load(Ordering::Relaxed) && !self.asked.swap(false, Ordering::Relaxed) {
                return failed(NOT_ASKED);
            }
            self.may_see.store(true, Ordering::Relaxed);
            let their_stop = stop.clone();
            let place = self.eyes.screens().into_iter().find(|s| s.main).map(|s| (s.work, s.scale)).unwrap_or((Area::new(0, 0, 1280, 720), 1.0));
            let (tell, hear) = std::sync::mpsc::channel();
            let answer = on_its_own_thread(stop, Duration::ZERO, move || {
                let picture = camera::look(place, &their_stop)?;
                let _ = tell.send(picture);
                Ok("This is what the camera sees. The picture is not kept.".into())
            });
            return match answer.await {
                Ok(text) => CallResult { text, picture: hear.try_recv().ok(), ..CallResult::default() },
                Err(why) => failed(&why),
            };
        }
        let (eyes, their_stop) = (self.eyes.clone(), stop.clone());
        match on_its_own_thread(stop, Duration::from_millis(25), move || take(&*eyes, &input, &their_stop)).await {
            Ok(text) => CallResult { text, ..CallResult::default() },
            Err(why) => failed(&why),
        }
    }

    /// The camera shows more than a screen. The user is asked once, and always sees what it sees.
    fn risk(&self, _: &str, input: &Value) -> Option<Approval> {
        if !is_camera(input) || self.may_see.load(Ordering::Relaxed) {
            return None;
        }
        self.asked.store(true, Ordering::Relaxed);
        Some(Approval { title: "Look through your camera?".into(), detail: "One picture, for Claude only.".into(), yes: "Yes".into(), risk: Risk::Security, area: None })
    }
}

fn failed(why: &str) -> CallResult {
    CallResult { text: why.into(), failed: true, ..CallResult::default() }
}

fn take(eyes: &dyn Eyes, input: &Value, stop: &Stop) -> Answer {
    let ask = Ask::read(input, "do");
    let what = ask.word(&["do", "action"]).unwrap_or_default().to_lowercase();
    let area = place(input).or_else(|| eyes.screens().iter().find(|s| s.main).map(|s| s.area)).ok_or("There is no screen.")?;
    if area.w < 8 || area.h < 8 {
        return Err("That place is too small.".into());
    }
    let name = ask.text(&["name", "title"]);
    match what.as_str() {
        "photo" | "screenshot" | "picture" => {
            let look = Look { at: LookAt::Area(area), max_w: area.w as u32, max_h: area.h as u32, sharp: true };
            let picture = eyes.look(&look).map_err(|e| format!("The screen could not be read: {e}"))?;
            let file = new_file(name.as_deref(), if picture.mime == "image/png" { "png" } else { "jpg" })?;
            std::fs::write(&file, &picture.bytes).map_err(|e| format!("The file could not be saved: {e}"))?;
            Ok(format!("{} ({} x {})", kept(file), picture.w, picture.h))
        }
        "clip" | "film" | "video" | "record" => {
            let seconds = input["seconds"].as_f64().or_else(|| input["seconds"].as_str()?.parse().ok()).map_or(USUAL, |s| s as f32).clamp(1.0, MOST);
            let file = new_file(name.as_deref(), "mp4")?;
            if let Err(why) = clip::film(area, seconds, &file, stop) {
                // Half a film opens nowhere.
                let _ = std::fs::remove_file(&file);
                return Err(why);
            }
            Ok(format!("{} ({seconds} s)", kept(file)))
        }
        _ => Err(format!("\"{what}\" is not something this tool does. Use photo, clip or camera.")),
    }
}

fn kept(file: PathBuf) -> String {
    let full = file.display().to_string();
    match clipboard::put_file(file) {
        Ok(_) => format!("Saved as {full}, and on the clipboard: ctrl+v attaches it"),
        Err(why) => format!("Saved as {full}. It is not on the clipboard: {why}"),
    }
}

/// The brain has turned the model's words into a part of the desktop.
fn place(input: &Value) -> Option<Area> {
    let n: Vec<i32> = input["area"].as_array()?.iter().filter_map(|n| n.as_i64().and_then(|n| n.try_into().ok())).collect();
    let [x, y, w, h] = n[..] else { return None };
    Some(Area::new(x, y, w, h))
}

/// A name that nothing has yet, in Pictures\Glider.
fn new_file(name: Option<&str>, kind: &str) -> Result<PathBuf, String> {
    let folder = places::pictures().ok_or("The folder for pictures is missing.")?.join("Glider");
    std::fs::create_dir_all(&folder).map_err(|e| format!("The folder for pictures cannot be used: {e}"))?;
    let clean: String = name.unwrap_or_default().chars().filter(|c| !c.is_control() && !"\\/:*?\"<>|".contains(*c)).take(60).collect();
    let clean = clean.trim().trim_end_matches('.').trim_end_matches(&format!(".{kind}")).to_string();
    let base = if clean.is_empty() { crate::win::now_as_name() } else { clean };
    let numbered = |n: u32| folder.join(if n < 2 { format!("{base}.{kind}") } else { format!("{base} {n}.{kind}") });
    (1..1000).map(numbered).find(|f| !f.exists()).ok_or_else(|| "Too many files have that name.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_and_new() {
        let f = new_file(Some("..\\..\\a: b?"), "png").unwrap();
        assert!(f.parent().unwrap().ends_with("Glider") && !f.exists(), "{f:?}");
        assert_eq!(f.extension().unwrap(), "png");
    }

    #[test]
    fn a_place_needs_four_numbers() {
        assert_eq!(place(&json!({"area": [1, 2, 30, 40]})), Some(Area::new(1, 2, 30, 40)));
        assert_eq!(place(&json!({"area": [1, 2]})), None);
        assert_eq!(place(&json!({"at": "14"})), None);
    }

    /// Films a real corner of this screen for a second. Nothing of it is looked at, only how long it is.
    #[test]
    #[ignore = "reads the real screen"]
    fn a_film_can_be_played() {
        let file = std::env::temp_dir().join(format!("glider-clip-{}.mp4", std::process::id()));
        let began = std::time::Instant::now();
        clip::film(Area::new(0, 0, 641, 361), 1.0, &file, &Stop::new()).unwrap();
        assert!(began.elapsed() < Duration::from_secs(4), "{:?}", began.elapsed());
        let (w, h, seconds) = clip::about(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        assert!((w, h) == (640, 360) && (0.8..1.3).contains(&seconds), "{w} x {h}, {seconds} s");
    }
}
