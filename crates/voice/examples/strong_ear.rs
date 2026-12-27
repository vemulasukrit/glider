//! The strong ear, through the user's own ChatGPT program, with a computer voice instead of a microphone.
//! `strong_ear <codex.exe>`. It uses a little of the plan: about 20 seconds of a call.
use std::sync::Arc;
use std::time::{Duration, Instant};

use glider_core::{Heard, Mic};
use glider_voice::{Exact, Frame, Source, Voice, codex, real, render};

struct Tape(Vec<i16>, usize, Instant);
impl Source for Tape {
    fn next(&mut self) -> Option<(Frame, Frame)> {
        let due = Duration::from_millis(10 * self.1 as u64);
        std::thread::sleep(due.saturating_sub(self.2.elapsed()));
        let mut f = [0i16; 480];
        for (i, x) in f.iter_mut().enumerate() {
            // A room is never quite silent.
            *x = self.0.get(self.1 * 480 + i).copied().unwrap_or(0).saturating_add(((self.1 * 480 + i) % 7) as i16 - 3);
        }
        self.1 += 1;
        Some((f, [0; 480]))
    }
    fn shared(&self) -> bool {
        false
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("codex.exe");
    let mut sound = vec![0i16; 48_000 * 3];
    let start = Instant::now();
    for text in ["Open my mail and tell me who wrote to me this morning.", "Draw a cat sitting next to a window in the evening."] {
        let c = render::Renderer::new(None)?.render(text)?;
        let step = c.rate as f32 / 48_000.0;
        let long = (c.sound.len() as f32 / step) as usize;
        println!("said from {:.2} s to {:.2} s: {text}", sound.len() as f32 / 48_000.0, (sound.len() + long) as f32 / 48_000.0);
        sound.extend((0..long).map(|i| c.sound[((i as f32 * step) as usize).min(c.sound.len() - 1)]));
        sound.extend(std::iter::repeat_n(0i16, 48_000 * 6));
    }
    let total = sound.len() as f32 / 48_000.0;
    let sound = Arc::new(sound);
    let tape_start = Instant::now();
    let mut how = real(Mic::Open, Arc::new(move || start.elapsed().as_secs_f64()));
    how.sound_in = Arc::new(move || Ok(Box::new(Tape(sound.to_vec(), (tape_start.elapsed().as_millis() / 10) as usize, tape_start))));
    let wire = codex(path.into());
    let _spy = wire.listen(Arc::new(move |method: &str, p: &serde_json::Value| {
        let mut p = p.to_string();
        if method.contains("sdp") || method.contains("outputAudio") { p.truncate(40) }
        let short: String = p.chars().take(420).collect();
        println!("{:6.2}  << {method} {short}", tape_start.elapsed().as_secs_f32());
    }));
    how.exact = Some(Exact::real(wire));
    let _voice = Voice::start(how, Arc::new(move |h| {
        if !matches!(h, Heard::Level(_)) {
            println!("{:6.2}  {h:?}", tape_start.elapsed().as_secs_f32());
        }
    }))?;
    tokio::time::sleep(Duration::from_secs_f32(total + 14.0)).await;
    Ok(())
}
