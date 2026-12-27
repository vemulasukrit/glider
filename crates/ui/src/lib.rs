//! Glider's own drawing engine. No Windows buttons, menus, text boxes or icons:
//! every pixel comes from our shader, our layout, our font and our SVGs.

pub mod canvas;
pub mod edit;
pub mod gpu;
pub mod spring;
pub mod svg;
pub mod text;
pub mod theme;
pub mod ui;
pub mod view;

pub use canvas::{Canvas, Color, Glass, Gem, Hues, Inst, Orb, Rect, Shimmer};
pub use edit::Edit;
pub use gpu::{Behind, Gpu, Layer, Sheet};
pub use spring::Spring;
pub use svg::Pic;
pub use text::{Fonts, Mark, Shaped, Type};
pub use ui::{Event, Laid, Mods, Nav, Reply, Ui};
pub use view::{Enter, Pen, Pointer, Track, View, key};
