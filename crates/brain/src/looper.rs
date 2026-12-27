//! `use loop`: the model writes down how something goes on, and this PC does it at full speed: look, decide, act, see
//! what came of it, again. It knows nothing of any program or task. What the steps are is in the model's own program.
//!
//! Every step goes through the same checks as a line of the model. A loop never sends, pays, deletes or installs: at
//! such a step it ends, and the model writes that one as a line of its own, where the usual rules hold.

use std::sync::Arc;
use std::time::Duration;

use glider_core::{Area, Look, LookAt, Point, Scene, Status, Stop, trail};
use serde_json::{Value, json};
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::Instant;

use crate::lines::{Line, Part, read_line};
use crate::look::{View, blocking, pause, read, to_desktop};
use crate::mind::Seen;
use crate::run::{Before, Report, Runner, Todo};
use crate::script::{Grip, run};
use crate::words::cut;

/// What a loop is about, as the model has written it.
pub struct Loop {
    pub name: String,
    pub script: String,
    pub before: Before,
}

/// A program that thinks for so long without doing anything has lost its way.
const THINKS: Duration = Duration::from_secs(60);
/// So many steps in a row without any effect: it presses into the void.
const USELESS: u32 = 12;
/// So many refused steps, although the program was told each time.
const REFUSED: u32 = 12;
/// A window may come up this long after a step and still belong to it.
const ITS_OWN: Duration = Duration::from_millis(2500);
/// So long is waited for what a step changes. The program itself waits longer where it has to.
const EFFECT: Duration = Duration::from_millis(300);
const LONGEST_WAIT: u64 = 10_000;
/// The answer that goes to the model, in letters.
const ANSWER: usize = 2500;

struct Now {
    view: View,
    steps: u32,
    /// Steps after which nothing looked different.
    empty: u32,
    in_a_row: u32,
    refused: u32,
    front: Option<isize>,
    acted: Instant,
    label: String,
    /// Where the time went, in ms: finding out what a step is, doing it, waiting for its effect, looking.
    took: [u128; 4],
    /// It has to end, and why.
    over: Option<String>,
}

impl Runner {
    pub(crate) async fn go_round(&self, l: Loop, stop: &Stop) -> Report {
        let (calls, mut asked) = unbounded_channel();
        let (grip, began) = (Grip::default(), Instant::now());
        let (its, script) = (grip.clone(), l.script.clone());
        let mut program = tokio::task::spawn_blocking(move || run(&script, calls, &its));
        let mut now = Now { view: l.before.view.clone(), steps: 0, empty: 0, in_a_row: 0, refused: 0, front: self.front().await, acted: began, label: l.name.clone(), took: [0; 4], over: None };
        let mut last = Instant::now();
        let result = loop {
            tokio::select! {
                biased;
                () = stop.cancelled() => break None,
                ended = &mut program => break Some(ended.unwrap_or_else(|_| Err("the loop broke down".into()))),
                Some((ask, back)) = asked.recv() => {
                    let since = Instant::now();
                    let answer = self.answer(&mut now, &l, &ask, stop).await;
                    if matches!(ask["do"].as_str(), Some("see" | "pic" | "read")) {
                        now.took[3] += since.elapsed().as_millis();
                    }
                    _ = back.send(match answer { Ok(v) => json!({"ok": v}), Err(why) => json!({"err": why}) });
                    if now.over.is_some() {
                        break None;
                    }
                    last = Instant::now();
                }
                () = tokio::time::sleep_until(last + THINKS) => {
                    now.over = Some(format!("the program did nothing for {} s", THINKS.as_secs()));
                    break None;
                }
            }
        };
        // Whatever it still asks for gets no answer any more, so it ends at once.
        drop(asked);
        grip.stop();
        if result.is_none() {
            _ = program.await;
        }
        let seconds = began.elapsed().as_secs_f32();
        let speed = now.steps as f32 / seconds.max(0.1);
        let did = format!("{} steps in {seconds:.1} s, {} of them changed nothing", now.steps, now.empty);
        let [find, act, wait, look] = now.took;
        trail::note(&format!("      loop \"{}\": {did}, {speed:.1} a second; finding {find} ms, doing {act}, waiting {wait}, looking {look}", cut(&l.name, 40)));
        let (seen, what) = match (&now.over, result) {
            (Some(why), _) => (Seen::Failed, format!("ended early: {why}")),
            (None, None) => (Seen::Partly, "stopped because the user spoke".into()),
            (None, Some(Err(why))) => (Seen::Failed, why),
            (None, Some(Ok(value))) => (Seen::Confirmed, format!("returned {}", cut(&value.to_string(), ANSWER))),
        };
        let fact = format!("RESULT loop: {}. {did}", crate::words::inner(&what));
        Report { fact: Some(fact), stale: true, ..Report::seen(seen, cut(&what, 160)) }
    }

    async fn answer(&self, now: &mut Now, l: &Loop, ask: &Value, stop: &Stop) -> Result<Value, String> {
        let a = &ask["a"];
        let number = |n: usize| a[n].as_f64().filter(|v| v.is_finite()).unwrap_or(0.0);
        let area = |now: &Now| {
            let part = Part { x: number(0) as i32, y: number(1) as i32, w: (number(2) as i32).max(1), h: (number(3) as i32).max(1) };
            to_desktop(now.view.picture.as_deref(), part).ok_or_else(|| "there was no picture to measure in: write look first, then the loop".to_string())
        };
        match ask["do"].as_str().unwrap_or_default() {
            "act" => self.step(now, l, a[0].as_str().unwrap_or_default(), stop).await,
            "see" => {
                let body = self.body.clone();
                let scene = blocking(move || read(&body)).await.ok_or("the window could not be read")?;
                let list = listed(&scene, &now.view);
                now.view = View { scene: Arc::new(scene), stale: false, fresh: true, ..now.view.clone() };
                Ok(list)
            }
            "pic" => {
                let (area, cols, rows) = (area(now)?, (number(4) as usize).clamp(1, 200), (number(5) as usize).clamp(1, 200));
                let body = self.body.clone();
                blocking(move || colours(&*body.eyes, area, cols, rows)).await.flatten().ok_or_else(|| "nothing can be seen there".into())
            }
            "read" => {
                let (area, body) = (area(now)?, self.body.clone());
                let look = Look { at: LookAt::Area(area), max_w: 2000, max_h: 2000, sharp: true };
                let lines = blocking(move || crate::ocr::read(&body.eyes.look(&look).map_err(|e| e.to_string())?)).await.ok_or("nothing can be read there")??;
                Ok(lines.into_iter().map(|(text, at)| placed(json!({"text": text}), at, &now.view)).collect())
            }
            "still" => {
                let (body, most) = (self.body.clone(), Duration::from_millis((number(0).max(0.0) as u64).min(LONGEST_WAIT)));
                Ok(blocking(move || body.eyes.settle(Duration::from_millis(60), most)).await.unwrap_or(false).into())
            }
            "wait" => {
                pause((number(0).max(0.0) as u64).min(LONGEST_WAIT)).await;
                Ok(true.into())
            }
            "say" => {
                now.label = cut(a[0].as_str().unwrap_or_default(), 40);
                self.body.face.status(Status::Working { label: now.label.clone() });
                Ok(true.into())
            }
            other => Err(format!("a loop has no \"{other}\"")),
        }
    }

    /// One step of the program. An error goes to the program, which may know what to do. `now.over` ends it.
    async fn step(&self, now: &mut Now, l: &Loop, text: &str, stop: &Stop) -> Result<Value, String> {
        let line = read_line(text).map_err(|b| b.why)?;
        if !is_for_loops(&line) {
            return Err("in a loop act() takes press, set, type, key, choose, toggle, drag, scroll, window and open".into());
        }
        // The user may have gone somewhere else. Keys go to the window in front, whoever that is.
        let since = Instant::now();
        let front = self.front().await;
        if front != now.front && now.acted.elapsed() > ITS_OWN {
            now.over = Some("another window came to the front".into());
            return Err("stopped".into());
        }
        now.front = front;
        let before = Before { view: now.view.clone(), looped: true, may_ask_name: false, ..l.before.clone() };
        let ready = match self.prepare(&line, before).await {
            Ok(ready) => ready,
            Err(report) => {
                now.view.stale = true;
                now.refused += 1;
                if report.blocked.is_some() || now.refused >= REFUSED {
                    now.over = Some(report.note.clone());
                }
                return Err(report.note);
            }
        };
        if ready.matter.as_ref().is_some_and(|m| !(l.before.free && m.bearable)) || ready.question.is_some() {
            now.over = Some(format!("\"{}\" lasts, so it is not for a loop: write it as a line of its own", cut(text, 80)));
            return Err("stopped".into());
        }
        // A field or a switch says itself what it holds now. For everything else the picture tells.
        let is_checked = matches!(line, Line::Set { .. } | Line::Choose { .. } | Line::Toggle { .. } | Line::Open { .. } | Line::Window { .. });
        let act = match &ready.todo {
            Todo::Act(act, _) if !is_checked => Some(act.clone()),
            _ => None,
        };
        now.took[0] += since.elapsed().as_millis();
        let since = Instant::now();
        let (is_good, changed, note) = match act {
            Some(act) => {
                let print = self.small_look().await;
                let (body, its_stop) = (self.body.clone(), stop.clone());
                let done = blocking(move || body.hands.act(&act, &its_stop)).await.ok_or("the step broke down in the middle")?;
                now.took[1] += since.elapsed().as_millis();
                let since = Instant::now();
                let changed = done.ok && self.moves_within(print, EFFECT).await;
                now.took[2] += since.elapsed().as_millis();
                (done.ok, changed, done.note)
            }
            None => {
                let report = self.carry_out(ready, (0, 0), stop.clone()).await;
                now.took[1] += since.elapsed().as_millis();
                (report.is_good(), report.seen == Some(Seen::Confirmed), report.note)
            }
        };
        (now.view.stale, now.view.fresh, now.acted) = (true, false, Instant::now());
        now.steps += 1;
        if now.steps.is_multiple_of(10) {
            self.body.face.status(Status::Working { label: format!("{} · {}", cut(&now.label, 24), now.steps) });
        }
        if !is_good {
            now.refused += 1;
            if now.refused >= REFUSED {
                now.over = Some(note.clone());
            }
            return Err(note);
        }
        now.empty += u32::from(!changed);
        now.in_a_row = if changed { 0 } else { now.in_a_row + 1 };
        if now.in_a_row >= USELESS {
            now.over = Some(format!("the last {USELESS} steps changed nothing on the screen"));
        }
        Ok(changed.into())
    }

    async fn front(&self) -> Option<isize> {
        let body = self.body.clone();
        blocking(move || body.hands.windows()).await?.into_iter().find(|w| w.front).map(|w| w.hwnd as isize)
    }
}

/// Only what hands do. The rest is for lines, where the user can be asked.
fn is_for_loops(line: &Line) -> bool {
    matches!(
        line,
        Line::Press { .. } | Line::Set { .. } | Line::Type { .. } | Line::Key { .. } | Line::Choose { .. } | Line::Toggle { .. } | Line::Drag { .. } | Line::Scroll { .. } | Line::Window { .. } | Line::Open { .. }
    )
}

/// A place in the numbers of the last picture, the same as @x,y,w,h. Without a picture there are none.
fn placed(mut thing: Value, at: Area, view: &View) -> Value {
    if let Some(p) = &view.picture {
        let ((x, y), (r, b)) = (p.from_desktop(Point::new(at.x, at.y)), p.from_desktop(Point::new(at.right(), at.bottom())));
        (thing["x"], thing["y"], thing["w"], thing["h"]) = (x.into(), y.into(), (r - x).into(), (b - y).into());
    }
    thing
}

fn listed(scene: &Scene, view: &View) -> Value {
    let title = scene.window.as_ref().map(|w| w.title.clone()).unwrap_or_default();
    let items = scene.items.iter().map(|i| {
        let mut one = json!({"n": i.id, "kind": i.kind.word(), "name": i.name, "enabled": i.enabled});
        if let Some(v) = &i.value {
            one["value"] = v.as_str().into();
        }
        if let Some(on) = i.on {
            one["on"] = on.into();
        }
        placed(one, i.area, view)
    });
    json!({"title": title, "items": items.collect::<Vec<_>>(), "more": scene.more})
}

/// The colour of each part of a place, laid out as rows of "rrggbb".
fn colours(eyes: &dyn glider_core::Eyes, area: Area, cols: usize, rows: usize) -> Option<Value> {
    // A few dots for each part are enough, and a small picture is quick.
    let size = |n: usize| (n as u32 * 24).clamp(48, 1600);
    let picture = eyes.look(&Look { at: LookAt::Area(area), max_w: size(cols), max_h: size(rows), sharp: true }).ok()?;
    let mut reader = png::Decoder::new(std::io::Cursor::new(&picture.bytes[..])).read_info().ok()?;
    let mut raw = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut raw).ok()?;
    let (step, w, h) = (info.color_type.samples(), info.width as usize, info.height as usize);
    let dot = |x: usize, y: usize| {
        let at = (y.min(h - 1) * w + x.min(w - 1)) * step;
        [raw[at], raw[at + 1.min(step - 1)], raw[at + 2.min(step - 1)]]
    };
    let rows = (0..rows).map(|r| (0..cols).map(|c| usual(&dot, (c, cols, w), (r, rows, h))).collect::<Vec<_>>());
    Some(rows.collect::<Vec<_>>().into())
}

/// The colour that most of a part has: letters and lines on it do not count.
fn usual(dot: &dyn Fn(usize, usize) -> [u8; 3], (c, cols, w): (usize, usize, usize), (r, rows, h): (usize, usize, usize)) -> String {
    // A part of four dots across needs no more than four looks across.
    let each = |of: usize, size: usize| (size / of.max(1)).clamp(3, 7);
    let (across, down) = (each(cols, w), each(rows, h));
    let spot = |n: usize, of: usize, size: usize, k: usize, each: usize| ((n as f32 + 0.15 + 0.7 * k as f32 / (each - 1) as f32) * size as f32 / of as f32) as usize;
    let dots: Vec<[u8; 3]> = (0..across * down).map(|k| dot(spot(c, cols, w, k % across, across), spot(r, rows, h, k / across, down))).collect();
    let alike = |a: &[u8; 3], b: &[u8; 3]| a.iter().zip(b).all(|(x, y)| x.abs_diff(*y) < 10);
    // Most parts have one colour only.
    if dots.iter().all(|d| *d == dots[0]) {
        return format!("{:02x}{:02x}{:02x}", dots[0][0], dots[0][1], dots[0][2]);
    }
    let best = dots.iter().max_by_key(|a| dots.iter().filter(|b| alike(a, b)).count()).copied().unwrap_or_default();
    format!("{:02x}{:02x}{:02x}", best[0], best[1], best[2])
}
