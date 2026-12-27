//! Glider's own pictures. No image model: the thinking model builds the place in code, Glider's light engine takes the
//! photo of it, the model looks at the photo, says what gives it away and puts it right. The user sees every version.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use glider_core::{Chat, Imagine, Input, Picture, Setup, Drafts, Stop, Wanted, picture_of};
use glider_light::{HOW, Light, Quality, SCENES, develop, ev};

type Open = Arc<dyn Fn(Setup) -> Result<Box<dyn Chat>, glider_core::ChatError> + Send + Sync>;

/// First a quick rough version, so there is something to see, then the real one, then it corrects itself twice.
const LOOKS: usize = 3;
const ROUGH: &str = "First only the rough scene, at most 60 lines, quickly and without thinking long: camera, lens, sun, sky, ground, the thing itself as a few simple bodies \
                     in true proportions and colours, the large things around it. No detail yet, but view and light as they shall stay.";
/// Scenes that do not compile are sent back so often.
const REPAIRS: usize = 4;
const CHANGES: &str = "Answer only with changes, each as\n<<<<\nexact old lines\n====\nnew lines\n>>>>\nor with the whole scene in ```hlsl if most of it changes.";

pub struct Maker {
    chat: Open,
    setup: Setup,
    folder: PathBuf,
    /// The scene behind the last picture. To change a picture is to change its scene.
    last: Mutex<Option<String>>,
}

impl Maker {
    pub fn new(chat: Open, model: String) -> Maker {
        let setup = Setup { model, system: HOW.into(), effort: glider_core::Effort::Low, max_output: 32_000, ..Setup::default() };
        Maker { chat, setup, folder: glider_core::paths::file("scenes"), last: Mutex::default() }
    }

    /// The scene made earlier that has most in common with the wish. It shows how such things were built when it went well.
    fn learned(&self, wish: &str) -> Option<String> {
        let mine = words_of(wish);
        let common = |name: &str| words_of(name).iter().filter(|w| mine.contains(w)).count();
        let own = std::fs::read_dir(&self.folder).into_iter().flatten().flatten().map(|f| (common(f.file_name().to_string_lossy().trim_end_matches(".hlsl")), f.path())).filter(|(same, _)| *same >= 2).max_by_key(|(same, _)| *same);
        if let Some(scene) = own.and_then(|(_, path)| std::fs::read_to_string(path).ok()) {
            return Some(scene);
        }
        // The first one Glider came with that has anything in common. The thing itself counts more than the place: cars come last in the list.
        SCENES.iter().map(|(name, scene)| (common(name), scene)).filter(|(same, _)| *same > 0).max_by_key(|(same, _)| *same).map(|(_, scene)| scene.to_string())
    }

    fn remember(&self, wish: &str, scene: &str) {
        let name: String = words_of(wish).into_iter().take(12).collect::<Vec<_>>().join(" ");
        let _ = std::fs::create_dir_all(&self.folder);
        let _ = std::fs::write(self.folder.join(format!("{name}.hlsl")), scene);
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(scene.into());
    }
}

fn words_of(text: &str) -> Vec<String> {
    const EMPTY: [&str; 14] = ["with", "from", "that", "this", "into", "over", "under", "near", "photo", "picture", "lens", "real", "light", "very"];
    let mut all: Vec<String> = Vec::new();
    for w in text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 3 && !EMPTY.contains(w)) {
        if !all.iter().any(|a| a == w) {
            all.push(w.into());
        }
    }
    all
}

/// Takes the answer into the scene. Returns the changes whose old lines were not found exactly once.
fn take(scene: &mut String, answer: &str) -> Vec<String> {
    if let Some(whole) = answer.split_once("```").and_then(|(_, r)| r.split_once('\n')).and_then(|(_, r)| r.split("```").next()) {
        *scene = whole.to_string();
        return Vec::new();
    }
    let mut lost = Vec::new();
    for part in answer.split("<<<<\n").skip(1) {
        let Some((old, new)) = part.split(">>>>").next().and_then(|p| p.split_once("\n====\n")) else { continue };
        let new = new.strip_suffix('\n').unwrap_or(new);
        if !old.is_empty() && scene.matches(old).count() == 1 {
            *scene = scene.replacen(old, new, 1);
        } else {
            lost.push(old.chars().take(80).collect());
        }
    }
    lost
}

/// One photo. Heavy, so it runs beside everything else. `Err` holds what the compiler said.
async fn photo(scene: &str, shape: f32, wide: u32, rays: u32, stop: &Stop) -> Result<Picture, String> {
    let (scene, stop) = (scene.to_string(), stop.clone());
    let shape = if shape > 0.0 { shape.clamp(0.5, 2.4) } else { 16.0 / 9.0 };
    tokio::task::spawn_blocking(move || {
        let points = (wide * wide * 9 / 16) as f32;
        let (w, h) = (((points * shape).sqrt() as u32).next_multiple_of(8), ((points / shape).sqrt() as u32).next_multiple_of(8));
        let since = std::time::Instant::now();
        // A picture with a few rays less is better than one that never comes.
        let raw = Light::new().and_then(|l| l.render(&scene, Quality { w, h, rays, bounces: 4 }, |_| !stop.is_cancelled() && since.elapsed().as_secs() < 45)).map_err(|e| format!("{e:#}"))?;
        let png = develop(&raw, ev(&scene), 1.0).and_then(|p| p.encode_png().ok()).ok_or("the photo could not be developed")?;
        picture_of(&png).ok_or_else(|| "the photo is damaged".into())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[async_trait]
impl Imagine for Maker {
    async fn make(&self, wanted: Wanted, show: &Drafts<'_>, stop: &Stop) -> Result<Picture, String> {
        let mut chat = (self.chat)(self.setup.clone()).map_err(|e| format!("nobody can think of a picture now: {e}"))?;
        let mut scene = String::new();
        let mut ask: Vec<Input> = wanted.study.iter().cloned().map(Input::Picture).collect();
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let looks = match (&wanted.change, last) {
            (Some((old, part)), Some(own)) => {
                let place = part.map(|p| format!(" It is about the part from {:.0} % to {:.0} % of the width and {:.0} % to {:.0} % of the height.", p[0] * 100.0, (p[0] + p[2]) * 100.0, p[1] * 100.0, (p[1] + p[3]) * 100.0)).unwrap_or_default();
                ask.push(Input::Picture(old.clone()));
                ask.push(Input::Text(format!("This photo was taken of this scene:\n```hlsl\n{own}\n```\nChange only this: {}.{place} Everything else stays exactly as it is, the camera too. {CHANGES}", wanted.what)));
                scene = own;
                // One answer is enough for a change.
                0
            }
            (Some(_), None) => return Err("this picture was not built by Glider, so it has no scene that could be changed".into()),
            (None, _) => {
                if !wanted.study.is_empty() {
                    ask.push(Input::Text("These pictures are only for studying how the thing is built. Take another view, place and light.".into()));
                }
                let before = self.learned(&wanted.what).map(|s| format!("\nThis scene came out well. Learn from how it is built and take over the parts that fit, but the place, the view, the light and the thing itself come from the wish:\n```hlsl\n{s}\n```")).unwrap_or_default();
                ask.push(Input::Text(format!("The wish: {}{before}\n\n{ROUGH}", wanted.what)));
                LOOKS
            }
        };
        let mut best: Option<(Picture, String)> = None;
        let mut round = 0;
        let mut repairs = 0;
        loop {
            let answer = match chat.turn(std::mem::take(&mut ask), &mut |_| {}, stop).await {
                Ok(r) => r.text,
                Err(e) if best.is_none() => return Err(e.to_string()),
                Err(_) => break,
            };
            let lost = take(&mut scene, &answer);
            let is_last = round == looks;
            let is_rough = round == 0 && looks == LOOKS;
            let (wide, rays) = if is_last { (1440, 48) } else if is_rough { (800, 6) } else { (960, 10) };
            if looks == 0
                && let Ok(p) = photo(&scene, wanted.shape, 960, 6, stop).await
            {
                show(&p);
            }
            match photo(&scene, wanted.shape, wide, rays, stop).await {
                Ok(_) if stop.is_cancelled() => return Err("stopped".into()),
                Ok(p) => {
                    glider_core::trail::note(&format!("own picture, version {}", round + 1));
                    show(&p);
                    best = Some((p.clone(), scene.clone()));
                    if is_last {
                        break;
                    }
                    let lost = if lost.is_empty() { String::new() } else { format!(" These changes were lost, their old lines were not there exactly once: {}.", lost.join(" | ")) };
                    let next = if is_rough {
                        format!(
                            "This is the photo of your rough scene. Correct view, proportions and light if they are not good yet. Now write the whole real scene, complete and thorough, with \
                             everything that makes it a photo: {}. Answer with the whole scene in ```hlsl.",
                            wanted.what
                        )
                    } else {
                        format!(
                            "This is your photo. Compare it, part by part, with a real photo of this: {}. Find the five things that give it away most (form and proportions \
                             first, then what is missing, then material and light) and put them right thoroughly.{lost} {CHANGES}",
                            wanted.what
                        )
                    };
                    ask = vec![Input::Picture(p), Input::Text(next)];
                    round += 1;
                }
                Err(_) if repairs == REPAIRS && best.is_some() => break,
                Err(why) if repairs == REPAIRS => return Err(format!("the scene does not work: {}", why.lines().next().unwrap_or_default())),
                Err(why) => {
                    repairs += 1;
                    ask = vec![Input::Text(format!("It does not compile:\n{why}\n{CHANGES}"))];
                }
            }
        }
        let (mut picture, scene) = best.ok_or("no picture came out")?;
        // The last version did not work out: the one before it, in full quality.
        if picture.w * picture.h < 1_000_000
            && let Ok(p) = photo(&scene, wanted.shape, 1440, 48, stop).await
        {
            show(&p);
            picture = p;
        }
        self.remember(&wanted.what, &scene);
        Ok(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_go_into_the_scene() {
        let mut s = "a\nb\nc\nb2\n".to_string();
        assert!(take(&mut s, "<<<<\na\nb\n====\nA\n>>>>\n<<<<\nc\n====\nC\nD\n>>>>").is_empty());
        assert_eq!(s, "A\nC\nD\nb2\n");
        assert_eq!(take(&mut s, "<<<<\nnot there\n====\nx\n>>>>"), ["not there"]);
        take(&mut s, "Here:\n```hlsl\nnew\n```\n");
        assert_eq!(s, "new\n");
    }

    #[test]
    fn a_wish_like_an_earlier_one_finds_its_scene() {
        let dir = std::env::temp_dir().join(format!("glider-scenes-{}", std::process::id()));
        let mut m = Maker::new(Arc::new(|_| Err(glider_core::ChatError::Other("no".into()))), "x".into());
        m.folder = dir.clone();
        m.remember("Photo of a red Ferrari on a desert highway", "car");
        assert_eq!(m.learned("a blue ferrari on a highway in Norway").as_deref(), Some("car"));
        assert_eq!(m.learned("a cat on a sofa"), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
