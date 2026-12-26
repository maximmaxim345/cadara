//! Sparse Cholesky factorization of symmetric positive definite matrices.

use crate::work::{product, Work};
use std::collections::BTreeSet;
use std::ops::Range;

/// The variables of a matrix in a minimum degree order.
pub struct Eliminated {
    pub order: Vec<usize>,
    /// The variables left that each meets when it goes.
    structure: Vec<Vec<usize>>,
    /// Multiplications one factorization in this order takes.
    factoring: u64,
}

/// Puts the variables of a matrix as in [`Symbolic::new`] in order within `work`, which also has to last for as many `factorizations`, `None` when it does not.
///
/// With `shallow`, a variable also waits for each one that went before it in turn, so a chain folds up everywhere at once instead of from its ends.
pub fn eliminated<'c>(
    size: usize,
    cliques: impl IntoIterator<Item = &'c [usize]>,
    shallow: bool,
    factorizations: u64,
    work: &Work,
) -> Option<Eliminated> {
    let lasts = |least: u64| work.holds(least.saturating_mul(factorizations));
    let mut neighbors: Vec<Vec<usize>> = vec![Vec::new(); size];
    for clique in cliques {
        lasts(full(clique.len()))?;
        work.spend(product(clique.len(), clique.len()))?;
        for &v in clique {
            neighbors[v].extend(clique.iter().copied().filter(|&other| other != v));
            // Many cliques over the same variables would pile up copies.
            if neighbors[v].len() > 2 * size {
                neighbors[v].sort_unstable();
                neighbors[v].dedup();
            }
        }
    }
    for list in &mut neighbors {
        list.sort_unstable();
        list.dedup();
    }
    let mut depth = vec![0; size];
    let mut waiting: BTreeSet<(usize, usize)> = neighbors
        .iter()
        .enumerate()
        .map(|(v, list)| (list.len(), v))
        .collect();
    let mut order = Vec::with_capacity(size);
    let mut structure = Vec::with_capacity(size);
    let mut factoring = 0_u64;
    while let Some((_, next)) = waiting.pop_first() {
        let clique = std::mem::take(&mut neighbors[next]);
        let below = clique.len() + 1;
        // What is left holds a full matrix of the clique, so it takes at least as much as that.
        lasts(factoring.saturating_add(full(below)))?;
        factoring = factoring.saturating_add(product(below, below + 1) / 2);
        order.push(next);
        for &u in &clique {
            work.spend((neighbors[u].len() + clique.len()) as u64)?;
            waiting.remove(&(neighbors[u].len() + depth[u], u));
            // Both ascend, so one walk along them tells whether the clique brings anything new.
            let mut known = neighbors[u].iter();
            let mut others = clique.iter().filter(|v| **v != u);
            if others.all(|v| known.any(|k| k == v)) {
                let at = neighbors[u].binary_search(&next);
                neighbors[u].remove(at.expect("the members of a clique know each other"));
            } else {
                neighbors[u] = merged(&neighbors[u], &clique, |v| v != u && v != next);
            }
            if shallow {
                depth[u] = depth[u].max(depth[next] + 1);
            }
            waiting.insert((neighbors[u].len() + depth[u], u));
        }
        structure.push(clique);
    }
    Some(Eliminated {
        order,
        structure,
        factoring,
    })
}

/// The structure of a symmetric matrix and of its Cholesky factor in a minimum degree order.
#[derive(Debug, Clone)]
pub struct Symbolic {
    /// Elimination position of each variable.
    position: Vec<usize>,
    /// First entry of each factor column, its diagonal, followed by the entries below it.
    start: Vec<usize>,
    /// Elimination position of the row of each entry.
    rows: Vec<usize>,
    /// The entries left of the diagonal in each factor row, by ascending column, row after row.
    left: Vec<usize>,
    /// Runs of `left` whose columns hold the same rows from there on, row after row.
    runs: Vec<Run>,
    /// First run of each factor row.
    first_run: Vec<usize>,
    /// Multiplications one factorization takes.
    work: u64,
}

/// Entries of one factor row whose columns hold the same rows from there on.
#[derive(Debug, Clone)]
struct Run {
    left: Range<usize>,
    /// The entries of the first of the columns from that row on.
    below: Range<usize>,
}

/// The factors `L L^T` of `LANES` matrices of one structure.
#[derive(Debug, Clone)]
pub struct Factor<'a, const LANES: usize> {
    symbolic: &'a Symbolic,
    values: Vec<[f64; LANES]>,
    /// Which matrices are positive definite.
    definite: [bool; LANES],
}

/// Multiplications that factoring a full `size` by `size` matrix takes.
const fn full(size: usize) -> u64 {
    product(size, size + 1).saturating_mul(size as u64 + 2) / 6
}

impl Symbolic {
    /// The structure of a `size` by `size` matrix whose nonzeros lie where two variables of one clique meet.
    pub fn new<'c>(size: usize, cliques: impl IntoIterator<Item = &'c [usize]>) -> Self {
        Self::within(size, cliques, 1, &Work::unlimited()).expect("the work has no end")
    }

    /// [`Symbolic::new`] within `work`, which also has to last for as many `factorizations`, `None` when it does not.
    pub(crate) fn within<'c>(
        size: usize,
        cliques: impl IntoIterator<Item = &'c [usize]>,
        factorizations: u64,
        work: &Work,
    ) -> Option<Self> {
        let Eliminated {
            order,
            structure,
            factoring,
        } = eliminated(size, cliques, false, factorizations, work)?;
        let mut position = vec![0; size];
        for (at, &v) in order.iter().enumerate() {
            position[v] = at;
        }
        let mut start = Vec::with_capacity(size + 1);
        let mut rows = Vec::new();
        let mut columns = Vec::new();
        let mut left = vec![Vec::new(); size];
        for (column, clique) in structure.into_iter().enumerate() {
            start.push(rows.len());
            rows.push(column);
            columns.push(column);
            let mut below: Vec<usize> = clique.into_iter().map(|v| position[v]).collect();
            below.sort_unstable();
            for row in below {
                left[row].push(rows.len());
                rows.push(row);
                columns.push(column);
            }
        }
        start.push(rows.len());
        let below = |e: usize| e..start[columns[e] + 1];
        let (mut flat, mut runs, mut first_run) = (Vec::new(), Vec::new(), Vec::new());
        for entries in left {
            first_run.push(runs.len());
            for run in entries.chunk_by(|&a, &b| rows[below(a)] == rows[below(b)]) {
                runs.push(Run {
                    left: flat.len()..flat.len() + run.len(),
                    below: below(run[0]),
                });
                flat.extend_from_slice(run);
            }
        }
        first_run.push(runs.len());
        Some(Self {
            position,
            start,
            rows,
            left: flat,
            runs,
            first_run,
            work: factoring,
        })
    }

    /// Multiplications one factorization takes.
    #[must_use]
    pub const fn work(&self) -> u64 {
        self.work
    }

    /// Elimination position of each variable.
    #[must_use]
    pub fn position(&self) -> &[usize] {
        &self.position
    }

    /// Number of stored entries, the length of the values [`Symbolic::factor`] takes.
    #[must_use]
    pub const fn entries(&self) -> usize {
        self.rows.len()
    }

    /// Where the entry of variables `a` and `b` is stored, `None` when the structure has none.
    #[must_use]
    pub fn entry(&self, a: usize, b: usize) -> Option<usize> {
        let (p, q) = (self.position[a], self.position[b]);
        let (row, column) = (p.max(q), p.min(q));
        let first = self.start[column];
        if row == column {
            return Some(first);
        }
        let below = first + 1..self.start[column + 1];
        self.rows[below.clone()]
            .binary_search(&row)
            .ok()
            .map(|at| below.start + at)
    }

    /// Factors the matrices whose values lie at their [`Symbolic::entry`] in `l`, each to the same bits as alone.
    #[must_use]
    pub fn factor<const LANES: usize>(&self, mut l: Vec<[f64; LANES]>) -> Factor<'_, LANES> {
        let mut work = vec![[0.0; LANES]; self.position.len()];
        let mut definite = [true; LANES];
        for j in 0..self.position.len() {
            let column = self.start[j]..self.start[j + 1];
            let rows = &self.rows[column.clone()];
            for (&row, &value) in rows.iter().zip(&l[column.clone()]) {
                work[row] = value;
            }
            for run in &self.runs[self.first_run[j]..self.first_run[j + 1]] {
                let below = &self.rows[run.below.clone()];
                let (fours, rest) = self.left[run.left.clone()].as_chunks::<4>();
                for &four in fours {
                    subtract(&mut work, below, &l, four);
                }
                match *rest {
                    [a] => subtract(&mut work, below, &l, [a]),
                    [a, b] => subtract(&mut work, below, &l, [a, b]),
                    [a, b, c] => subtract(&mut work, below, &l, [a, b, c]),
                    _ => {}
                }
            }
            let diagonal = work[j];
            for (definite, diagonal) in definite.iter_mut().zip(diagonal) {
                *definite &= diagonal.partial_cmp(&0.0) == Some(std::cmp::Ordering::Greater);
            }
            if definite == [false; LANES] {
                break;
            }
            let root = diagonal.map(f64::sqrt);
            for (entry, &row) in l[column.clone()].iter_mut().zip(rows) {
                *entry = work[row];
                for lane in 0..LANES {
                    entry[lane] /= root[lane];
                }
            }
            l[column.start] = root;
        }
        Factor {
            symbolic: self,
            values: l,
            definite,
        }
    }
}

/// Subtracts from `work`, for each of the factor entries `firsts` in turn, its product with the entries of its column from there on, which lie in the rows `below`.
#[inline]
fn subtract<const COLUMNS: usize, const LANES: usize>(
    work: &mut [[f64; LANES]],
    below: &[usize],
    l: &[[f64; LANES]],
    firsts: [usize; COLUMNS],
) {
    let columns = firsts.map(|e| &l[e..e + below.len()]);
    let scales = firsts.map(|e| l[e].map(|v| -v));
    for (at, &row) in below.iter().enumerate() {
        let mut value = work[row];
        for (scale, column) in scales.iter().zip(&columns) {
            for lane in 0..LANES {
                value[lane] = crate::mul_add(scale[lane], column[at][lane], value[lane]);
            }
        }
        work[row] = value;
    }
}

impl<const LANES: usize> Factor<'_, LANES> {
    /// The solution `x` of `L L^T x = b` for each matrix, `None` for those not positive definite.
    #[must_use]
    pub fn solve(&self, b: &[f64]) -> [Option<Vec<f64>>; LANES] {
        if self.definite == [false; LANES] {
            return [const { None }; LANES];
        }
        let s = self.symbolic;
        let n = s.position.len();
        let mut y = vec![[0.0; LANES]; n];
        for (v, &p) in s.position.iter().enumerate() {
            y[p] = [b[v]; LANES];
        }
        for j in 0..n {
            let column = s.start[j]..s.start[j + 1];
            let (rows, values) = (&s.rows[column.clone()], &self.values[column]);
            for lane in 0..LANES {
                y[j][lane] /= values[0][lane];
            }
            let yj = y[j];
            for (&row, l) in rows.iter().zip(values).skip(1) {
                let mut value = y[row];
                for lane in 0..LANES {
                    value[lane] = crate::mul_add(-l[lane], yj[lane], value[lane]);
                }
                y[row] = value;
            }
        }
        for j in (0..n).rev() {
            let column = s.start[j]..s.start[j + 1];
            let (rows, values) = (&s.rows[column.clone()], &self.values[column]);
            let mut sum = y[j];
            for (&row, l) in rows.iter().zip(values).skip(1) {
                let below = y[row];
                for lane in 0..LANES {
                    sum[lane] = crate::mul_add(-l[lane], below[lane], sum[lane]);
                }
            }
            for lane in 0..LANES {
                y[j][lane] = sum[lane] / values[0][lane];
            }
        }
        std::array::from_fn(|lane| {
            self.definite[lane].then(|| s.position.iter().map(|&p| y[p][lane]).collect())
        })
    }
}

/// The ascending union of the ascending lists `first` and `second`, keeping what `keep` takes.
fn merged(first: &[usize], second: &[usize], keep: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut out = Vec::with_capacity(first.len() + second.len());
    let (mut i, mut j) = (0, 0);
    while i < first.len() || j < second.len() {
        let next = match (first.get(i), second.get(j)) {
            (Some(&x), Some(&y)) if x == y => {
                i += 1;
                j += 1;
                x
            }
            (Some(&x), Some(&y)) if x < y => {
                i += 1;
                x
            }
            (Some(&x), None) => {
                i += 1;
                x
            }
            (_, Some(&y)) => {
                j += 1;
                y
            }
            (None, None) => unreachable!("the loop runs while one list has items"),
        };
        if keep(next) {
            out.push(next);
        }
    }
    out
}
