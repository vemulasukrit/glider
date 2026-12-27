//! A pretend desktop for tests: the real graphics code on Windows' software renderer, but
//! nobody's real screen.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use glider_core::{Area, Point, Screen};
use windows::Win32::Foundation::RECT;

use crate::card::tests::{painted, soft_card};
use crate::card::{Card, Sheet};
use crate::desk::World;
use crate::lock::{lock, wait};
use crate::port::{Fresh, Port, Trouble, whole};
use crate::screens::{Place, rect_on};
use crate::still::clip;

pub(crate) type Colour = [u8; 3];

/// Every position has another colour, so a picture shows exactly where it is from.
pub(crate) fn pattern(x: i32, y: i32) -> Colour {
    [(x * 5 % 251) as u8, (y * 7 % 241) as u8, ((x / 40 + y / 30) * 50 % 256) as u8]
}

#[derive(Default)]
pub(crate) struct FakeDesk {
    boards: Mutex<Vec<Arc<Board>>>,
    pub front: Mutex<Option<Area>>,
    /// Windows starts no more threads.
    pub no_threads: AtomicBool,
}

/// One pretend screen.
pub(crate) struct Board {
    pub area: Area,
    main: bool,
    turn: u32,
    /// Pretends to be another graphics card.
    luid: Option<i64>,
    inside: Mutex<Inside>,
    bell: Condvar,
}

#[derive(Default)]
struct Inside {
    pixels: Vec<Colour>,
    dirty: Vec<RECT>,
    /// What goes wrong the next times somebody opens the screen.
    closed: VecDeque<Trouble>,
    /// What goes wrong while somebody waits for changes.
    broken: Option<Trouble>,
    copying: bool,
    opened: u32,
    open: bool,
    /// Somebody waits for changes, and there are none.
    idle: bool,
    looks: u32,
}

impl Board {
    pub fn new(area: Area) -> Board {
        let pixels = (0..area.h).flat_map(|y| (0..area.w).map(move |x| pattern(x, y))).collect();
        let main = (area.x, area.y) == (0, 0);
        let inside = Mutex::new(Inside { pixels, ..Inside::default() });
        Board { area, main, turn: 0, luid: None, inside, bell: Condvar::new() }
    }

    pub fn turned(self, turn: u32) -> Board {
        Board { turn, ..self }
    }

    pub fn on_card(self, luid: i64) -> Board {
        Board { luid: Some(luid), ..self }
    }

    pub fn copying(self) -> Board {
        lock(&self.inside).copying = true;
        self
    }

    /// Paints part of the desktop in one colour. Returns when everybody watching has seen it.
    pub fn paint(&self, area: Area, colour: Colour) {
        self.draw(area, |_, _| Some(colour));
        self.wait_until_seen();
    }

    /// Draws again what is there already, like a program that repaints for no reason.
    pub fn repaint(&self, area: Area) {
        self.draw(area, |_, _| None);
        self.wait_until_seen();
    }

    /// Changes pixels without waiting for anybody.
    pub fn draw(&self, area: Area, colour: impl Fn(i32, i32) -> Option<Colour>) {
        let part = clip(&rect_on(self.area, area), self.area.w, self.area.h);
        let mut inside = lock(&self.inside);
        for y in part.top..part.bottom {
            for x in part.left..part.right {
                if let Some(colour) = colour(x, y) {
                    inside.pixels[(y * self.area.w + x) as usize] = colour;
                }
            }
        }
        inside.dirty.push(part);
        inside.idle = false;
        self.bell.notify_all();
    }

    pub fn wait_until_seen(&self) {
        let start = Instant::now();
        let mut inside = lock(&self.inside);
        while inside.open && !inside.idle && !inside.copying && start.elapsed() < Duration::from_secs(5) {
            inside = wait(&self.bell, inside, Duration::from_millis(5));
        }
    }

    pub fn colour(&self, x: i32, y: i32) -> Colour {
        lock(&self.inside).pixels[((y - self.area.y) * self.area.w + x - self.area.x) as usize]
    }

    pub fn fail_to_open(&self, troubles: &[Trouble]) {
        lock(&self.inside).closed.extend(troubles.iter().cloned());
    }

    pub fn break_down(&self, trouble: Trouble) {
        lock(&self.inside).broken = Some(trouble);
        self.bell.notify_all();
    }

    pub fn is_open(&self) -> bool {
        lock(&self.inside).open
    }

    pub fn times_opened(&self) -> u32 {
        lock(&self.inside).opened
    }

    pub fn times_looked(&self) -> u32 {
        lock(&self.inside).looks
    }

    fn place(&self) -> Place {
        let device = format!("board at {},{}", self.area.x, self.area.y);
        let screen = Screen { area: self.area, work: self.area, scale: 1.0, main: self.main, name: device.clone() };
        Place { screen, device }
    }

    /// The image the way Windows stores it for a turned screen.
    fn stored(&self, card: &Card) -> Sheet {
        let (w, h) = (self.area.w, self.area.h);
        let pixels = lock(&self.inside).pixels.clone();
        let at = |x: i32, y: i32| pixels[(y * w + x) as usize];
        match self.turn {
            1 => painted(card, h as u32, w as u32, |x, y| at(w - 1 - y, x)),
            2 => painted(card, w as u32, h as u32, |x, y| at(w - 1 - x, h - 1 - y)),
            3 => painted(card, h as u32, w as u32, |x, y| at(y, h - 1 - x)),
            _ => painted(card, w as u32, h as u32, at),
        }
    }
}

struct FakePort {
    board: Arc<Board>,
    card: Card,
    first: bool,
    dead: bool,
}

impl FakePort {
    fn new(board: Arc<Board>) -> FakePort {
        FakePort { card: fake_card(board.luid), board, first: true, dead: false }
    }

    fn wait(&self, limit: Duration) -> Result<Option<Vec<RECT>>, Trouble> {
        let end = Instant::now() + limit;
        let mut inside = lock(&self.board.inside);
        loop {
            if let Some(trouble) = inside.broken.take() {
                return Err(trouble);
            }
            if self.first || !inside.dirty.is_empty() {
                inside.idle = false;
                return Ok(Some(std::mem::take(&mut inside.dirty)));
            }
            inside.idle = true;
            self.board.bell.notify_all();
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            inside = wait(&self.board.bell, inside, left);
        }
    }
}

impl Port for FakePort {
    fn open(&mut self) -> Result<(), Trouble> {
        if std::mem::take(&mut self.dead) {
            self.card = fake_card(self.board.luid);
        }
        let mut inside = lock(&self.board.inside);
        inside.opened += 1;
        if let Some(trouble) = inside.closed.pop_front() {
            return Err(trouble);
        }
        (inside.open, self.first) = (true, true);
        Ok(())
    }

    fn close(&mut self) {
        let mut inside = lock(&self.board.inside);
        (inside.open, inside.idle) = (false, false);
        self.board.bell.notify_all();
    }

    fn next(&mut self, limit: Duration, want: &[RECT]) -> Result<Option<Fresh>, Trouble> {
        lock(&self.board.inside).looks += 1;
        let parts = if self.copying().is_some() {
            want.to_vec()
        } else {
            match self.wait(limit) {
                Ok(Some(_)) if self.first => vec![whole(self.board.area.w, self.board.area.h)],
                Ok(Some(parts)) => parts,
                Ok(None) => return Ok(None),
                Err(trouble) => {
                    self.dead = trouble == Trouble::Device;
                    return Err(trouble);
                }
            }
        };
        self.first = false;
        Ok(Some(Fresh { texture: self.board.stored(&self.card).texture, turn: self.board.turn, parts }))
    }

    fn catch_up(&self) -> Duration {
        Duration::from_millis(5)
    }

    fn card(&self) -> Option<&Card> {
        Some(&self.card)
    }

    fn copying(&self) -> Option<&str> {
        lock(&self.board.inside).copying.then_some("this is a test")
    }
}

impl Drop for FakePort {
    fn drop(&mut self) {
        self.close();
    }
}

fn fake_card(luid: Option<i64>) -> Card {
    let mut card = soft_card();
    card.luid = luid.unwrap_or(card.luid);
    card
}

impl FakeDesk {
    pub fn new(boards: impl IntoIterator<Item = Board>) -> Arc<FakeDesk> {
        let desk = FakeDesk::default();
        desk.show(boards);
        Arc::new(desk)
    }

    /// From now on these are all the screens there are.
    pub fn show(&self, boards: impl IntoIterator<Item = Board>) {
        *lock(&self.boards) = boards.into_iter().map(Arc::new).collect();
    }

    pub fn show_again(&self, board: &Arc<Board>) {
        *lock(&self.boards) = vec![board.clone()];
    }

    pub fn board(&self, n: usize) -> Arc<Board> {
        lock(&self.boards)[n].clone()
    }
}

/// Lets the eyes look at a [`FakeDesk`].
pub(crate) struct FakeWorld(pub Arc<FakeDesk>);

impl World for FakeWorld {
    fn places(&self) -> Vec<Place> {
        lock(&self.0.boards).iter().map(|b| b.place()).collect()
    }

    fn port(&self, place: &Place) -> Box<dyn Port> {
        let board = lock(&self.0.boards).iter().find(|b| b.place() == *place).cloned();
        Box::new(FakePort::new(board.expect("a port is only opened for a screen that exists")))
    }

    fn front(&self) -> Option<Area> {
        *lock(&self.0.front)
    }

    fn pointer(&self) -> Option<Point> {
        None
    }

    fn home(&self) -> Result<i64> {
        Ok(soft_card().luid)
    }

    fn card(&self, luid: i64) -> Result<Card> {
        Ok(fake_card(Some(luid)))
    }

    fn thread(&self, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        if self.0.no_threads.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::OutOfMemory, "this is a test"));
        }
        std::thread::Builder::new().spawn(work).map(|_| ())
    }
}
