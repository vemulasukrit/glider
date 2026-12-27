//! How well the strong ear hears, in numbers. `ear_exam <codex.exe> <names from the screen> <noise 0..2000>`.
//! A computer voice speaks, so nobody's microphone is used. About 40 seconds of a call for one run.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use glider_core::{Heard, Hint, Mic, Talk};
use glider_voice::{Exact, Frame, Source, Voice, codex, real, render};

struct Tape(Arc<Vec<i16>>, usize, Instant);
impl Source for Tape {
    fn next(&mut self) -> Option<(Frame, Frame)> {
        let due = Duration::from_millis(10 * self.1 as u64);
        std::thread::sleep(due.saturating_sub(self.2.elapsed()));
        let at = self.1 * 480;
        self.1 += 1;
        Some((std::array::from_fn(|i| self.0.get(at + i).copied().unwrap_or(0)), [0; 480]))
    }
    fn shared(&self) -> bool {
        false
    }
}

const SAID: [&str; 5] = [
    "Draw how a language model works in Excalidraw.",
    "Clear the canvas and make the boxes smaller.",
    "Write an email to customer support and ask about my refund.",
    "Move the second box to the left and connect it with an arrow.",
    "Okay I'm done with you for now, go back to sleep.",
];

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let arg = |n: usize| std::env::args().nth(n).unwrap_or_default();
    let (names, noise): (usize, f32) = (arg(2).parse()?, arg(3).parse()?);
    let mut sound = vec![0i16; 48_000 * 2];
    let mut ends = Vec::new();
    for text in SAID {
        let c = render::Renderer::new(None)?.render(text)?;
        let step = c.rate as f32 / 48_000.0;
        let long = (c.sound.len() as f32 / step) as usize;
        sound.extend((0..long).map(|i| (f32::from(c.sound[((i as f32 * step) as usize).min(c.sound.len() - 1)]) * 0.4) as i16));
        ends.push(sound.len() as f32 / 48_000.0);
        sound.extend(std::iter::repeat_n(0i16, 48_000 * 4));
    }
    // A fan or a road: more low than high tones.
    let (mut seed, mut low) = (7u32, 0.0f32);
    for x in &mut sound {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        low = low * 0.9 + (seed >> 16) as f32 / 32_768.0 - 1.0;
        *x = x.saturating_add((low * noise * 0.4) as i16);
    }
    let total = sound.len() as f32 / 48_000.0;
    let (sound, start) = (Arc::new(sound), Instant::now());
    let mut how = real(Mic::Open, Arc::new(move || start.elapsed().as_secs_f64()));
    how.sound_in = Arc::new(move || Ok(Box::new(Tape(sound.clone(), (start.elapsed().as_millis() / 10) as usize, start))));
    if let Ok(times) = arg(4).parse() {
        how.hearing.catch_up = times;
    }
    how.exact = Some(glider_voice::Better::ChatGpt(Exact::real(codex(arg(1).into()))));
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let list = heard.clone();
    let voice = Voice::start(how, Arc::new(move |h| {
        let at = start.elapsed().as_secs_f32();
        match h {
            Heard::Final { text, by, .. } => {
                let end = ends.iter().rev().find(|e| **e < at).copied().unwrap_or(0.0);
                list.lock().unwrap().push(format!("{:4.2} s after the end, {by:?}: {text}", at - end));
            }
            // Negative: the voice is still speaking.
            Heard::Words { text, calm, .. } => {
                let end = ends.iter().find(|e| **e > at - 2.0).copied().unwrap_or(0.0);
                list.lock().unwrap().push(format!("   {:+5.2} s words{}: {text}", at - end, if calm { " (calm)" } else { "" }));
            }
            Heard::Draft { text, agreed, .. } => {
                let end = ends.iter().find(|e| **e > at - 2.0).copied().unwrap_or(0.0);
                list.lock().unwrap().push(format!("   {:+5.2} s draft {agreed}: {text}", at - end));
            }
            Heard::Nothing { .. } | Heard::Door(_) | Heard::Trouble(_) => list.lock().unwrap().push(format!("      {at:5.1} {h:?}")),
            _ => {}
        }
    }))?;
    let real = ["Zenverter", "Solar inverter", "Altium library", "SOLIDWORKS", "Agile Testing", "Red fox", "Job hunt every hour", "Careers", "Iris Thinking State", "Ether", "Models & Pricing", "WhatsApp", "Inbox (5)", "Buy Without", "Stroke", "Opacity", "Layers"];
    voice.hint(Hint { names: (0..names).map(|n| if n < real.len() { real[n].into() } else { format!("{} {n}", real[n % real.len()]) }).collect(), phrases: Vec::new() });
    tokio::time::sleep(Duration::from_secs_f32(total + 4.0)).await;
    println!("names {names}, noise {noise}\n{}", heard.lock().unwrap().join("\n"));
    Ok(())
}
