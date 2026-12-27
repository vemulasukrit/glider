//! Lets Glider draw a picture and looks at it several times on the way.
//! `draws <wallpapers> <output folder> <picture.svg> <wallpaper> [x y w h]`

#[path = "studio/mod.rs"]
mod studio;

use glider_screens::art::Tool;
use glider_screens::stage::Stage;
use glider_ui::*;
use studio::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(&a[2]);
    let n = |k: usize, d: f32| a.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let at = Rect::new(n(5, 230.0), n(6, 90.0), n(7, 820.0), n(8, 700.0));
    let mut s = Studio::new(&a[1], 1600, 1000);
    let desk = s.desk(&a[4]);
    let mut st = Stage::new(1280.0, 800.0);
    let mut model = None;
    if a[3].ends_with(".png") {
        let p = tiny_skia::Pixmap::load_png(&a[3]).unwrap();
        st.paint(p.data(), p.width(), p.height(), at).unwrap();
        model = Some(p);
    } else {
        st.draw(&std::fs::read_to_string(&a[3]).unwrap(), at, Tool::Pen, None).unwrap();
    }
    let mut c = Canvas::new(K);
    let (mut worst, mut sum, mut n) = (0.0f32, 0.0f32, 0usize);
    let shots = [1.5, 4.0, 10.0, 25.0];
    let mut shot = 0;
    loop {
        c.clear(K);
        let t = std::time::Instant::now();
        st.frame(&mut c, 1.0 / 60.0);
        st.upload(&mut s.gpu).unwrap();
        let took = t.elapsed().as_secs_f32();
        (worst, sum, n) = (worst.max(took * 1000.0), sum + took * 1000.0, n + 1);
        let end = !st.is_drawing();
        if end || (shot < shots.len() && n as f32 / 60.0 >= shots[shot]) {
            s.over(&desk, &mut [(&mut st.ui.fonts, &c)], 0.0);
            s.save(&out.join(if end { "draw-end.png".into() } else { format!("draw-{shot}.png") }), Rect::new(0.0, 0.0, 1280.0, 800.0));
            shot += 1;
        }
        if end {
            break;
        }
        // The eye works in real time next to the hand.
        std::thread::sleep(std::time::Duration::from_secs_f32((1.0 / 120.0 - took).max(0.0)));
    }
    println!("{:.1} s to make; a frame costs {:.1} ms, at worst {worst:.1} ms", n as f32 / 60.0, sum / n as f32);
    if let Some(p) = model {
        let mut again = glider_screens::paint::Painting::new(p.data(), p.width(), p.height()).unwrap();
        glider_screens::art::Work::finish(&mut again);
        glider_screens::art::Work::pixels(&again).save_png(out.join("paint-end.png")).unwrap();
        println!("{} strokes, {:.1} dB alike", again.strokes(), glider_screens::paint::likeness(p.data(), glider_screens::art::Work::pixels(&again)));
    }
}
