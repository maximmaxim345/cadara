//! Numerical rank and null space of sparse matrices.

use crate::math;
use crate::sparse;
use crate::work::{product, Work};

/// A sparse row as `(column, value)` by ascending column.
pub type Row = Vec<(usize, f64)>;

/// Inverse iteration steps that estimate the smallest singular value at most.
const ITERATIONS: usize = 30;
/// Relative change of the estimate at which inverse iteration stops.
const SETTLED: f64 = 1e-3;

/// The sparse triangular factor `R` of a QR decomposition, the columns that add no rank left without a row.
#[derive(Debug, Clone)]
pub struct Triangular {
    /// Position of each column.
    position: Vec<usize>,
    /// The row of `R` pivoting on each position, its entries by ascending position starting at the pivot.
    pivots: Vec<Option<Row>>,
    /// Number of columns, positions from here on hold retired columns, which never pivot.
    columns: usize,
}

impl Triangular {
    /// Reduces `rows`, each a list of `(column, value)` over `columns` columns, revealing its rank at `tolerance`.
    ///
    /// The columns that add no rank are left without a row, so the columns kept have no singular value within `tolerance` of zero.
    #[must_use]
    pub fn new(columns: usize, rows: &[Row], tolerance: f64) -> Self {
        Self::within(columns, rows, tolerance, &Work::unlimited()).expect("the work has no end")
    }

    /// [`Triangular::new`] within `work`, `None` when it takes more.
    pub(crate) fn within(
        columns: usize,
        rows: &[Row],
        tolerance: f64,
        work: &Work,
    ) -> Option<Self> {
        Self::ordered(columns, rows, tolerance, false, work)
    }

    /// How far each column moves along each direction that leaves `rows` unchanged, as `(direction, value)` over an orthonormal basis.
    ///
    /// Directions have numbers with gaps, one direction for each column that adds no rank at `tolerance`.
    #[must_use]
    pub fn motions(columns: usize, rows: &[Row], tolerance: f64) -> Vec<Row> {
        let factor = Self::ordered(columns, rows, tolerance, true, &Work::unlimited())
            .expect("the work has no end");
        let directions = columns - factor.rank();
        // The whole basis of a few directions costs less than what follows.
        if directions * directions <= 4 * columns {
            let basis = factor.null_space();
            let motion = |c: usize| basis.iter().map(move |b| b[c]).enumerate();
            return (0..columns)
                .map(|c| motion(c).filter(|(_, v)| *v != 0.0).collect())
                .collect();
        }
        let units: Vec<Row> = (0..columns).map(|c| vec![(c, 1.0)]).collect();
        factor.kernel().along(&units)
    }

    /// What the rows leave free, factored.
    fn kernel(self) -> Kernel {
        let positions = self.pivots.len();
        let mut kernel = Kernel {
            position: self.position,
            pivots: (0..positions).map(|at| vec![(at, 1.0)]).collect(),
            free: vec![true; positions],
        };
        let mut front = Front::new(positions);
        for row in self.pivots.into_iter().flatten() {
            kernel.hold(row, &mut front);
        }
        kernel
    }

    /// Reduces `rows` as [`Self::within`] does, with `shallow` in the order of [`sparse::eliminated`] that keeps the paths through the factor short.
    fn ordered(
        columns: usize,
        rows: &[Row],
        tolerance: f64,
        shallow: bool,
        work: &Work,
    ) -> Option<Self> {
        let cliques: Vec<Vec<usize>> = rows
            .iter()
            .map(|row| row.iter().map(|&(c, _)| c).collect())
            .collect();
        let cliques = cliques.iter().map(Vec::as_slice);
        let order = sparse::eliminated(columns, cliques, shallow, 1, work)?.order;
        let mut position = vec![0; columns];
        for (at, &column) in order.iter().enumerate() {
            position[column] = at;
        }
        let mut reduced = Self::reduce(position, rows, tolerance, work)?;
        loop {
            work.spend(product(ITERATIONS, reduced.solve_work()))?;
            let Some(column) = reduced.weakest(tolerance) else {
                return Some(reduced);
            };
            reduced.retire(column, tolerance, work)?;
        }
    }

    /// Rotates `rows` into triangular form with each column at its `position`, leaving a column without a row only where every lead it gets is within `tolerance` of zero.
    fn reduce(position: Vec<usize>, rows: &[Row], tolerance: f64, work: &Work) -> Option<Self> {
        let columns = position.len();
        let mut reduced = Self {
            position,
            pivots: vec![None; columns],
            columns,
        };
        let mut ordered: Vec<Row> = rows
            .iter()
            .map(|row| {
                let mut row: Row = row
                    .iter()
                    .filter(|(_, v)| *v != 0.0)
                    .map(|&(c, v)| (reduced.position[c], v))
                    .collect();
                row.sort_unstable_by_key(|&(at, _)| at);
                row
            })
            .collect();
        ordered.sort_by_key(|row| row.first().map_or(usize::MAX, |&(at, _)| at));
        for row in ordered {
            reduced.merge(row, tolerance, work)?;
        }
        Some(reduced)
    }

    /// Rotates `row` into the pivots until it pivots itself or vanishes, dropping leads within `tolerance` of zero that nothing pivots on.
    fn merge(&mut self, mut row: Row, tolerance: f64, work: &Work) -> Option<()> {
        while let Some(&(at, lead)) = row.first() {
            match self.pivots.get_mut(at).and_then(Option::as_mut) {
                Some(pivot) => {
                    work.spend(4 * (pivot.len() + row.len()) as u64)?;
                    let (rotated, rest) = rotate(pivot, &row, lead);
                    *pivot = rotated;
                    row = rest;
                }
                None if at < self.columns && lead.abs() > tolerance => {
                    self.pivots[at] = Some(row);
                    return Some(());
                }
                None => {
                    work.spend(row.len() as u64)?;
                    row.remove(0);
                }
            }
        }
        Some(())
    }

    /// Moves `column` after all others without a row, merging its pivot row again.
    fn retire(&mut self, column: usize, tolerance: f64, work: &Work) -> Option<()> {
        work.spend(self.pivots.len() as u64)?;
        let from = self.position[column];
        let to = self.pivots.len();
        self.pivots.push(None);
        self.position[column] = to;
        for row in self.pivots.iter_mut().flatten() {
            if let Ok(at) = row.binary_search_by_key(&from, |&(p, _)| p) {
                let (_, value) = row.remove(at);
                row.push((to, value));
            }
        }
        if let Some(row) = self.pivots[from].take() {
            self.merge(row, tolerance, work)?;
        }
        Some(())
    }

    /// Multiplications of solving with `R` and its transpose once.
    fn solve_work(&self) -> usize {
        let entries: usize = self.pivots.iter().flatten().map(Vec::len).sum();
        2 * (entries + 2 * self.pivots.len())
    }

    /// The column a singular value of the kept columns within `tolerance` of zero leans on most, found by inverse iteration.
    fn weakest(&self, tolerance: f64) -> Option<usize> {
        let mut count = 0_u32;
        let mut x: Vec<f64> = (0..self.pivots.len())
            .map(|at| {
                if self.pivots[at].is_none() {
                    return 0.0;
                }
                count += 1;
                (f64::from(count - 1) * 0.618_033_988_749_895).fract() - 0.5
            })
            .collect();
        if count == 0 {
            return None;
        }
        let mut estimate = f64::INFINITY;
        for _ in 0..ITERATIONS {
            let norm = x.iter().map(|v| v * v).sum::<f64>().sqrt();
            for v in &mut x {
                *v /= norm;
            }
            // R^T y = x, then R z = y, so z is (R^T R)^-1 x.
            let mut y = x.clone();
            self.solve_transposed(&mut y);
            self.solve(&mut y);
            let growth = y.iter().map(|v| v * v).sum::<f64>().sqrt();
            let next = growth.sqrt().recip();
            x = y;
            let settled = (estimate - next).abs() <= SETTLED * next;
            estimate = next;
            if estimate <= tolerance || settled {
                break;
            }
        }
        (estimate <= tolerance).then(|| {
            let (at, _) = x
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
                .expect("a kept column exists");
            self.position
                .iter()
                .position(|&p| p == at)
                .expect("every kept position belongs to a column")
        })
    }

    /// Number of columns that add rank.
    #[must_use]
    pub fn rank(&self) -> usize {
        self.pivots.iter().filter(|p| p.is_some()).count()
    }

    /// Solves `R^T y = x` in place over the positions with a row, by position.
    fn solve_transposed(&self, y: &mut [f64]) {
        for (i, row) in self.pivots.iter().enumerate() {
            let Some(row) = row else { continue };
            y[i] /= row[0].1;
            let yi = y[i];
            if yi == 0.0 {
                continue;
            }
            for &(j, v) in &row[1..] {
                if self.pivots[j].is_some() {
                    y[j] = crate::mul_add(-v, yi, y[j]);
                }
            }
        }
    }

    /// Solves `R z = y` in place over the positions with a row, by position.
    fn solve(&self, y: &mut [f64]) {
        for (i, row) in self.pivots.iter().enumerate().rev() {
            let Some(row) = row else { continue };
            let sum = row[1..]
                .iter()
                .filter(|&&(j, _)| self.pivots[j].is_some())
                .fold(y[i], |sum, &(j, v)| crate::mul_add(-v, y[j], sum));
            y[i] = sum / row[0].1;
        }
    }

    /// An orthonormal basis of the null space, one vector per column that adds no rank, indexed by column.
    #[must_use]
    pub fn null_space(&self) -> Vec<Vec<f64>> {
        let n = self.pivots.len();
        let spanning: Vec<Vec<f64>> = self
            .position
            .iter()
            .filter(|&&d| self.pivots[d].is_none())
            .map(|&d| {
                let mut by_position = vec![0.0; n];
                by_position[d] = 1.0;
                for at in (0..n).rev() {
                    let Some(row) = &self.pivots[at] else {
                        continue;
                    };
                    let sum = row[1..].iter().fold(0.0_f64, |sum, &(k, v)| {
                        crate::mul_add(v, by_position[k], sum)
                    });
                    by_position[at] = -sum / row[0].1;
                }
                let norm = by_position.iter().map(|v| v * v).sum::<f64>().sqrt();
                self.position
                    .iter()
                    .map(|&p| by_position[p] / norm)
                    .collect()
            })
            .collect();
        orthonormal(&spanning)
    }
}

/// How the columns of a matrix can move together without changing its rows, sparse where a basis of the directions is dense.
///
/// The limit of the triangular factor of the rows and an ever fainter pull on every column, whose rows here are those of the pulls left.
#[derive(Debug, Clone)]
struct Kernel {
    /// Position of each column.
    position: Vec<usize>,
    /// The row pivoting on each position, its entries by ascending position starting at the pivot.
    pivots: Vec<Row>,
    /// Whether the row at each position is a pull, which stands for one direction.
    free: Vec<bool>,
}

impl Kernel {
    /// Takes the direction `row` holds away, its entries by ascending position. It leads at the pivot of a pull.
    fn hold(&mut self, row: Row, front: &mut Front) {
        let (at, lead) = row[0];
        let pull = std::mem::replace(&mut self.pivots[at], row);
        self.free[at] = false;
        // However strong the pull, the row wins, so it leaves what remains of the pull to the columns after it.
        front.add(1.0, &pull[1..]);
        front.add(-pull[0].1 / lead, &self.pivots[at][1..]);
        while let Some((at, lead)) = front.next() {
            let pivot = &self.pivots[at];
            if self.free[at] {
                let row: Row = std::iter::once((at, lead)).chain(&mut *front).collect();
                let (rotated, rest) = rotate(pivot, &row, lead);
                self.pivots[at] = rotated;
                front.add(1.0, &rest);
            } else {
                front.add(-lead / pivot[0].1, &pivot[1..]);
            }
        }
    }

    /// The directions each of `rows`, lists of `(column, value)`, moves along, as `(direction, value)` over an orthonormal basis.
    fn along(&self, rows: &[Row]) -> Vec<Row> {
        let mut front = Front::new(self.pivots.len());
        rows.iter()
            .map(|row| {
                for &(column, v) in row {
                    front.add(1.0, &[(self.position[column], v)]);
                }
                let mut along = Vec::new();
                while let Some((at, sum)) = front.next() {
                    let share = sum / self.pivots[at][0].1;
                    front.add(-share, &self.pivots[at][1..]);
                    if self.free[at] {
                        along.push((at, share));
                    }
                }
                along
            })
            .collect()
    }
}

/// A row on its way through a factor, taken apart by ascending position while pivots further on are added to it.
struct Front {
    sums: Vec<f64>,
    /// The positions with a sum, a bit each, since a row meets few of them.
    waiting: Vec<u64>,
    /// The first word of `waiting` that may have any.
    first: usize,
}

impl Front {
    fn new(positions: usize) -> Self {
        Self {
            sums: vec![0.0; positions],
            waiting: vec![0; positions.div_ceil(64)],
            first: 0,
        }
    }

    fn add(&mut self, share: f64, row: &[(usize, f64)]) {
        for &(at, v) in row {
            self.sums[at] = crate::mul_add(share, v, self.sums[at]);
            self.waiting[at / 64] |= 1 << (at % 64);
        }
        if let Some((at, _)) = row.first() {
            self.first = self.first.min(at / 64);
        }
    }
}

impl Iterator for Front {
    type Item = (usize, f64);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let word = self.waiting.get_mut(self.first)?;
            if *word == 0 {
                self.first += 1;
                continue;
            }
            let at = self.first * 64 + word.trailing_zeros() as usize;
            *word &= *word - 1;
            let sum = std::mem::take(&mut self.sums[at]);
            if sum != 0.0 {
                return Some((at, sum));
            }
        }
    }
}

/// An orthonormal basis of the span of the independent `vectors`, as `B R^-1` for the triangular factor `R` of `B`.
fn orthonormal(vectors: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let Some(n) = vectors.first().map(Vec::len) else {
        return Vec::new();
    };
    let rows: Vec<Row> = (0..n)
        .map(|c| {
            vectors
                .iter()
                .enumerate()
                .filter(|(_, v)| v[c] != 0.0)
                .map(|(k, v)| (k, v[c]))
                .collect()
        })
        .collect();
    let mut count = vec![0_usize; vectors.len()];
    for &(k, _) in rows.iter().flatten() {
        count[k] += 1;
    }
    // Sparsest vectors first keeps the fill low, where a minimum degree order of their nearly dense overlaps costs more than the rotations.
    let mut order: Vec<usize> = (0..vectors.len()).collect();
    order.sort_by_key(|&k| (count[k], k));
    let mut position = vec![0; order.len()];
    for (at, &k) in order.iter().enumerate() {
        position[k] = at;
    }
    let factor =
        Triangular::reduce(position, &rows, 0.0, &Work::unlimited()).expect("the work has no end");
    let mut basis = vec![vec![0.0; n]; vectors.len()];
    let mut y = vec![0.0; vectors.len()];
    for (c, row) in rows.iter().enumerate() {
        y.fill(0.0);
        for &(k, v) in row {
            y[factor.position[k]] = v;
        }
        factor.solve_transposed(&mut y);
        for (at, &v) in y.iter().enumerate() {
            basis[at][c] = v;
        }
    }
    basis
        .into_iter()
        .zip(&factor.pivots)
        .filter(|(_, pivot)| pivot.is_some())
        .map(|(vector, _)| vector)
        .collect()
}

/// The pivot row and `row` after the rotation that zeroes the lead of `row`, the row without its lead.
fn rotate(pivot: &[(usize, f64)], row: &[(usize, f64)], lead: f64) -> (Row, Row) {
    let radius = math::hypot(pivot[0].1, lead);
    let (cos, sin) = (pivot[0].1 / radius, lead / radius);
    let mut top = Vec::with_capacity(pivot.len() + row.len());
    let mut bottom = Vec::with_capacity(pivot.len() + row.len());
    let (mut on_pivot, mut on_row) = (pivot.iter().peekable(), row.iter().peekable());
    loop {
        let (at, upper, lower) = match (on_pivot.peek(), on_row.peek()) {
            (Some(&&(a, upper)), Some(&&(b, lower))) if a == b => {
                on_pivot.next();
                on_row.next();
                (a, upper, lower)
            }
            (Some(&&(a, upper)), Some(&&(b, _))) if a < b => {
                on_pivot.next();
                (a, upper, 0.0)
            }
            (Some(&&(a, upper)), None) => {
                on_pivot.next();
                (a, upper, 0.0)
            }
            (_, Some(&&(b, lower))) => {
                on_row.next();
                (b, 0.0, lower)
            }
            (None, None) => break,
        };
        top.push((at, crate::mul_add(cos, upper, sin * lower)));
        if at != pivot[0].0 {
            bottom.push((at, crate::mul_add(-sin, upper, cos * lower)));
        }
    }
    top[0].1 = radius;
    (top, bottom)
}
