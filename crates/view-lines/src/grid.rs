//! A flat grid over the sheet that finds what lies near a triangle or a segment.

use crate::vector::V2;

/// The cells of the grid. A coordinate outside falls into the nearest cell.
#[derive(Debug, Clone, Copy)]
pub struct Cells {
    low: V2,
    /// Cells per millimeter.
    per_mm: f64,
    pub columns: usize,
    pub rows: usize,
}

impl Cells {
    /// Square cells over the box from `low` to `high`, about `count` of them.
    pub fn over(low: V2, high: V2, count: usize) -> Self {
        let (width, height) = ((high[0] - low[0]).max(1e-6), (high[1] - low[1]).max(1e-6));
        let side = (width * height / count.max(1) as f64)
            .sqrt()
            .max(width.max(height) / 8192.0);
        let cells = |length: f64| ((length / side).ceil() as usize).max(1);
        Self {
            low,
            per_mm: 1.0 / side,
            columns: cells(width),
            rows: cells(height),
        }
    }

    pub const fn len(&self) -> usize {
        self.columns * self.rows
    }

    fn column(&self, x: f64) -> usize {
        (((x - self.low[0]) * self.per_mm).max(0.0) as usize).min(self.columns - 1)
    }

    fn row(&self, y: f64) -> usize {
        (((y - self.low[1]) * self.per_mm).max(0.0) as usize).min(self.rows - 1)
    }

    /// Calls `visit` with every cell that comes within `margin` of the area inside `corners`, two
    /// corners making a segment.
    pub fn touched(&self, corners: &[V2], margin: f64, mut visit: impl FnMut(usize)) {
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for corner in corners {
            low = low.min(corner[1]);
            high = high.max(corner[1]);
        }
        let (first, last) = (self.row(low - margin), self.row(high + margin));
        for row in first..=last {
            // The outermost rows also hold what lies outside the grid.
            let bottom = if row == first {
                f64::NEG_INFINITY
            } else {
                (row as f64 / self.per_mm) + self.low[1] - margin
            };
            let top = if row == last {
                f64::INFINITY
            } else {
                ((row + 1) as f64 / self.per_mm) + self.low[1] + margin
            };
            let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
            for i in 0..corners.len() {
                let (mut a, mut b) = (corners[i], corners[(i + 1) % corners.len()]);
                if a[1] > b[1] {
                    std::mem::swap(&mut a, &mut b);
                }
                if b[1] < bottom || a[1] > top {
                    continue;
                }
                let at = |y: f64| {
                    if b[1] - a[1] < 1e-12 {
                        return (a[0].min(b[0]), a[0].max(b[0]));
                    }
                    let x = (y.clamp(a[1], b[1]) - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) + a[0];
                    (x, x)
                };
                let (l, h) = (at(bottom), at(top));
                left = left.min(l.0).min(h.0);
                right = right.max(l.1).max(h.1);
            }
            if left > right {
                continue;
            }
            for column in self.column(left - margin)..=self.column(right + margin) {
                visit(row * self.columns + column);
            }
        }
    }
}

/// How many items [`Buckets::make_room`] makes room for at once.
const ROOM: usize = 1 << 18;

/// Which triangles touch each cell, filled in two passes: count them all, then place them all.
#[derive(Debug)]
pub struct Buckets {
    pub cells: Cells,
    starts: Vec<u32>,
    items: Vec<u32>,
    /// How many items there are to place.
    counted: usize,
}

impl Buckets {
    pub fn new(cells: Cells) -> Self {
        Self {
            cells,
            starts: vec![0; cells.len() + 1],
            items: Vec::new(),
            counted: 0,
        }
    }

    /// Counts an item in every cell it touches, and says how many those are.
    pub fn count(&mut self, corners: &[V2]) -> usize {
        let (starts, mut touched) = (&mut self.starts, 0);
        self.cells.touched(corners, 0.0, |cell| {
            starts[cell + 1] += 1;
            touched += 1;
        });
        touched
    }

    /// Ends the counting. After it each cell's start stands where its next item goes.
    fn counted(&mut self) {
        // Shifted by one cell, so that placing the items moves every start to where it belongs.
        let mut sum = 0;
        for start in &mut self.starts {
            sum += *start;
            *start = sum;
        }
        let cells = self.cells.len();
        self.starts.copy_within(0..cells, 1);
        self.starts[0] = 0;
        self.counted = sum as usize;
        self.items = Vec::with_capacity(self.counted);
    }

    /// Makes some of the room the counted items need, and says whether it was the last. Clearing
    /// all of it takes milliseconds.
    pub fn make_room(&mut self) -> bool {
        if self.items.is_empty() {
            self.counted();
        }
        let end = (self.items.len() + ROOM).min(self.counted);
        self.items.resize(end, 0);
        end == self.counted
    }

    /// Places an item in every cell it touches, and says how many those are.
    pub fn place(&mut self, corners: &[V2], item: u32) -> usize {
        let (starts, items, mut touched) = (&mut self.starts, &mut self.items, 0);
        self.cells.touched(corners, 0.0, |cell| {
            let at = &mut starts[cell + 1];
            items[*at as usize] = item;
            *at += 1;
            touched += 1;
        });
        touched
    }

    pub fn of(&self, cell: usize) -> &[u32] {
        &self.items[self.starts[cell] as usize..self.starts[cell + 1] as usize]
    }
}
