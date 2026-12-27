//! Hands for a hidden test: they see the real screen and never touch it. Whoever tests Glider may be working on this PC.

use std::sync::Arc;

use glider_core::{Act, Area, Hands, Outcome, Read, Scene, Stop, Target, WindowInfo, WindowOp};

pub struct Tied(pub Arc<dyn Hands>);

fn tied() -> Outcome {
    Outcome::failed("This is a test on somebody's PC, so nothing on the screen may be opened, pressed or typed.")
}

impl Hands for Tied {
    fn read(&self, ask: &Read) -> anyhow::Result<Scene> {
        self.0.read(ask)
    }
    fn windows(&self) -> Vec<WindowInfo> {
        self.0.windows()
    }
    fn locate(&self, on: Target) -> Option<Area> {
        self.0.locate(on)
    }
    fn describe(&self, on: Target) -> Option<String> {
        self.0.describe(on)
    }
    fn act(&self, _: &Act, _: &Stop) -> Outcome {
        tied()
    }
    fn window(&self, _: &str, _: WindowOp) -> Outcome {
        tied()
    }
    fn open(&self, _: &str) -> Outcome {
        tied()
    }
    fn private_areas(&self) -> Vec<Area> {
        self.0.private_areas()
    }
    fn programs(&self) -> Vec<String> {
        self.0.programs()
    }
}
