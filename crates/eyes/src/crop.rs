//! Which small pictures show everything that is new on the screen.
//!
//! A model pays for every pixel it is shown, and it takes longer the more there are. So a step
//! that changed one button should cost one small picture, not another one of the whole screen.

use glider_core::Area;

/// Models cut pictures into tiles of this many pixels and charge for every tile they touch.
pub(crate) const TILE: i32 = 28;
/// So much of the surroundings is shown, for the model to recognise what it is looking at.
const MARGIN: i32 = 20;
/// Smaller pictures cost hardly less and say little.
const LEAST: (i32, i32) = (8 * TILE, 4 * TILE);
/// One more picture costs about as much as so many more pixels.
const EXTRA: i64 = 24 * (TILE * TILE) as i64;
/// More pictures than this are confusing.
const MOST: usize = 3;
/// Longer lists than this are of no use to anybody.
const LONG: usize = 40;

/// One small picture: the part of the desktop, and the size it is shown at.
pub(crate) type Crop = (Area, (i32, i32));

/// What to show of a picture that covers `covers` at `size`, when only `news` changed.
///
/// `limit` is the largest size a picture may have. `None` if so much changed that showing
/// everything is just as good.
pub(crate) fn crops(news: &[Area], covers: Area, size: (i32, i32), limit: (u32, u32)) -> Option<Vec<Crop>> {
    if news.is_empty() {
        return Some(Vec::new());
    }
    let parts = join(news.iter().map(|a| surroundings(*a, covers)).collect());
    let whole = pixels(size.0, size.1) as f64;
    let needed = parts.iter().map(|p| pixels(p.w, p.h)).sum::<i64>() as f64;
    let least = (size.0 as f64 / covers.w as f64).min(1.0);
    if needed * least * least > whole / 2.0 {
        return None;
    }
    // Small parts are shown as sharp as they are. Larger ones shrink, but never below the scale
    // of the whole picture, and all together they stay far cheaper than that.
    let fits = |p: &Area| (limit.0 as f64 / p.w as f64).min(limit.1 as f64 / p.h as f64);
    let largest = parts.iter().map(fits).fold(1.0, f64::min);
    let scale = (whole / 4.0 / needed).sqrt().max(least).min(largest);
    Some(parts.into_iter().map(|p| whole_tiles(p, scale, covers, limit)).collect())
}

fn pixels(w: i32, h: i32) -> i64 {
    w as i64 * h as i64
}

/// The part together with what is around it, moved to where there is something to see.
fn surroundings(part: Area, covers: Area) -> Area {
    let part = part.grow(MARGIN);
    resize(part, part.w.max(LEAST.0), part.h.max(LEAST.1), covers)
}

/// Another size around the same middle, but inside of `covers`.
fn resize(a: Area, w: i32, h: i32, covers: Area) -> Area {
    let (w, h) = (w.min(covers.w), h.min(covers.h));
    let x = (a.x - (w - a.w) / 2).clamp(covers.x, covers.right() - w);
    let y = (a.y - (h - a.h) / 2).clamp(covers.y, covers.bottom() - h);
    Area::new(x, y, w, h)
}

/// Puts pictures together as long as that is cheaper, or there are too many.
fn join(mut parts: Vec<Area>) -> Vec<Area> {
    let price = |a: Area| pixels(a.w, a.h) + EXTRA;
    loop {
        let pairs = (0..parts.len()).flat_map(|i| (i + 1..parts.len()).map(move |k| (i, k)));
        let saving = |(i, k): (usize, usize)| price(parts[i]) + price(parts[k]) - price(parts[i].union(parts[k]));
        let best = pairs.map(|pair| (saving(pair), pair)).max_by_key(|(saving, _)| *saving);
        match best {
            Some((saving, (i, k))) if saving >= 0 || parts.len() > MOST => {
                let other = parts.swap_remove(k);
                parts[i] = parts[i].union(other);
            }
            _ => return parts,
        }
    }
}

/// Shows a little more on the sides, because tiles are paid for completely or not at all.
fn whole_tiles(part: Area, scale: f64, covers: Area, limit: (u32, u32)) -> Crop {
    let side = |length: i32, most: i32, limit: u32| {
        let limit = limit.clamp(1, i32::MAX as u32) as i32;
        let shown = (length as f64 * scale / TILE as f64).ceil() as i32 * TILE;
        let wanted = (shown as f64 / scale).round() as i32;
        if shown <= limit && wanted <= most {
            (wanted, shown)
        } else {
            (length, ((length as f64 * scale).round() as i32).clamp(1, limit))
        }
    };
    let ((w, shown_w), (h, shown_h)) = (side(part.w, covers.w, limit.0), side(part.h, covers.h, limit.1));
    (resize(part, w, h, covers), (shown_w, shown_h))
}

/// Makes one box of several in the same region if there are very many.
pub(crate) fn shorten(areas: Vec<Area>, covers: Area) -> Vec<Area> {
    if areas.len() <= LONG {
        return areas;
    }
    let mut regions = [Area::default(); LONG];
    for area in areas {
        let middle = area.center();
        let (x, y) = (pixels(middle.x - covers.x, 8) / covers.w as i64, pixels(middle.y - covers.y, 5) / covers.h as i64);
        let region = &mut regions[(y.clamp(0, 4) * 8 + x.clamp(0, 7)) as usize];
        *region = region.union(area);
    }
    regions.into_iter().filter(|r| !r.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area::new(-2256, 100, 2256, 1504);
    const SIZE: (i32, i32) = (1176, 784);
    const LIMIT: (u32, u32) = (1176, 784);

    fn plan(news: &[Area]) -> Option<Vec<Crop>> {
        let crops = crops(news, SCREEN, SIZE, LIMIT)?;
        for (area, (w, h)) in &crops {
            assert_eq!(area.intersect(SCREEN), *area, "outside of the screen");
            assert!(*w <= 1176 && *h <= 784 && *w <= area.w && *h <= area.h, "{area:?} at {w}x{h}");
            let (sx, sy) = (*w as f64 / area.w as f64, *h as f64 / area.h as f64);
            assert!((sx / sy - 1.0).abs() < 0.02, "{area:?} at {w}x{h} is out of shape");
            assert!(sx > 0.99 * 1176.0 / 2256.0, "worse than the whole picture");
        }
        for n in news {
            assert!(crops.iter().any(|(a, _)| a.intersect(*n) == *n), "{n:?} is not shown");
        }
        let cost: i32 = crops.iter().map(|(_, (w, h))| w * h).sum();
        assert!(cost < SIZE.0 * SIZE.1 * 6 / 10, "{cost} pixels is no saving");
        Some(crops)
    }

    #[test]
    fn a_small_change_is_a_small_sharp_picture() {
        let crops = plan(&[Area::new(-1000, 700, 60, 24)]).unwrap();
        assert_eq!(crops.len(), 1);
        let (area, size) = crops[0];
        assert_eq!((size, (area.w, area.h)), ((224, 112), (224, 112)), "one to one, in whole tiles");
        assert!(size.0 * size.1 * 30 < SIZE.0 * SIZE.1, "far cheaper than everything");
        // Also in the corners of the screen.
        for corner in [Area::new(-2256, 100, 9, 9), Area::new(-9, 1595, 9, 9)] {
            assert_eq!(plan(&[corner]).unwrap()[0].1, (224, 112));
        }
    }

    #[test]
    fn near_things_share_a_picture_and_far_things_do_not() {
        let (button, message) = (Area::new(-1500, 400, 90, 30), Area::new(-1480, 460, 200, 20));
        let clock = Area::new(-80, 1570, 60, 20);
        assert_eq!(plan(&[button, message]).unwrap().len(), 1);
        assert_eq!(plan(&[button, message, clock]).unwrap().len(), 2);
        let many: Vec<Area> = (0..5).map(|n| Area::new(-2200 + n * 500, 120 + n * 300, 30, 30)).collect();
        assert!(plan(&many).is_none_or(|crops| crops.len() <= MOST));
    }

    #[test]
    fn larger_changes_shrink_and_most_of_the_screen_is_all_of_it() {
        let (area, size) = plan(&[Area::new(-1800, 300, 900, 600)]).unwrap()[0];
        assert!(size.0 < area.w, "a dialog is shown smaller than it is");
        plan(&[Area::new(-2256, 100, 2256, 30)]).unwrap(); // wider than a picture may be
        assert!(plan(&[Area::new(-2256, 100, 2256, 1100)]).is_none());
        assert!(plan(&[SCREEN]).is_none());
    }

    #[test]
    fn strange_sizes_work_too() {
        for covers in [Area::new(0, 0, 1, 1), Area::new(5, 5, 40, 3000), Area::new(0, 0, 100, 60)] {
            for limit in [(1, 1), (30, 5000), (4000, 4000)] {
                let size = crate::picture::fit(covers.w, covers.h, limit.0, limit.1);
                for (area, (w, h)) in crops(&[Area::new(covers.x, covers.y, 1, 1)], covers, size, limit).into_iter().flatten() {
                    assert_eq!(area.intersect(covers), area);
                    assert!(w > 0 && h > 0 && w <= limit.0 as i32 && h <= limit.1 as i32, "{covers:?} {limit:?}: {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn long_lists_become_short_ones_that_cover_the_same() {
        let many: Vec<Area> = (0..900).map(|n| Area::new(-2256 + n % 30 * 75, 100 + n / 30 * 50, 10, 10)).collect();
        let short = shorten(many.clone(), SCREEN);
        assert!(short.len() <= LONG);
        assert!(many.iter().all(|m| short.iter().any(|s| s.intersect(*m) == *m)));
        assert_eq!(shorten(many[..3].to_vec(), SCREEN), many[..3]);
        plan(&short[..1]);
    }
}
