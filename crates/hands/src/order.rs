//! Reading order: which of many boxes a person looks at first.

use glider_core::Area;

/// Boxes that overlap by this much still count as standing beside each other.
const SLOPPY: i32 = 3;
/// Boxes in boxes in boxes: further than this nobody would call it an order.
const DEEPEST: usize = 100;

/// The order in which a person reads `boxes`: top row first, each row from left to
/// right. Something tall beside several rows, like a side bar, is read on its own.
pub fn reading_order(boxes: &[Area]) -> Vec<usize> {
    let mut order = Vec::with_capacity(boxes.len());
    read((0..boxes.len()).collect(), boxes, 0, &mut order);
    order
}

fn read(mut group: Vec<usize>, boxes: &[Area], depth: usize, order: &mut Vec<usize>) {
    if group.len() < 2 {
        order.append(&mut group);
        return;
    }
    let rows = cut(&group, boxes, |b| (b.y, b.bottom()));
    if rows.len() > 1 && depth < DEEPEST {
        rows.into_iter().for_each(|row| read(row, boxes, depth + 1, order));
        return;
    }
    let mut columns = cut(&group, boxes, |b| (b.x, b.right()));
    if columns.len() < 2 || depth >= DEEPEST {
        // They overlap every way. Go by their top left corners.
        group.sort_by_key(|&n| (boxes[n].y, boxes[n].x, n));
        order.append(&mut group);
    } else if is_one_row(&group, boxes) {
        order.extend(columns.into_iter().flatten());
    } else {
        // Several rows, but the tallest box beside them is in the way of cutting them apart.
        let tallest = group.iter().copied().max_by_key(|&n| boxes[n].h).unwrap_or_default();
        let at = columns.iter().position(|c| c.contains(&tallest)).unwrap_or_default();
        let after = columns.split_off(at + 1);
        let tall = columns.split_off(at);
        for part in [columns, tall, after] {
            read(part.concat(), boxes, depth + 1, order);
        }
    }
}

/// Cuts a group wherever a straight line passes between its boxes.
fn cut(group: &[usize], boxes: &[Area], span: impl Fn(&Area) -> (i32, i32)) -> Vec<Vec<usize>> {
    let mut sorted = group.to_vec();
    sorted.sort_by_key(|&n| (span(&boxes[n]).0, n));
    let mut parts: Vec<Vec<usize>> = Vec::new();
    let mut reach = i32::MIN;
    for n in sorted {
        let (start, end) = span(&boxes[n]);
        match parts.last_mut() {
            Some(part) if start.saturating_add(SLOPPY) < reach => part.push(n),
            _ => parts.push(vec![n]),
        }
        reach = reach.max(end);
    }
    parts
}

/// True if one straight line goes through all of them.
fn is_one_row(group: &[usize], boxes: &[Area]) -> bool {
    let lowest_top = group.iter().map(|&n| boxes[n].y).max();
    let highest_bottom = group.iter().map(|&n| boxes[n].bottom()).min();
    lowest_top < highest_bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_come_before_columns() {
        // Two rows of label and field, made in the wrong order.
        let boxes = [
            Area::new(120, 40, 200, 20),
            Area::new(10, 42, 100, 16),
            Area::new(120, 10, 200, 20),
            Area::new(10, 12, 100, 16),
        ];
        assert_eq!(reading_order(&boxes), vec![3, 2, 1, 0]);
    }

    #[test]
    fn a_side_bar_is_read_to_its_end_first() {
        let side = Area::new(0, 50, 200, 900);
        let boxes = [
            Area::new(210, 60, 600, 30),   // tool bar right of it
            Area::new(210, 100, 600, 800), // the page
            side,
            Area::new(0, 0, 900, 40),   // title across the top
            Area::new(0, 960, 900, 20), // status at the bottom
        ];
        assert_eq!(reading_order(&boxes), vec![3, 2, 0, 1, 4]);
    }

    #[test]
    fn a_tall_box_does_not_mix_up_the_rows_beside_it() {
        // Two buttons, below them a label and its field, and tabs as high as both rows.
        // Between the first button and the second there is a gap, and so there is
        // between the label and the field, but nobody reads downwards there.
        let boxes = [
            Area::new(110, 114, 113, 35),  // Save
            Area::new(235, 114, 150, 35),  // Ask
            Area::new(110, 169, 100, 25),  // Full name:
            Area::new(223, 166, 250, 30),  // its field
            Area::new(810, 114, 313, 75),  // tabs
        ];
        assert_eq!(reading_order(&boxes), vec![0, 1, 2, 3, 4]);
        // The same with the tall one in the middle and rows on both sides.
        let boxes = [
            Area::new(500, 0, 100, 20),
            Area::new(300, 0, 100, 90),
            Area::new(500, 50, 100, 20),
            Area::new(0, 50, 100, 20),
            Area::new(0, 0, 100, 20),
        ];
        assert_eq!(reading_order(&boxes), vec![4, 3, 1, 0, 2]);
    }

    #[test]
    fn a_very_long_row_does_no_harm() {
        let boxes: Vec<Area> = (0..12_000).rev().map(|n| Area::new(n * 10, n % 7, 8, 20)).collect();
        let order = reading_order(&boxes);
        assert_eq!((order[0], order[11_999]), (11_999, 0));
        // A staircase, where every step overlaps the next one.
        let stairs: Vec<Area> = (0..3000).map(|n| Area::new(n * 10, n * 10, 15, 15)).collect();
        assert_eq!(reading_order(&stairs).len(), 3000);
    }

    #[test]
    fn overlapping_boxes_still_give_every_box_once() {
        let boxes = [Area::new(0, 0, 50, 50), Area::new(20, 20, 50, 50), Area::new(-30, 10, 60, 60), Area::default(), Area::default()];
        let mut order = reading_order(&boxes);
        order.sort_unstable();
        assert_eq!(order, vec![0, 1, 2, 3, 4]);
        assert!(reading_order(&[]).is_empty());
    }
}
