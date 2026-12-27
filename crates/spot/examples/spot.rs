//! Shows the sign in the real Claude app for some seconds and says each press: `spot <seconds>`
use glider_spot::{Look, Spot};
use std::time::Duration;

fn main() {
    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10u64);
    let spot = Spot::start(false, || println!("pressed")).unwrap();
    for look in [Look::Off, Look::Waiting, Look::Listening, Look::Working] {
        spot.show(look);
        println!("{look:?}");
        std::thread::sleep(Duration::from_millis(seconds * 250));
    }
}
