//! What Glider shows the user, and how it asks them things.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::act::Target;
use crate::scene::{Area, Picture, Point};

/// Something drawn on top of the screen. It stays until cleared or replaced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "show", rename_all = "snake_case")]
pub enum Show {
    /// Words. Without `near` they go where the screen is free.
    Say {
        text: String,
        #[serde(default)]
        near: Option<Target>,
    },
    /// A hand-drawn arrow pointing at something, with an optional label.
    Arrow {
        to: Target,
        #[serde(default)]
        label: Option<String>,
    },
    /// A hand-drawn circle around something.
    Circle {
        on: Target,
        #[serde(default)]
        label: Option<String>,
    },
    /// A hand-drawn line under something.
    Underline { on: Target },
    /// Dims everything except one thing.
    Spotlight { on: Target },
    /// A numbered marker, for teaching several steps at once.
    Step {
        n: u8,
        on: Target,
        #[serde(default)]
        text: Option<String>,
    },
    /// Changes the colours or the size of bubbles and ink, when the user asks.
    Style {
        /// "#RRGGBB" or a colour name.
        #[serde(default)]
        bubble: Option<String>,
        #[serde(default)]
        ink: Option<String>,
        #[serde(default)]
        size: Option<f32>,
    },
    /// Removes circles, arrows and notes: what they point at is gone. Drawings stay.
    Unmark,
    /// Removes everything that was drawn.
    Clear,
}

/// A thing to draw once its place on screen is known.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub show: Show,
    /// Where the target is, in desktop pixels.
    pub area: Option<Area>,
    /// The number by which [`Face::whereabouts`] speaks of it later. 0 = nobody will.
    pub key: u32,
}

/// What the list of controls says about the thing that a note points at. The screen follows the pixels by itself, and
/// this corrects it: pixels can look alike, names do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whereabouts {
    At(Area),
    /// Not to be found on this page. It may come back.
    Away,
    /// The page is the right one, but the list does not know this thing. The pixels decide.
    Unsure,
    /// It is something else now, so the note is no longer true.
    Gone,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    /// Nothing is running and nothing is being sent anywhere.
    #[default]
    Idle,
    /// The microphone is on. Words arrive through `heard`.
    Listening,
    /// Waiting for the model.
    Thinking,
    /// Busy. `label` says what with, in a few words: "Writing the email".
    Working { label: String },
    /// Stopped for now because the user is using the mouse or keyboard.
    YourTurn,
    Done { text: String, seconds: f32, cost: f64 },
    /// Something went wrong. `fix` tells the user what to do about it.
    Trouble { what: String, fix: String },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub text: String,
    #[serde(default)]
    pub choices: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Sending a message, posting or submitting something to other people.
    Send,
    /// Spending money.
    Pay,
    Delete,
    Install,
    /// Running a command that can change the PC.
    Command,
    /// Changing security or account settings.
    Security,
}

/// A yes-or-no question before something that is hard to undo.
#[derive(Clone, Debug, PartialEq)]
pub struct Approval {
    /// "Send this email?"
    pub title: String,
    /// "To sam@example.com: Friday plans"
    pub detail: String,
    /// The word on the yes button: "Send".
    pub yes: String,
    pub risk: Risk,
    /// The control it is about, so it can be circled on screen.
    pub area: Option<Area>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Yes,
    /// Yes, and don't ask again about this kind of thing during this task.
    YesForTask,
    /// No, or no answer in time. Silence never means yes.
    No,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spend {
    /// US dollars.
    pub task: f64,
    pub today: f64,
    pub month: f64,
    /// Dollars. 0 = no limit.
    pub day_cap: f64,
}

/// What a drawing is made with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawWith {
    #[default]
    Pen,
    Pencil,
    Brush,
}

/// A picture for Glider to draw on the screen by hand.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    /// One whole SVG. A long picture comes as several of these with the same `viewBox` and `at`.
    pub svg: String,
    pub at: Area,
    pub with: DrawWith,
}

/// What a model is told when it is asked to paint something new. Our own words. The part that
/// thinks sends them, and `glider_screens::recipe` paints what comes back: an SVG, or a scene
/// in words, which has to stand between `<svg scene>` and `</svg>`.
/// The whole language of the painter, for a model that only paints.
pub const HOW_TO_PAINT: &str = include_str!("../../artist/src/how.txt");

pub const HOW_TO_DRAW: &str = "Return only the picture. Flat things (logo, diagram, pattern): one SVG with a viewBox. \
Real things (animals, people, places): a 3D scene in lines, as below; an engine adds light, fur, water. \
x right, y up, z to the viewer. True proportions, big shapes first, parts overlap, 2 to 5 tints each. More words: \
time day|night|studio; ground grass|water|asphalt wet .5; trees; rain; fog .3; \
feathers|skin|wood|stone|brick|metal|glass|cloth|glow|paint; box x y z w h d; ball x y z r; cut before a shape; \
face woman age 70 smile .3 coat #hex; person man at x y z walk; window x y z w h #light; text \"INN\" at x y z high .5 glow.
<svg scene>
time golden
camera turn 35 up 6
sun side -70 up 18
ground snow
pines 9
part body fur #b8602c #7a3416 long .08
chain 0 .62 -.55 .2, 0 .64 0 .19, 0 .7 .35 .19, 0 .95 .52 .12
chain .1 .6 .32 .08, .1 .06 .36 .035 mirror
chain .1 .6 -.55 .1, .1 .3 -.66 .05, .1 .06 -.6 .035 mirror
chain 0 .6 -.7 .07, 0 .42 -1.05 .13, 0 .3 -1.45 .02
tint #f3ebe0 front .4 below .85
group head at 0 1.08 .58 turn 20
  part face fur #c0682f long .04
  egg 0 0 0 .17 .15 .17
  cone 0 -.03 .1 .09, 0 -.06 .32 .03
  leaf .1 .1 -.03 .06, .13 .32 -.05 .01 mirror
  tint #f6efe6 below -.05
  eye .075 .035 .13 .026 iris #c07a20 mirror
  nose 0 -.04 .35 .028
</svg>";

/// The part of Glider that the user sees. The app implements it; tests use a fake one.
#[async_trait]
pub trait Face: Send + Sync {
    fn status(&self, s: Status);
    /// The user's words so far while they are speaking.
    fn heard(&self, words: &str, finished: bool);
    /// The answer in words. It is written on the screen itself, and a new one takes the place of the old.
    fn saying(&self, words: &str);
    fn show(&self, what: Placed);
    /// News of the target of a note, by the key it was shown with.
    fn whereabouts(&self, _key: u32, _now: Whereabouts) {}
    /// Everything in the front window that the user may want to press or fill, so that no answer lies over it.
    fn controls(&self, _all: Vec<Area>) {}
    fn spend(&self, s: Spend);
    /// Sends Glider's own pointer to a spot. Returns how many milliseconds until it lands.
    fn fly(&self, to: Point, press: bool) -> u32;
    /// None if the user stopped or closed the question.
    async fn ask(&self, q: Question) -> Option<String>;
    async fn approve(&self, a: Approval) -> Decision;

    /// Draws by hand. Returns at once with the seconds it will take. Drawings queue up.
    fn draw(&self, _d: Drawing) -> f32 {
        0.0
    }
    /// Also makes a picture file of the painting, to use in any program. It is there when the painting is finished.
    fn keep_painting(&self, _from: &Picture, _size: Area, _name: &str) -> Option<std::path::PathBuf> {
        None
    }
    /// Paints a copy of a picture into an area. Returns at once with the seconds it will take.
    fn copy(&self, _from: Picture, _to: Area) -> f32 {
        0.0
    }
    /// The first colours of a picture, while it is still being thought up.
    fn dream(&self, _wish: &str, _at: Area) {}
    /// There will be no picture after all.
    fn dream_over(&self) {}
    /// Keeps a finished picture as a file.
    fn keep(&self, _picture: &Picture, _name: &str) -> Option<std::path::PathBuf> {
        None
    }
    /// 2.0 = draw twice as fast from now on, 0.5 = half as fast.
    fn hurry(&self, _times: f32) {}
    /// Glider sleeps: it waits for its name and hears nothing else.
    fn dozing(&self, _is_it: bool) {}
    /// Takes back the last drawing.
    fn undo_drawing(&self) {}
}

/// What the user tells Glider to do. The bar, the shortcut, the voice and the
/// MCP server all speak in these.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// A new request, or more words for the one already running.
    Say(String),
    Stop,
    /// Carry on after the user took the mouse back.
    Resume,
    /// Forget the conversation and start fresh.
    Fresh,
    /// Settings were changed on disk.
    Reload,
}
