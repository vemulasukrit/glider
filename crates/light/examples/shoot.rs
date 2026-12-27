//! `shoot scene.hlsl out.png [wide] [rays] [ev]`: takes the photo of one scene.
use glider_light::{Light, Quality, develop, ev};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize, or: f32| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(or);
    let w = n(3, 960.0) as u32;
    let scene = std::fs::read_to_string(&a[1]).unwrap();
    let t = std::time::Instant::now();
    let light = Light::new().unwrap();
    let mut first = 0.0;
    let q = Quality { w, h: w * 9 / 16, rays: n(4, 32.0) as u32, bounces: 4 };
    match light.render(&scene, q, |_| { if first == 0.0 { first = t.elapsed().as_secs_f32(); } t.elapsed().as_secs_f32() < n(6, 100.0) }) {
        Ok(raw) => {
            let lit = t.elapsed().as_secs_f32();
            develop(&raw, n(5, ev(&scene)), n(7, 1.0)).unwrap().save_png(&a[2]).unwrap();
            println!("first ray {first:.1} s, {:.1} rays after {lit:.1} s, photo after {:.1} s", raw.sum.iter().map(|s| s[3]).sum::<f32>() / raw.sum.len() as f32, t.elapsed().as_secs_f32());
        }
        Err(e) => { println!("ERROR\n{e:#}"); std::process::exit(1) }
    }
}
