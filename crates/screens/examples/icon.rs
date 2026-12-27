//! Paints the orb alone on nothing: `icon <folder>` writes `icon.bgra` (1024 x 1024) for the program,
//! and `rest.bgra`, `listens.bgra` (192 x 192) for the button in the Claude app.

use glider_screens::orb::{Feel, Life};
use glider_ui::{Canvas, Gpu};

fn main() {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    let mut gpu = Gpu::new().unwrap();
    // Painted much larger than on the screen, so every edge is smooth.
    for (name, size, radius, mic) in [("icon", 1024u32, 26.5f32, true), ("rest", 192, 24.0, false), ("listens", 192, 24.0, true)] {
        let mut life = Life::new(radius);
        for _ in 0..200 {
            life.step(&Feel { mic, radius, ..Feel::default() }, 1.0 / 60.0, false);
        }
        let mut c = Canvas::new(size as f32 / 64.0);
        life.paint(&mut c, 32.0, 32.0);
        std::fs::write(folder.join(format!("{name}.bgra")), gpu.snapshot(size, size, &c, None, 0.0).unwrap()).unwrap();
    }
}
