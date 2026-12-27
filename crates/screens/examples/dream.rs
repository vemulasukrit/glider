//! The first colours of a picture that is still being thought up, and the picture that is painted over them.
//! `dream <wallpapers> <folder> <picture.png> <desk> "the wish"`

#[path = "studio/mod.rs"]
mod studio;

use glider_screens::stage::Stage;
use glider_ui::*;
use studio::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(&a[2]);
    let mut s = Studio::new(&a[1], 1600, 1000);
    let desk = s.desk(&a[4]);
    let p = tiny_skia::Pixmap::load_png(&a[3]).unwrap();
    let w = 900.0;
    let at = Rect::new(190.0, 120.0, w, w * p.height() as f32 / p.width() as f32);
    let mut st = Stage::new(1280.0, 800.0);
    st.dream(&a[5], at);
    let mut c = Canvas::new(K);
    let mut worst = 0.0f32;
    let mut go = |st: &mut Stage, seconds: f32, name: &str| {
        for _ in 0..(seconds * 60.0) as usize {
            c.clear(K);
            let t = std::time::Instant::now();
            st.frame(&mut c, 1.0 / 60.0);
            st.upload(&mut s.gpu).unwrap();
            let ms = t.elapsed().as_secs_f32() * 1000.0;
            if ms > 40.0 {
                println!("part {name}: a frame of {ms:.0} ms");
            }
            worst = worst.max(ms);
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        s.over(&desk, &mut [(&mut st.ui.fonts, &c)], 0.0);
        s.save(&out.join(format!("dream-{name}.png")), Rect::new(0.0, 0.0, 1280.0, 800.0));
    };
    go(&mut st, 2.5, "1");
    go(&mut st, 6.0, "2");
    st.paint(p.data(), p.width(), p.height(), at).unwrap();
    println!("the picture takes {:.1} s", st.takes() / 2.5);
    st.hurry(2.5);
    go(&mut st, 2.0, "3");
    go(&mut st, 4.0, "4");
    let mut more = 0;
    while st.is_drawing() && more < 60 {
        go(&mut st, 0.5, "5");
        more += 1;
    }
    go(&mut st, 1.0, "5");
    println!("half seconds after the first six: {more}, slowest frame {worst:.1} ms");
}
