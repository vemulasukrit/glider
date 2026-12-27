//! Telling a screen that is still busy from one where only a caret blinks or a video plays.
//!
//! It remembers, for every cell of the screen, how the cell behaved lately. Something that happens
//! once is news. Something that goes on and on in the same place is not worth waiting for.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::RECT;

use crate::grid::Grid;
use crate::still::{bounds, touch};

/// A cell that did nothing for so long starts with a clean record.
const FORGET: u32 = 20_000;
/// Longer pauses than this are not "going on and on".
const PAUSE: u32 = 300;
/// What moved for this long is a video or an animation, and will not stop by itself.
const RESTLESS: u32 = 2_000;
/// Spinners, icons and digits are smaller than this at 100% scaling. They count as going on
/// and on as soon as they changed twice.
const SMALL: f32 = 64.0;

/// What one cell did lately. Times are milliseconds since the judge started.
#[derive(Clone, Copy, Default)]
struct Habit {
    /// When it changed last. Zero means never.
    last: u32,
    /// How long it has been moving, without counting pauses.
    moving: u32,
    times: u32,
}

pub(crate) struct Judge {
    w: i32,
    h: i32,
    scale: f32,
    grid: Grid,
    /// One for every cell of the grid.
    habits: Vec<Habit>,
    start: Instant,
    /// When somebody started watching this time.
    begun: u32,
    /// Cells that last changed before this have shown that they can keep still.
    calm: u32,
}

impl Judge {
    pub fn new(w: i32, h: i32, scale: f32, now: Instant) -> Judge {
        let grid = Grid::new(w, h, 1);
        let habits = vec![Habit::default(); grid.len()];
        // Starting a little early keeps zero free for "never".
        let start = now.checked_sub(Duration::from_millis(1)).unwrap_or(now);
        Judge { w, h, scale, grid, habits, start, begun: 0, calm: 0 }
    }

    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    pub fn begin(&mut self, now: Instant) {
        self.begun = self.ms(now);
    }

    /// Stops watching. Whatever did not move during the last `quiet` is known to keep still.
    pub fn end(&mut self, now: Instant, quiet: Duration) {
        self.calm = self.ms(now).saturating_sub(quiet.as_millis() as u32);
    }

    /// True if one of these changes is worth waiting for. There is at most one box per cell.
    /// `front` says where the front window is, if that is needed to decide.
    pub fn matters(&mut self, changed: &[RECT], now: Instant, front: &dyn Fn() -> Option<RECT>) -> bool {
        let now = self.ms(now);
        let mut news = false;
        for group in self.grid.groups(changed) {
            // Every group has to be judged, because judging is also remembering.
            news |= self.is_news(&group, now, front);
        }
        news
    }

    fn is_news(&mut self, group: &[RECT], now: u32, front: &dyn Fn() -> Option<RECT>) -> bool {
        let (mut often, mut restless) = (0, 0);
        for cell in group {
            let habit = self.remember(cell, now);
            often += usize::from(habit.times > 2);
            restless += usize::from(habit.moving >= RESTLESS);
        }
        // A video always has a few spots that hardly change.
        let most = |n: usize| n * 5 >= group.len() * 4;
        let all = bounds(group);
        if is_caret(&all, self.scale) || self.is_small(&all) && most(often) {
            return false;
        }
        if !most(restless) {
            return true;
        }
        // Something large that keeps moving in the front window is what the user looks at: a game,
        // a full-screen video, a page that scrolls by itself. That screen is not still.
        let large = (all.right - all.left) as i64 * (all.bottom - all.top) as i64 * 4 > self.w as i64 * self.h as i64;
        large && front().is_none_or(|f| touch(&f, &all))
    }

    fn remember(&mut self, cell: &RECT, now: u32) -> Habit {
        let at = self.grid.index(cell);
        let habit = &mut self.habits[at];
        let since = now.saturating_sub(habit.last);
        if habit.last == 0 || since > FORGET {
            *habit = Habit::default();
        } else if habit.last >= self.begun && since <= PAUSE {
            habit.moving += since;
        } else if habit.last <= self.calm || now.saturating_sub(self.begun) > PAUSE {
            habit.moving = 0;
        }
        habit.last = now;
        habit.times += 1;
        *habit
    }

    fn is_small(&self, b: &RECT) -> bool {
        let limit = (SMALL * self.scale) as i32;
        b.right - b.left <= limit && b.bottom - b.top <= limit
    }

    fn ms(&self, now: Instant) -> u32 {
        now.saturating_duration_since(self.start).as_millis() as u32
    }
}

/// A thin upright line. Typing next to it makes the box wider, so that still counts.
pub(crate) fn is_caret(b: &RECT, scale: f32) -> bool {
    let (w, h) = ((b.right - b.left) as f32, (b.bottom - b.top) as f32);
    w <= (3.0 * scale).ceil() && h >= 2.0 * w && h >= 8.0 && h <= 90.0 * scale
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::tests::{cells, rect};

    const W: i32 = 2256;
    const H: i32 = 1504;

    /// A screen at 150% where time only passes when the test says so.
    struct Scene {
        judge: Judge,
        now: Instant,
        front: Option<RECT>,
    }

    impl Scene {
        fn new() -> Scene {
            let now = Instant::now();
            let mut judge = Judge::new(W, H, 1.5, now);
            judge.begin(now);
            Scene { judge, now, front: Some(rect(0, 0, W, H)) }
        }

        fn wait(&mut self, ms: u64) {
            self.now += Duration::from_millis(ms);
        }

        fn change(&mut self, area: RECT) -> bool {
            let front = self.front;
            self.judge.matters(&cells(area), self.now, &|| front)
        }

        /// How many of the changes mattered, when this area changes again and again.
        fn repeat(&mut self, area: RECT, times: u32, every_ms: u64) -> u32 {
            (0..times)
                .map(|_| {
                    self.wait(every_ms);
                    u32::from(self.change(area))
                })
                .sum()
        }

        /// One settle() ends, `still_ms` after the last change. Later the next one starts.
        fn pause(&mut self, still_ms: u64, away_ms: u64) {
            self.wait(still_ms);
            self.judge.end(self.now, Duration::from_millis(250));
            self.wait(away_ms);
            self.judge.begin(self.now);
        }
    }

    #[test]
    fn a_blinking_caret_never_matters() {
        let mut s = Scene::new();
        assert_eq!(s.repeat(rect(500, 333, 3, 30), 10, 530), 0);
        assert!(s.change(rect(500, 333, 14, 30)), "a typed letter does");
    }

    #[test]
    fn a_spinner_stops_mattering_at_once_but_new_things_never_do() {
        let mut s = Scene::new();
        assert_eq!(s.repeat(rect(700, 90, 48, 48), 60, 16), 2);
        // Text that is being written lands in new cells all the time.
        for n in 0..40 {
            s.wait(50);
            s.change(rect(700, 90, 48, 48));
            assert!(s.change(rect(100 + n * 20, 600, 18, 24)), "word {n}");
        }
    }

    #[test]
    fn a_small_video_stops_mattering_after_a_while() {
        let video = rect(1500, 200, 600, 340);
        let mut s = Scene::new();
        let mattered = s.repeat(video, 200, 33);
        assert!((55..=65).contains(&mattered), "for two seconds, not {mattered} pictures");
        s.pause(20, 4_000);
        assert_eq!(s.repeat(video, 5, 33), 0, "remembered the next time");
        assert!(s.change(rect(1200, 100, 900, 800)), "a new page is not the video");
        s.wait(FORGET as u64 + 1);
        assert!(s.change(video), "forgotten after a long pause");
    }

    #[test]
    fn a_large_video_only_matters_in_front() {
        let video = rect(0, 100, 1500, 1200);
        let mut s = Scene::new();
        assert_eq!(s.repeat(video, 200, 33), 200);
        s.front = Some(rect(1600, 0, 600, 1500));
        assert_eq!(s.repeat(video, 20, 33), 0);
    }

    #[test]
    fn scrolling_step_by_step_always_matters() {
        let list = rect(0, 200, 700, 800);
        let mut s = Scene::new();
        for step in 0..30 {
            // A third of a second of smooth scrolling, then rest.
            assert_eq!(s.repeat(list, 20, 16), 20, "step {step}");
            s.pause(250, 1_500);
        }
    }
}
