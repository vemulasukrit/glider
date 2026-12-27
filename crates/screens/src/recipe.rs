//! A picture that comes from an idea, not from a photo. The model describes the scene
//! as a recipe and Glider paints it with its own brush. The recipe costs only its words.
//! There are two kinds: an SVG (shapes, soft edges, textures) for flat things, and a scene
//! in lines of words, which `glider_artist` builds and lights, for everything with depth.

use tiny_skia::{Pixmap, PremultipliedColorU8, Transform};

/// Most pixels along the longer side. The brush cannot show more than the screen.
const LONGEST: f32 = 1600.0;

pub use glider_core::HOW_TO_DRAW as HOW;
/// All words of the scene language, about 1,100 tokens. `HOW` has only the most useful ones.
pub use glider_artist::HOW as HOW_SCENE;

/// Cooks a recipe into pixels of at most the size it will have on the screen.
pub fn cook(answer: &str, wide: f32, tall: f32) -> Result<Pixmap, String> {
    match only_scene(answer) {
        Some(scene) => paint_scene(scene, wide, tall).map(|(picture, _)| picture),
        None => cook_svg(answer, wide, tall),
    }
}

/// Paints a scene text. Also returns what the painter did not understand and what nobody
/// can see in the picture, so that the model can put it right.
pub fn paint_scene(scene: &str, wide: f32, tall: f32) -> Result<(Pixmap, Vec<String>), String> {
    let k = (LONGEST / wide.max(tall).max(1.0)).min(1.0);
    let p = glider_artist::paint(scene, (wide * k).round() as u32, (tall * k).round() as u32)?;
    let mut out = Pixmap::new(p.wide, p.tall).ok_or("the picture has no size")?;
    for (to, from) in out.pixels_mut().iter_mut().zip(p.rgba.chunks_exact(4)) {
        // Always opaque, so the colours need no change.
        *to = PremultipliedColorU8::from_rgba(from[0], from[1], from[2], 255).ok_or("a colour does not fit")?;
    }
    Ok((out, p.warnings))
}

fn cook_svg(answer: &str, wide: f32, tall: f32) -> Result<Pixmap, String> {
    let svg = only_svg(answer).ok_or("there is no picture in the answer")?;
    // A recipe may not reach for files on this PC, whatever it says.
    let nothing = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _, _| None), resolve_string: Box::new(|_, _, _| None) },
    };
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), &nothing).map_err(|e| format!("the picture does not read: {e}"))?;
    let size = tree.size();
    let k = (wide / size.width()).min(tall / size.height()).min(LONGEST / size.width().max(size.height()));
    let (w, h) = ((size.width() * k).round() as u32, (size.height() * k).round() as u32);
    let mut out = Pixmap::new(w, h).ok_or("the picture has no size")?;
    resvg::render(&tree, Transform::from_scale(w as f32 / size.width(), h as f32 / size.height()), &mut out.as_mut());
    Ok(out)
}

/// Models like to put words or code fences around what they were asked for.
fn only_svg(answer: &str) -> Option<&str> {
    let from = answer.find("<svg")?;
    let to = answer.rfind("</svg>")? + "</svg>".len();
    answer.get(from..to)
}

/// The lines of a scene: everything if there is no SVG at all, or what stands between
/// `<svg scene>` and `</svg>`. The part that thinks hands on only what has these two marks.
fn only_scene(answer: &str) -> Option<&str> {
    if !answer.contains("<svg") {
        return Some(answer);
    }
    let svg = only_svg(answer)?;
    let inside = svg[svg.find('>')? + 1..].strip_suffix("</svg>")?;
    // An SVG has tags inside, a scene has only words.
    (!inside.contains('<') && !inside.trim().is_empty()).then_some(inside)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_in_words_is_painted_with_and_without_its_marks() {
        let scene = "picture 2:1 seed 2\ntime day\nground grass\npart ball paint #c02020\n  ball 0 1 0 1\n";
        let bare = cook(scene, 120.0, 120.0).unwrap();
        let marked = cook(&format!("Here it is.\n<svg scene>\n{scene}</svg>\nDone."), 120.0, 120.0).unwrap();
        assert_eq!((bare.width(), bare.height()), (120, 60));
        assert!(bare.data() == marked.data(), "the marks changed the picture");
        let middle = bare.pixel(60, 30).unwrap();
        assert!(middle.red() > middle.green() * 2, "no red ball in the middle: {middle:?}");
    }

    #[test]
    fn the_scene_in_the_instruction_is_understood() {
        let example = HOW.split("<svg scene>").last().and_then(|t| t.split("</svg>").next()).unwrap();
        let (_, notes) = paint_scene(example, 90.0, 60.0).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert!(HOW.len() / 4 <= 320, "{} tokens", HOW.len() / 4);
    }

    #[test]
    fn words_around_the_picture_do_not_matter_and_it_fits_the_place() {
        let p = cook("Sure!\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 40 20\"><rect width=\"40\" height=\"20\" fill=\"#f00\"/></svg>\nDone.", 400.0, 400.0).unwrap();
        assert_eq!((p.width(), p.height()), (400, 200));
        assert_eq!(p.data()[..4], [255, 0, 0, 255]);
    }

    #[test]
    fn an_answer_without_a_picture_is_an_error_not_a_crash() {
        assert!(cook("I cannot draw that.", 100.0, 100.0).is_err());
        assert!(cook("<svg><rect</svg>", 100.0, 100.0).is_err());
    }
}
