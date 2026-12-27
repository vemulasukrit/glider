//! Paints a scene. `artist <in.txt> <out.png> [wide tall]`

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let side = |i: usize, o: u32| a.get(i).and_then(|x| x.parse().ok()).unwrap_or(o);
    let text = std::fs::read_to_string(&a[1]).expect("the scene text");
    let t = std::time::Instant::now();
    let p = glider_artist::paint(&text, side(3, 1200), side(4, 800)).expect("a picture");
    let took = t.elapsed().as_secs_f32();
    let size = tiny_skia::IntSize::from_wh(p.wide, p.tall).expect("a size");
    tiny_skia::Pixmap::from_vec(p.rgba, size).expect("pixels").save_png(&a[2]).expect("a file");
    println!("{}x{} in {took:.2} s, {} tokens", p.wide, p.tall, text.len() / 4);
    for w in p.warnings {
        println!("  {w}");
    }
}
