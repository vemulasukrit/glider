//! Glider's own picture maker. No image model: a scene is written as shapes, materials, a camera and a sun,
//! and the real way of light through it is worked out on the graphics chip of this PC.

mod develop;
mod gpu;

pub use develop::develop;
pub use gpu::{Light, Raw};

/// How much work goes into a picture.
#[derive(Clone, Copy, Debug)]
pub struct Quality {
    pub w: u32,
    pub h: u32,
    /// Rays for every point.
    pub rays: u32,
    /// How often light may bounce.
    pub bounces: u32,
}

const BEFORE: &str = include_str!("before.hlsl");
/// What a thinking model must know to build a scene.
pub const HOW: &str = include_str!("how.md");
/// Scenes that came out well, with what is in them. They show how such things are built.
pub const SCENES: [(&str, &str); 6] = [
    ("meadow grass field lawn garden park forest woods firs trees tree leaves hills mountains countryside farm", include_str!("../scenes/meadow.hlsl")),
    ("boat wooden rowing lake shore beach coast pebbles stones water river sea ocean island mist morning", include_str!("../scenes/boat.hlsl")),
    ("cat kitten dog puppy animal animals horse lion tiger fox bear rabbit fur window windowsill room indoor inside", include_str!("../scenes/cat.hlsl")),
    ("lighthouse storm sea waves ocean coast cliff cliffs rocks rocky spray rain fog tower ship house", include_str!("../scenes/lighthouse.hlsl")),
    ("road highway street asphalt desert sand dunes poles", include_str!("../scenes/road.hlsl")),
    ("car cars ferrari audi porsche bmw tesla lamborghini mustang sports vehicle truck wheels", include_str!("../scenes/car.hlsl")),
];
const AFTER: &str = include_str!("after.hlsl");

/// The whole program for one scene. `#line` makes the compiler count the lines of the scene, so its errors can be put right.
fn program(scene: &str, bounces: u32) -> String {
    let own = |name: &str, plain: &str| if scene.contains(&format!("define {name}")) { String::new() } else { format!("#define {name} {plain}\n") };
    format!(
        "{BEFORE}\n#line 1 \"scene\"\n{scene}\n#line 1 \"engine\"\n#define BOUNCES {bounces}\n{}{}{}{AFTER}",
        own("STEPS", "900"),
        own("PACE", "0.85"),
        own("TOP", "2000.0")
    )
}

/// `#define EV 0.5` in a scene: how much brighter than the automatic exposure.
pub fn ev(scene: &str) -> f32 {
    scene.lines().filter_map(|l| l.trim().strip_prefix("#define EV ")).filter_map(|v| v.split_whitespace().next()?.trim_matches(['(', ')', 'f']).parse().ok()).next_back().unwrap_or(0.0f32).clamp(-4.0, 4.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// They are what every new picture learns from, so they must work with the engine as it is now.
    #[test]
    fn all_scenes_that_came_along_give_a_picture() {
        let light = Light::new().unwrap();
        for (name, scene) in SCENES {
            let raw = light.render(scene, Quality { w: 128, h: 72, rays: 2, bounces: 3 }, |_| true).unwrap_or_else(|e| panic!("{name}: {e:#}"));
            let photo = develop(&raw, ev(scene), 1.0).unwrap();
            let mean = photo.data().iter().step_by(4).map(|v| u64::from(*v)).sum::<u64>() / (128 * 72);
            assert!((25..225).contains(&mean), "{name}: brightness {mean}");
        }
    }

    #[test]
    fn a_mistake_is_told_with_its_line_in_the_scene() {
        let e = Light::new().unwrap().render("#define CAM float3(0,1,0)\n#define LOOK float3(0,1,5)\nfloat2 map(float3 p) { return wrong(p); }\nMat mat(float i, float3 p, float3 n) { return matte(0.5, 0.5); }", Quality { w: 64, h: 64, rays: 1, bounces: 1 }, |_| true).err().unwrap();
        assert!(format!("{e:#}").contains("scene(3"), "{e:#}");
    }
}
