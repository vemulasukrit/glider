//! Cooks a recipe into a picture. `cook <in.svg> <out.png>`

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let t = std::time::Instant::now();
    let p = glider_screens::recipe::cook(&std::fs::read_to_string(&a[1]).unwrap(), 1200.0, 1200.0).unwrap();
    p.save_png(&a[2]).unwrap();
    println!("{}x{} in {:.2} s", p.width(), p.height(), t.elapsed().as_secs_f32());
}
