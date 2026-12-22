//! Finds what lies near a box on the sketch plane without looking at everything on it.

use modeling_module::operation::sketch::Point2D;
use std::ops::RangeInclusive;

/// Cells along each side of the grid at most.
const MOST: usize = 256;

/// Items by the cells of a grid they touch, the outermost cells reaching on without end.
#[derive(Debug, Clone)]
pub struct SpotGrid<T> {
    min: Point2D,
    /// Width and height of a cell.
    cell: (f64, f64),
    columns: usize,
    rows: usize,
    cells: Vec<Vec<usize>>,
    items: Vec<T>,
    /// The count that last met each item, so one in several cells is met once.
    met: Vec<usize>,
    counts: usize,
}

impl<T> SpotGrid<T> {
    /// An empty grid with cells of about `cell` that is finest between `min` and `max`.
    #[must_use]
    pub fn new(min: Point2D, max: Point2D, cell: (f64, f64)) -> Self {
        let along = |span: f64, size: f64| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let count = (span / size).ceil() as usize;
            let count = count.clamp(1, MOST);
            #[allow(clippy::cast_precision_loss)]
            let size = size.max(span / count as f64);
            (count, size)
        };
        let (columns, width) = along(max.x - min.x, cell.0);
        let (rows, height) = along(max.y - min.y, cell.1);
        Self {
            min,
            cell: (width, height),
            columns,
            rows,
            cells: vec![Vec::new(); columns * rows],
            items: Vec::new(),
            met: Vec::new(),
            counts: 0,
        }
    }

    /// Adds `item`, which lies within the box from `min` to `max`.
    pub fn insert_box(&mut self, item: T, min: Point2D, max: Point2D) {
        for row in self.rows(min.y, max.y) {
            for column in self.columns(min.x, max.x) {
                self.cells[row * self.columns + column].push(self.items.len());
            }
        }
        self.add(item);
    }

    /// Adds `item`, which lies on the segment `a`-`b`, to the cells along it alone.
    pub fn insert_segment(&mut self, item: T, a: Point2D, b: Point2D) {
        let (low, high) = if a.y <= b.y { (a, b) } else { (b, a) };
        let rows = self.rows(low.y, high.y);
        let (first, last) = (*rows.start(), *rows.end());
        let at = |y: f64| {
            let t = ((y - low.y) / (high.y - low.y)).clamp(0.0, 1.0);
            t.mul_add(high.x - low.x, low.x)
        };
        for row in rows {
            #[allow(clippy::cast_precision_loss)]
            let edge = |row: usize| (row as f64).mul_add(self.cell.1, self.min.y);
            let from = if row == first { low.x } else { at(edge(row)) };
            let to = if row == last {
                high.x
            } else {
                at(edge(row + 1))
            };
            let columns = self.columns(from.min(to), from.max(to));
            // A column more on either side, for what rounding moved.
            let last = (columns.end() + 1).min(self.columns - 1);
            for column in columns.start().saturating_sub(1)..=last {
                self.cells[row * self.columns + column].push(self.items.len());
            }
        }
        self.add(item);
    }

    /// How many items near the box from `min` to `max` meet `hits`, `None` for more than `most`.
    ///
    /// `hits` must be `false` for items outside of the box.
    pub fn count(
        &mut self,
        (min, max): (Point2D, Point2D),
        most: usize,
        hits: impl Fn(&T) -> bool,
    ) -> Option<usize> {
        self.counts += 1;
        let mut count = 0;
        for row in self.rows(min.y, max.y) {
            for column in self.columns(min.x, max.x) {
                for &item in &self.cells[row * self.columns + column] {
                    if self.met[item] != self.counts {
                        self.met[item] = self.counts;
                        count += usize::from(hits(&self.items[item]));
                        if count > most {
                            return None;
                        }
                    }
                }
            }
        }
        Some(count)
    }

    fn add(&mut self, item: T) {
        self.items.push(item);
        self.met.push(0);
    }

    fn columns(&self, from: f64, to: f64) -> RangeInclusive<usize> {
        let at = |x: f64| cell_at((x - self.min.x) / self.cell.0, self.columns);
        at(from)..=at(to)
    }

    fn rows(&self, from: f64, to: f64) -> RangeInclusive<usize> {
        let at = |y: f64| cell_at((y - self.min.y) / self.cell.1, self.rows);
        at(from)..=at(to)
    }
}

/// The cell of `count` at `at` cells from the first, the nearest one when it lies outside.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn cell_at(at: f64, count: usize) -> usize {
    (at.max(0.0) as usize).min(count - 1)
}
