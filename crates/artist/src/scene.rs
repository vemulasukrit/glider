//! What a picture is made of, as plain data. `words` fills it in, the other parts paint it.

use crate::math::{Place, Turn, V3};

/// Hard limits. Whatever a text asks for, a picture never costs more than this.
pub const MOST_TEXT: usize = 96 * 1024;
pub const MOST_SHAPES: usize = 6000;
pub const MOST_PARTS: usize = 500;
pub const MOST_STEPS: usize = 30_000;
pub const MOST_REPEATS: usize = 800;
pub const MOST_LINES: usize = 600;
/// Hairs painted as whiskers, trees, tints and creases of one part, and strokes in a whole picture.
pub const MOST_WHISKERS: usize = 1500;
pub const MOST_TREES: usize = 240;
pub const MOST_TINTS: usize = 24;
pub const MOST_CREASES: usize = 64;
pub const MOST_STROKES: usize = 700_000;
pub const MOST_LAMPS: usize = 8;
/// Lamps that are written down and lamps that glowing things add by themselves.
pub const ALL_LAMPS: usize = 14;
pub const MOST_SCATTER: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Paint,
    Fur,
    /// The hair of people: locks that lie over each other.
    Hair,
    Feathers,
    Skin,
    Scales,
    Bark,
    Leaves,
    Wood,
    Stone,
    Brick,
    Tiles,
    Metal,
    Glass,
    Cloth,
    Clay,
    Wet,
    Snow,
    Glow,
    Eye,
    /// The pane of a window with a room behind it that is only imagined.
    Room,
}

/// What can be seen through a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Inside {
    Shop,
    Home,
    Dark,
}

/// A window pane and the room behind it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub wide: f32,
    pub high: f32,
    pub inside: Inside,
}

/// How an eyeball looks. The eye looks towards +z of its own frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub iris: V3,
    /// Size of the coloured ring, 0 to 1 of the ball.
    pub wide: f32,
    pub slit: bool,
    pub white: V3,
    /// Edges of the lids in radii of the ball: they shade the ball and wet its rim.
    pub up: f32,
    pub down: f32,
}

/// What a part is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct Stuff {
    pub kind: Kind,
    pub ink: V3,
    pub ink2: Option<V3>,
    /// Length of hair, feathers or leaves. 0 = chosen by size.
    pub long: f32,
    /// 0 = lies flat, 1 = stands out.
    pub fluff: f32,
    pub curl: f32,
    pub gloss: f32,
    pub rust: f32,
    /// Size of the texture. 0 = chosen by size.
    pub grain: f32,
    /// Strength of the relief, 1 = usual.
    pub bump: f32,
    pub lumpy: (f32, f32),
    /// Light that shines through thin places.
    pub glow: f32,
    /// How bright a glowing thing is. 1 = just its colour, 3 = white-hot in the middle.
    pub power: f32,
    pub comb: Option<V3>,
    pub eye: Option<Eye>,
    pub room: Option<Room>,
}

impl Stuff {
    pub fn new(kind: Kind, ink: V3) -> Stuff {
        Stuff {
            kind,
            ink,
            ink2: None,
            long: 0.0,
            fluff: 0.3,
            curl: 0.0,
            gloss: -1.0,
            rust: 0.0,
            grain: 0.0,
            bump: 1.0,
            lumpy: (0.0, 1.0),
            glow: 0.0,
            power: 1.7,
            comb: None,
            eye: None,
            room: None,
        }
    }
}

/// One condition of a colour patch: where on the part it is.
#[derive(Clone, Debug, PartialEq)]
pub enum Where {
    Below(f32),
    Above(f32),
    Left(f32),
    Right(f32),
    Front(f32),
    Behind(f32),
    Near(V3, f32, bool),
    /// Within a distance of a line, as the red of lips along a mouth. It narrows towards both ends.
    Line(Vec<V3>, f32),
    Along(f32, f32),
    Up(f32),
    Under(f32),
    Patches(f32, f32),
    Spots(f32, f32),
    Stripes(f32, V3),
    Bands(f32),
    Cracks(f32),
    Edges,
    Hollows,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tint {
    pub ink: V3,
    pub spots: Vec<Where>,
    pub soft: Option<f32>,
    pub strength: f32,
    pub place: Place,
}

/// Which way hair, bark or grain runs in one area.
#[derive(Clone, Debug, PartialEq)]
pub struct Comb {
    pub way: V3,
    /// `way` is a place that everything runs away from.
    pub from: bool,
    pub spots: Vec<Where>,
    pub place: Place,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    pub at: V3,
    pub r: f32,
}

/// One soft shape in the frame of its part.
#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    Egg { at: V3, r: V3, turn: Turn },
    /// Round chain; one link is a cone with round ends.
    Chain(Vec<Joint>),
    Rod { a: V3, b: V3, ra: f32, rb: f32, round: f32 },
    Box { at: V3, half: V3, turn: Turn, round: f32 },
    /// A gable roof over the plane y 0 of `turn`, its ridge along z. With `thick` only the two slopes.
    Roof { at: V3, half: V3, turn: Turn, thick: f32 },
    /// Height and radius pairs around the y axis of `turn`.
    Lathe { at: V3, turn: Turn, line: Vec<[f32; 2]> },
    /// `folds`: how many waves run along it, growing from the first joint to the last.
    Leaf { line: Vec<Joint>, face: V3, cup: f32, thick: f32, folds: f32 },
    /// A smooth body through cross-sections. `turn`: x across, y up, z along the body.
    Hull { turn: Turn, line: Vec<Section>, square: f32 },
    Hoop { at: V3, turn: Turn, big: f32, r: f32 },
    /// The skin around an eyeball with an almond opening towards +z of `turn`.
    Lid { at: V3, turn: Turn, r: f32, up: f32, down: f32 },
}

/// One slice through a hull: its middle and half its width and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub at: V3,
    pub wide: f32,
    pub high: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub form: Form,
    /// How softly it melts into the shapes before it.
    pub blend: f32,
    pub cut: bool,
}

/// One surface standing in the world.
#[derive(Clone, Debug)]
pub struct Part {
    /// The name in the text, for messages. Empty when the engine added the part itself.
    pub name: String,
    pub stuff: Stuff,
    pub shapes: Vec<Shape>,
    pub tints: Vec<Tint>,
    pub combs: Vec<Comb>,
    pub creases: Vec<Crease>,
    pub trims: Vec<Trim>,
    pub folds: Vec<Fold>,
    pub place: Place,
}

impl Part {
    pub fn new(stuff: Stuff, place: Place) -> Part {
        Part { name: String::new(), stuff, shapes: vec![], tints: vec![], combs: vec![], creases: vec![], trims: vec![], folds: vec![], place }
    }
}

/// Hair that is shorter or longer in one area.
#[derive(Clone, Debug)]
pub struct Trim {
    pub k: f32,
    pub spots: Vec<Where>,
    pub soft: Option<f32>,
    pub place: Place,
}

/// Cloth that bunches up around a joint, or hangs in long folds.
#[derive(Clone, Debug)]
pub struct Fold {
    pub at: V3,
    pub r: f32,
    /// The ridges follow each other in this direction. With `hang` it is the axis they hang around.
    pub way: V3,
    /// Distance from ridge to ridge.
    pub w: f32,
    pub deep: f32,
    /// How many folds hang around the axis. 0: it is bunched cloth.
    pub hang: f32,
}

/// A fold pressed into the skin of a part: a wrinkle, a seam, a gap.
#[derive(Clone, Debug)]
pub struct Crease {
    pub pts: Vec<V3>,
    /// A ball around the line, to pass it by quickly.
    pub mid: V3,
    pub reach: f32,
    pub w: f32,
    pub deep: f32,
}

/// A line of paint in the world, tapered at both ends.
#[derive(Clone, Debug)]
pub struct Line {
    pub pts: Vec<V3>,
    pub ink: V3,
    pub w: f32,
    /// Width at the end, when it is not the same as at the start.
    pub end: Option<f32>,
    /// Lies on the nearest surface instead of hanging in the air.
    pub snap: bool,
    pub alpha: f32,
    /// The same width all along, as in letters.
    pub even: bool,
    /// Shines in its own colour.
    pub glow: bool,
}

/// Whiskers, lashes, a brush of loose hairs.
#[derive(Clone, Debug)]
pub struct Whiskers {
    pub at: V3,
    pub way: V3,
    pub count: usize,
    pub long: f32,
    pub ink: V3,
    pub w: Option<f32>,
    pub droop: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grow {
    Conifers,
    Pines,
    Trees,
    Bare,
    Bushes,
    Grass,
    Reeds,
    Flowers,
    Rocks,
    Fallen,
    Snowflakes,
    Rain,
    Stars,
    Birds,
    Embers,
}

#[derive(Clone, Debug)]
pub struct Scatter {
    pub grow: Grow,
    pub count: usize,
    /// left, far, right, near on the ground
    pub area: Option<[f32; 4]>,
    pub size: Option<[f32; 2]>,
    pub inks: Vec<V3>,
    pub snow: f32,
}

#[derive(Clone, Debug)]
pub struct Smoke {
    pub puffs: Vec<Joint>,
    pub ink: V3,
    pub thick: f32,
}

/// Mist that lies on the ground or the water.
#[derive(Clone, Copy, Debug)]
pub struct Mist {
    pub thick: f32,
    pub high: Option<f32>,
    pub ink: Option<V3>,
}

#[derive(Clone, Copy, Debug)]
pub struct Lamp {
    pub at: V3,
    pub ink: V3,
    pub power: f32,
    pub size: f32,
    /// Added for a glowing part: it lights the scene, its own glow is already painted.
    pub own: bool,
    /// Strength of the glow around it in the dark air, 1 = as a shop sign.
    pub halo: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Soil {
    Snow,
    Sand,
    Grass,
    Earth,
    Stone,
    Asphalt,
    Water,
    Floor,
    Table,
    Plain,
}

#[derive(Clone, Debug)]
pub struct Ground {
    pub soil: Soil,
    pub ink: Option<V3>,
    pub ink2: Option<V3>,
    pub bumps: f32,
    pub wet: f32,
    pub tints: Vec<Tint>,
}

#[derive(Clone, Debug)]
pub struct Pond {
    pub at: V3,
    pub r: [f32; 2],
    pub ink: Option<V3>,
}

#[derive(Clone, Debug)]
pub struct Ridge {
    pub ink: V3,
    pub high: f32,
    pub rough: f32,
    pub snow: f32,
    pub far: f32,
}

#[derive(Clone, Debug)]
pub struct Clouds {
    pub cover: f32,
    pub size: f32,
    pub ink: Option<V3>,
}

/// A flat brush line, in percent of the picture from the left top.
#[derive(Clone, Debug)]
pub struct Mark {
    pub pts: Vec<[f32; 2]>,
    pub ink: V3,
    pub w: f32,
    pub alpha: f32,
    pub soft: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hour {
    Dawn,
    Day,
    Golden,
    Dusk,
    Night,
    Overcast,
    Studio,
}

#[derive(Clone, Debug)]
pub struct Camera {
    pub look: Option<V3>,
    /// The group that is to fill the picture.
    pub on: Option<String>,
    pub away: Option<f32>,
    pub up: f32,
    pub turn: f32,
    pub lens: f32,
    /// How much of the picture the subject fills when look or away is not given.
    pub fill: f32,
    pub shift: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct Sun {
    pub side: f32,
    pub up: Option<f32>,
    pub ink: Option<V3>,
    pub power: f32,
    pub soft: f32,
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub seed: u64,
    /// width / height
    pub format: Option<f32>,
    pub hour: Hour,
    pub camera: Camera,
    pub sun: Sun,
    pub sky: Option<(V3, V3)>,
    pub backdrop: Option<(V3, V3)>,
    pub fog: Option<f32>,
    pub fog_ink: Option<V3>,
    pub ground: Option<Ground>,
    pub level: f32,
    pub ponds: Vec<Pond>,
    pub paths: Vec<(Line, bool)>,
    pub ridges: Vec<Ridge>,
    pub clouds: Vec<Clouds>,
    pub lamps: Vec<Lamp>,
    pub parts: Vec<Part>,
    /// Names of the groups and which parts belong to them.
    pub groups: Vec<(String, std::ops::Range<usize>)>,
    pub mist: Option<Mist>,
    pub lines: Vec<Line>,
    pub whiskers: Vec<Whiskers>,
    pub scatter: Vec<Scatter>,
    /// Hair grows short around these balls: eyes and noses must stay free.
    pub short: Vec<Joint>,
    pub smoke: Vec<Smoke>,
    pub marks: Vec<Mark>,
    /// Flat layers: text of the SVG, and whether it lies in front.
    pub flat: Vec<(String, bool)>,
    /// Every ready-made thing with its parts, also when the name was used before.
    pub made: Vec<(String, std::ops::Range<usize>)>,
    /// There is a room: its walls throw no shadow, the light comes through the window.
    pub room: bool,
}

impl Default for Scene {
    fn default() -> Self {
        Scene {
            seed: 1,
            format: None,
            hour: Hour::Day,
            camera: Camera { look: None, on: None, away: None, up: 12.0, turn: 0.0, lens: 30.0, fill: 0.72, shift: [0.0, 0.0] },
            sun: Sun { side: -55.0, up: None, ink: None, power: 1.0, soft: 1.0 },
            sky: None,
            backdrop: None,
            fog: None,
            fog_ink: None,
            ground: None,
            level: 0.0,
            ponds: vec![],
            paths: vec![],
            ridges: vec![],
            clouds: vec![],
            lamps: vec![],
            parts: vec![],
            groups: vec![],
            mist: None,
            lines: vec![],
            whiskers: vec![],
            scatter: vec![],
            short: vec![],
            smoke: vec![],
            marks: vec![],
            flat: vec![],
            made: vec![],
            room: false,
        }
    }
}
