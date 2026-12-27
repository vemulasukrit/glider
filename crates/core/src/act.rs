//! Everything Glider can do to the screen, in one small set. Claude's computer
//! tool, OpenAI's computer tool and our own tools are all turned into these.

use serde::{Deserialize, Serialize};

use crate::Stop;
use crate::scene::{Area, Point, Scene, WindowInfo};

/// Where to act: a numbered control from the list, or a spot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Id(u32),
    At(Point),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Act {
    /// Click. `times` is 2 for a double click. `hold` are keys held down meanwhile.
    Press {
        on: Target,
        #[serde(default)]
        button: Button,
        #[serde(default = "one")]
        times: u8,
        #[serde(default)]
        hold: Vec<String>,
    },
    Hover {
        on: Target,
    },
    Drag {
        path: Vec<Target>,
        #[serde(default)]
        hold: Vec<String>,
    },
    /// Press or release the left button on its own.
    Mouse {
        down: bool,
        on: Option<Target>,
    },
    /// Wheel clicks. Positive `down` scrolls down, positive `right` scrolls right.
    Scroll {
        on: Option<Target>,
        #[serde(default)]
        down: i32,
        #[serde(default)]
        right: i32,
    },
    /// Types text. With `on`, goes into that control. `replace` clears it first.
    Type {
        text: String,
        #[serde(default)]
        on: Option<Target>,
        #[serde(default)]
        replace: bool,
        #[serde(default)]
        enter: bool,
    },
    /// A key or a combination: "enter", "ctrl+s", "alt+f4".
    Keys {
        combo: String,
        #[serde(default = "one")]
        times: u8,
    },
    /// Holds a key down for a while.
    Hold {
        combo: String,
        ms: u32,
    },
    /// Picks an option from a dropdown or list by its words.
    Choose {
        on: Target,
        option: String,
    },
    /// Ticks or unticks. `to` = None flips it.
    Toggle {
        on: Target,
        to: Option<bool>,
    },
    Wait {
        ms: u32,
    },
}

const fn one() -> u8 {
    1
}

impl Act {
    pub fn press(on: Target) -> Act {
        Act::Press { on, button: Button::Left, times: 1, hold: Vec::new() }
    }

    /// Where the pointer goes for this action, if anywhere.
    pub fn target(&self) -> Option<Target> {
        match self {
            Act::Press { on, .. } | Act::Hover { on } | Act::Choose { on, .. } | Act::Toggle { on, .. } => Some(*on),
            Act::Drag { path, .. } => path.last().copied(),
            Act::Mouse { on, .. } | Act::Scroll { on, .. } | Act::Type { on, .. } => *on,
            Act::Keys { .. } | Act::Hold { .. } | Act::Wait { .. } => None,
        }
    }

    /// Moves every spot through `f`, for example from picture to desktop positions.
    pub fn map_spots(&mut self, f: &dyn Fn(Point) -> Point) {
        let go = |t: &mut Target| {
            if let Target::At(p) = t {
                *p = f(*p);
            }
        };
        match self {
            Act::Press { on, .. } | Act::Hover { on } | Act::Choose { on, .. } | Act::Toggle { on, .. } => go(on),
            Act::Drag { path, .. } => path.iter_mut().for_each(go),
            Act::Mouse { on, .. } | Act::Scroll { on, .. } | Act::Type { on, .. } => {
                if let Some(t) = on {
                    go(t)
                }
            }
            Act::Keys { .. } | Act::Hold { .. } | Act::Wait { .. } => {}
        }
    }
}

/// How an action was carried out. The first is the kindest to the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// Asked the control directly. The user's mouse and keyboard were not touched.
    #[default]
    Direct,
    /// Sent to the window without moving the user's mouse.
    Message,
    /// Borrowed the user's mouse for a moment and put it back.
    Mouse,
    Keyboard,
}

/// Why Glider could not act.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blocked {
    /// The window runs as administrator.
    Admin,
    /// A password box. Only the user may type there.
    Password,
    /// The lock screen or a Windows permission prompt is showing.
    SecureScreen,
    /// The user took the mouse or keyboard back.
    UserTookOver,
    /// The user pressed stop.
    Stopped,
    /// The control is gone or never existed.
    Gone,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub ok: bool,
    /// Short and honest, written for the model: what happened, or what went wrong.
    pub note: String,
    pub how: How,
    pub blocked: Option<Blocked>,
}

impl Outcome {
    pub fn done(note: impl Into<String>, how: How) -> Outcome {
        Outcome { ok: true, note: note.into(), how, blocked: None }
    }
    pub fn failed(note: impl Into<String>) -> Outcome {
        Outcome { ok: false, note: note.into(), ..Outcome::default() }
    }
    pub fn blocked(why: Blocked, note: impl Into<String>) -> Outcome {
        Outcome { ok: false, note: note.into(), blocked: Some(why), ..Outcome::default() }
    }
}

/// Which window to read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    /// Part of a window title or a program name. None = the front window.
    pub window: Option<String>,
    /// Only controls whose name contains this.
    pub find: Option<String>,
    /// Most controls to list. 0 = the usual number.
    pub limit: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowOp {
    Focus,
    Minimize,
    Maximize,
    Restore,
    Close,
    LeftHalf,
    RightHalf,
}

/// The part of Glider that touches.
pub trait Hands: Send + Sync {
    /// Lists the controls of a window.
    fn read(&self, ask: &Read) -> anyhow::Result<Scene>;
    fn windows(&self) -> Vec<WindowInfo>;
    /// Where a target is right now, in desktop pixels.
    fn locate(&self, on: Target) -> Option<Area>;
    /// Words on the control and around it, used to judge risk before pressing.
    fn describe(&self, on: Target) -> Option<String>;
    /// Does one thing. Returns early when `stop` is cancelled.
    fn act(&self, act: &Act, stop: &Stop) -> Outcome;
    fn window(&self, name: &str, op: WindowOp) -> Outcome;
    /// Opens a program, file, folder or web link.
    fn open(&self, what: &str) -> Outcome;
    /// Boxes that must be blacked out in pictures (password boxes, hidden apps).
    fn private_areas(&self) -> Vec<Area>;
    /// The names of all programs in the Start menu.
    fn programs(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acts_read_from_simple_json() {
        let a: Act = serde_json::from_str(r#"{"do":"press","on":{"id":7}}"#).unwrap();
        assert_eq!(a, Act::press(Target::Id(7)));
        let a: Act = serde_json::from_str(r#"{"do":"type","text":"hi","on":{"at":{"x":3,"y":4}},"enter":true}"#).unwrap();
        assert_eq!(a.target(), Some(Target::At(Point::new(3, 4))));
    }

    #[test]
    fn spots_move_but_numbers_do_not() {
        let mut a = Act::Drag { path: vec![Target::At(Point::new(1, 2)), Target::Id(5)], hold: vec![] };
        a.map_spots(&|p| Point::new(p.x * 10, p.y * 10));
        assert_eq!(a, Act::Drag { path: vec![Target::At(Point::new(10, 20)), Target::Id(5)], hold: vec![] });
    }
}
