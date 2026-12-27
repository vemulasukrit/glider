//! The screen as squares of [`CELL`] pixels, and which changed squares belong together.

use windows::Win32::Foundation::RECT;

/// The screen is compared in squares of this many pixels. The shader knows it too.
pub(crate) const CELL: i32 = 16;

pub(crate) struct Grid {
    w: i32,
    h: i32,
    /// Changes at most this many cells apart belong together.
    reach: usize,
    /// Cells in one row, with `reach` empty ones at both ends so that every cell has neighbours.
    across: usize,
    /// Scratch space for grouping: one more than the number of the changed box in that cell.
    spots: Vec<u32>,
}

impl Grid {
    pub fn new(w: i32, h: i32, reach: usize) -> Grid {
        let line = |v: i32| (v / CELL) as usize + 1 + 2 * reach;
        Grid { w, h, reach, across: line(w), spots: vec![0; line(w) * line(h)] }
    }

    /// How many numbers [`Grid::index`] can give.
    pub fn len(&self) -> usize {
        self.spots.len()
    }

    /// Which cell a box is in.
    pub fn index(&self, cell: &RECT) -> usize {
        let x = (cell.left.clamp(0, self.w - 1) / CELL) as usize;
        let y = (cell.top.clamp(0, self.h - 1) / CELL) as usize;
        (y + self.reach) * self.across + x + self.reach
    }

    /// Puts changes in neighbouring cells together: what moves side by side belongs together.
    /// There must be at most one box per cell.
    pub fn groups(&mut self, changed: &[RECT]) -> Vec<Vec<RECT>> {
        for (n, cell) in changed.iter().enumerate() {
            let at = self.index(cell);
            self.spots[at] = n as u32 + 1;
        }
        let mut groups = Vec::new();
        for cell in changed {
            let at = self.index(cell);
            if std::mem::take(&mut self.spots[at]) == 0 {
                continue; // it already joined another group
            }
            let mut group = vec![*cell];
            let mut done = 0;
            while let Some(cell) = group.get(done) {
                done += 1;
                let corner = self.index(cell) - self.reach * (self.across + 1);
                for row in 0..=2 * self.reach {
                    let start = corner + row * self.across;
                    for spot in &mut self.spots[start..=start + 2 * self.reach] {
                        if let Some(n) = std::mem::take(spot).checked_sub(1) {
                            group.push(changed[n as usize]);
                        }
                    }
                }
            }
            groups.push(group);
        }
        groups
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT { left: x, top: y, right: x + w, bottom: y + h }
    }

    /// Cuts an area at the cell borders, the way the comparison reports it.
    pub(crate) fn cells(a: RECT) -> Vec<RECT> {
        let mut out = Vec::new();
        for y in a.top / CELL..=(a.bottom - 1) / CELL {
            for x in a.left / CELL..=(a.right - 1) / CELL {
                out.push(RECT {
                    left: a.left.max(x * CELL),
                    top: a.top.max(y * CELL),
                    right: a.right.min((x + 1) * CELL),
                    bottom: a.bottom.min((y + 1) * CELL),
                });
            }
        }
        out
    }

    #[test]
    fn neighbours_are_grouped() {
        const W: i32 = 2256;
        const H: i32 = 1504;
        for reach in 1..=3 {
            let mut grid = Grid::new(W, H, reach);
            let mut both = cells(rect(0, 0, 40, 40));
            both.extend(cells(rect(W - 20, H - 20, 20, 20)));
            let groups = grid.groups(&both);
            assert_eq!(groups.iter().map(Vec::len).collect::<Vec<_>>(), [9, 4]);
            assert!(grid.spots.iter().all(|n| *n == 0), "the scratch space must be clean again");
            assert_eq!(grid.groups(&cells(rect(0, 0, W, H))).len(), 1);

            // Two cells with `reach` cells between them are too far apart, one less is near enough.
            let pair = |gap: i32| [rect(320, 320, 16, 16), rect(336 + gap * 16, 320, 16, 16)];
            assert_eq!(grid.groups(&pair(reach as i32)).len(), 2);
            assert_eq!(grid.groups(&pair(reach as i32 - 1)).len(), 1);
        }
    }
}
