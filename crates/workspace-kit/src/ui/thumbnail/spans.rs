//! Conservative sample ranges for long, thin triangles.
use std::ops::Range;

struct Edge {
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
}

impl Edge {
    const fn new([x, y, _]: [f64; 3], to: [f64; 3]) -> Self {
        Self {
            x,
            y,
            dx: to[0] - x,
            dy: to[1] - y,
        }
    }

    fn weight(&self, px: f64, py: f64, area: f64) -> f64 {
        self.dx.mul_add(py - self.y, -self.dy * (px - self.x)) / area
    }

    // At fixed y the weight is monotone in x. The crossing only suggests
    // a bound. Test the closest omitted sample with the exact same weight
    // as the raster loop, so rounding can only add work, never lose a pixel.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "saturating casts clip the estimated crossing to the canvas"
    )]
    fn clip(&self, columns: &mut Range<u32>, py: f64, area: f64, minimum: f64) {
        if self.dy == 0. || !self.dy.is_finite() || !self.dx.is_finite() {
            return;
        }
        let crossing = self.dx.mul_add(py - self.y, -minimum * area) / self.dy + self.x;
        if self.dy.is_sign_positive() == area.is_sign_positive() {
            let end = (crossing.ceil() as u32).max(columns.start);
            if end < columns.end && self.weight(f64::from(end) + 0.5, py, area) < minimum {
                columns.end = end;
            }
        } else {
            let start = (crossing.floor() as u32).min(columns.end);
            if start > columns.start && self.weight(f64::from(start) - 0.5, py, area) < minimum {
                columns.start = start;
            }
        }
    }
}

pub(super) struct Spans {
    edges: [Edge; 3],
    columns: Range<u32>,
    area: f64,
    minimum: f64,
    narrow: bool,
}

impl Spans {
    pub(super) fn new(
        [a, b, c]: [[f64; 3]; 3],
        columns: Range<u32>,
        rows: u32,
        area: f64,
        minimum: f64,
        budget: &mut u64,
    ) -> Option<Self> {
        // Three edge clips and row setup cost four samples, even if the
        // span lies outside this tile. Charge the samples we visit below.
        const ROW_COST: u32 = 4;
        // Clip only substantial boxes with less than a quarter coverage.
        // The determinant measures twice the projected triangle area.
        let width = columns.end - columns.start;
        let narrow = width >= 8 * ROW_COST
            && rows >= 8
            && area.abs() < f64::from(width) * f64::from(rows) * 0.5;
        let per_row = if narrow { ROW_COST } else { width };
        *budget = budget.checked_sub(u64::from(rows) * u64::from(per_row))?;
        Some(Self {
            edges: [Edge::new(b, c), Edge::new(c, a), Edge::new(a, b)],
            columns,
            area,
            minimum,
            narrow,
        })
    }

    pub(super) fn row(&self, py: f64, budget: &mut u64) -> Option<Range<u32>> {
        let mut columns = self.columns.clone();
        if self.narrow {
            for edge in &self.edges {
                edge.clip(&mut columns, py, self.area, self.minimum);
            }
            *budget = budget.checked_sub(u64::from(columns.end - columns.start))?;
        }
        Some(columns)
    }

    pub(super) fn weights(&self, x: u32, py: f64) -> [f64; 3] {
        let px = f64::from(x) + 0.5;
        let [a, b, c] = &self.edges;
        [
            a.weight(px, py, self.area),
            b.weight(px, py, self.area),
            c.weight(px, py, self.area),
        ]
    }
}
