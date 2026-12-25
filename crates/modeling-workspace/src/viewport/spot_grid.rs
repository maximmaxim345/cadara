//! Finds what lies near a box on the sketch plane without looking at everything on it.

use modeling_module::operation::sketch::Point2D;
use std::ops::RangeInclusive;

/// Cells along each side of the grid at most.
const MOST: usize = 256;

/// How far beyond its ends a segment counts as touching a row, in rows, for what rounding moved.
const ROUNDING: f64 = 1e-6;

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
        for cell in self.along(a, b) {
            self.cells[cell].push(self.items.len());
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
        let (rows, columns) = (self.rows(min.y, max.y), self.columns(min.x, max.x));
        let width = self.columns;
        let cells = rows.flat_map(|row| columns.clone().map(move |column| row * width + column));
        self.count_in(cells, most, hits)
    }

    /// How many items near the segment `a`-`b` meet `hits`, `None` for more than `most`.
    ///
    /// `hits` must be `false` for items that do not touch the segment.
    pub fn count_along(
        &mut self,
        (a, b): (Point2D, Point2D),
        most: usize,
        hits: impl Fn(&T) -> bool,
    ) -> Option<usize> {
        let cells = self.along(a, b);
        self.count_in(cells.into_iter(), most, hits)
    }

    fn count_in(
        &mut self,
        cells: impl Iterator<Item = usize>,
        most: usize,
        hits: impl Fn(&T) -> bool,
    ) -> Option<usize> {
        self.counts += 1;
        let mut count = 0;
        for cell in cells {
            for &item in &self.cells[cell] {
                if self.met[item] != self.counts {
                    self.met[item] = self.counts;
                    count += usize::from(hits(&self.items[item]));
                    if count > most {
                        return None;
                    }
                }
            }
        }
        Some(count)
    }

    /// The cells the segment `a`-`b` touches and those beside them, for what rounding moved.
    fn along(&self, a: Point2D, b: Point2D) -> Vec<usize> {
        let (low, high) = if a.y <= b.y { (a, b) } else { (b, a) };
        let slack = ROUNDING * self.cell.1;
        let rows = self.rows(low.y - slack, high.y + slack);
        let (first, last) = (*rows.start(), *rows.end());
        let at = |y: f64| {
            let t = ((y - low.y) / (high.y - low.y)).clamp(0.0, 1.0);
            t.mul_add(high.x - low.x, low.x)
        };
        let mut cells = Vec::new();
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
            let last = (columns.end() + 1).min(self.columns - 1);
            let columns = columns.start().saturating_sub(1)..=last;
            cells.extend(columns.map(|column| row * self.columns + column));
        }
        cells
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
