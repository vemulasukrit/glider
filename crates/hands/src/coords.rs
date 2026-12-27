//! Sums with screen positions. Nothing here asks Windows anything, so layouts
//! this PC does not have (a screen to the left, mixed scaling) can be tested too.

use glider_core::{Area, Point};
use windows::Win32::Foundation::{POINT, RECT};

pub fn area_of(r: RECT) -> Area {
    Area::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

pub fn to_win(p: Point) -> POINT {
    POINT { x: p.x, y: p.y }
}

pub fn from_win(p: POINT) -> Point {
    Point::new(p.x, p.y)
}

/// A desktop position as `SendInput` wants it: 0 to 65535 across all screens together.
pub fn absolute(p: Point, desktop: Area) -> (i32, i32) {
    (spread(p.x - desktop.x, desktop.w), spread(p.y - desktop.y, desktop.h))
}

/// Rounds up, because Windows rounds down when it turns the number back into a pixel.
fn spread(offset: i32, size: i32) -> i32 {
    let size = i64::from(size.max(1));
    let offset = i64::from(offset).clamp(0, size - 1);
    ((offset * 65536 + size - 1) / size) as i32
}

/// A pen position counts from the top left corner of all screens together.
pub fn pen_spot(p: Point, desktop: Area) -> POINT {
    POINT { x: p.x - desktop.x, y: p.y - desktop.y }
}

/// Two positions squeezed into one number, the way mouse messages carry them.
/// Each half is a signed 16-bit number, so positions left of the main screen survive.
pub fn pack(x: i32, y: i32) -> isize {
    ((((y & 0xFFFF) << 16) | (x & 0xFFFF)) as u32) as isize
}

pub fn distance(a: Point, b: Point) -> f64 {
    f64::from(a.x - b.x).hypot(f64::from(a.y - b.y))
}

/// What is left of `whole` once every box in `covers` is cut out of it.
pub fn uncovered(whole: Area, covers: &[Area]) -> Vec<Area> {
    let mut left = vec![whole];
    left.retain(|a| !a.is_empty());
    for cover in covers {
        left = left.into_iter().flat_map(|part| cut_out(part, *cover)).collect();
        if left.is_empty() {
            break;
        }
    }
    left
}

/// Up to four boxes around the hole `cover` makes in `part`.
fn cut_out(part: Area, cover: Area) -> Vec<Area> {
    let hole = part.intersect(cover);
    if hole.is_empty() {
        return vec![part];
    }
    [
        Area::new(part.x, part.y, part.w, hole.y - part.y),
        Area::new(part.x, hole.bottom(), part.w, part.bottom() - hole.bottom()),
        Area::new(part.x, hole.y, hole.x - part.x, hole.h),
        Area::new(hole.right(), hole.y, part.right() - hole.right(), hole.h),
    ]
    .into_iter()
    .filter(|a| !a.is_empty())
    .collect()
}

/// The best place to press inside `target` when other windows cover some of it:
/// its middle if that is free, otherwise the middle of the biggest free part.
pub fn free_spot(target: Area, covers: &[Area]) -> Option<Point> {
    if target.is_empty() {
        return None;
    }
    let middle = target.center();
    if !covers.iter().any(|c| c.contains(middle)) {
        return Some(middle);
    }
    uncovered(target, covers)
        .into_iter()
        .filter(|a| a.w >= 4 && a.h >= 4)
        .max_by_key(|a| i64::from(a.w) * i64::from(a.h))
        .map(Area::center)
}

/// Places along a drag. Starts slowly and ends slowly, like a hand: some programs
/// only notice a drag once the pointer has crept a few pixels away.
pub fn glide(from: Point, to: Point) -> Vec<Point> {
    let far = distance(from, to);
    let count = ((far / 24.0).ceil() as i32).clamp(8, 60);
    (1..=count)
        .map(|n| {
            let t = f64::from(n) / f64::from(count);
            let eased = t * t * (3.0 - 2.0 * t);
            let along = |a: i32, b: i32| (f64::from(a) + f64::from(b - a) * eased).round() as i32;
            Point::new(along(from.x, to.x), along(from.y, to.y))
        })
        .collect()
}

/// The left or right half of the part of a screen the taskbar leaves free.
pub fn half(work: Area, left: bool) -> Area {
    let first = work.w / 2;
    if left { Area::new(work.x, work.y, first, work.h) } else { Area::new(work.x + first, work.y, work.w - first, work.h) }
}

/// The box to ask Windows for, so that the *visible* part of a window fills `wanted`.
/// Windows 10 and 11 add an invisible border to most windows, for easier resizing.
pub fn with_hidden_border(wanted: Area, outer: Area, visible: Area) -> Area {
    if outer.is_empty() || visible.is_empty() {
        return wanted;
    }
    let border = |n: i32| n.clamp(0, 32);
    let (left, top) = (border(visible.x - outer.x), border(visible.y - outer.y));
    let (right, bottom) = (border(outer.right() - visible.right()), border(outer.bottom() - visible.bottom()));
    Area::new(wanted.x - left, wanted.y - top, wanted.w + left + right, wanted.h + top + bottom)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How Windows turns the number back into a pixel.
    fn pixel(n: i32, start: i32, size: i32) -> i32 {
        ((i64::from(n) * i64::from(size)) / 65536) as i32 + start
    }

    #[test]
    fn every_pixel_survives_the_trip_through_send_input() {
        // One laptop screen; a second screen to the left and higher up; a wide wall of screens.
        let layouts = [
            Area::new(0, 0, 2256, 1504),
            Area::new(-1920, -312, 1920 + 2256, 1816),
            Area::new(-3840, 0, 11520, 2160),
        ];
        for d in layouts {
            for x in d.x..d.right() {
                let (n, _) = absolute(Point::new(x, d.y), d);
                assert_eq!(pixel(n, d.x, d.w), x, "{d:?}");
                assert!((0..=65535).contains(&n));
            }
            for y in d.y..d.bottom() {
                let (_, n) = absolute(Point::new(d.x, y), d);
                assert_eq!(pixel(n, d.y, d.h), y, "{d:?}");
            }
        }
    }

    #[test]
    fn positions_outside_the_desktop_stay_on_its_edge() {
        let d = Area::new(-100, 0, 200, 100);
        assert_eq!(absolute(Point::new(-5000, -5000), d), (0, 0));
        let (x, y) = absolute(Point::new(5000, 5000), d);
        assert_eq!((pixel(x, d.x, d.w), pixel(y, d.y, d.h)), (99, 99));
        assert_eq!(absolute(Point::new(3, 3), Area::default()), (0, 0), "no screens at all must not divide by zero");
    }

    #[test]
    fn pen_positions_count_from_the_corner_of_all_screens() {
        let d = Area::new(-1920, -312, 4176, 1816);
        let p = pen_spot(Point::new(-1920, -312), d);
        assert_eq!((p.x, p.y), (0, 0));
        let p = pen_spot(Point::new(0, 0), d);
        assert_eq!((p.x, p.y), (1920, 312));
    }

    #[test]
    fn packed_positions_keep_their_sign() {
        for (x, y) in [(0, 0), (10, 20), (-1, -1), (-1920, 300), (4000, -200)] {
            let n = pack(x, y);
            assert_eq!((i32::from(n as u16 as i16), i32::from((n >> 16) as u16 as i16)), (x, y));
        }
    }

    #[test]
    fn cutting_out_keeps_exactly_the_rest() {
        let whole = Area::new(-10, -10, 30, 20);
        let covers = [Area::new(0, 0, 5, 5), Area::new(3, 3, 100, 2), Area::new(-10, -10, 1, 1)];
        let parts = uncovered(whole, &covers);
        for x in whole.x..whole.right() {
            for y in whole.y..whole.bottom() {
                let p = Point::new(x, y);
                let free = !covers.iter().any(|c| c.contains(p));
                assert_eq!(parts.iter().filter(|a| a.contains(p)).count(), usize::from(free), "{p:?}");
            }
        }
        assert!(uncovered(whole, &[whole.grow(1)]).is_empty());
        assert_eq!(uncovered(whole, &[]), vec![whole]);
    }

    #[test]
    fn a_half_covered_button_is_pressed_where_it_shows() {
        let button = Area::new(100, 100, 100, 40);
        assert_eq!(free_spot(button, &[]), Some(Point::new(150, 120)));
        let spot = free_spot(button, &[Area::new(0, 0, 160, 400)]).expect("the right part is free");
        assert!(spot.x >= 160 && button.contains(spot));
        assert_eq!(free_spot(button, &[button]), None);
        assert_eq!(free_spot(Area::default(), &[]), None);
    }

    #[test]
    fn a_drag_starts_gently_and_ends_exactly() {
        let (a, b) = (Point::new(-300, 40), Point::new(500, 900));
        let path = glide(a, b);
        assert_eq!(path.last(), Some(&b));
        assert!(distance(a, path[0]) < 30.0);
        assert!(path.len() >= 8 && path.len() <= 60);
        assert_eq!(glide(a, a).last(), Some(&a));
    }

    #[test]
    fn halves_meet_in_the_middle_and_allow_for_the_hidden_border() {
        let work = Area::new(-1921, 0, 1921, 1040);
        let (l, r) = (half(work, true), half(work, false));
        assert_eq!(l.right(), r.x);
        assert_eq!(r.right(), work.right());
        let outer = Area::new(93, 100, 814, 607);
        let visible = Area::new(100, 100, 800, 600);
        assert_eq!(with_hidden_border(l, outer, visible), Area::new(l.x - 7, 0, l.w + 14, l.h + 7));
        assert_eq!(with_hidden_border(l, Area::default(), visible), l);
    }
}
