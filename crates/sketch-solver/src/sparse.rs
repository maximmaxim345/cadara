//! Sparse Cholesky factorization of symmetric positive definite matrices.

use crate::work::{product, Work};
use std::collections::BTreeSet;

/// The structure of a symmetric matrix and of its Cholesky factor in a minimum degree order.
#[derive(Debug, Clone)]
pub struct Symbolic {
    /// Elimination position of each variable.
    position: Vec<usize>,
    /// First entry of each factor column, its diagonal, followed by the entries below it.
    start: Vec<usize>,
    /// Elimination position of the row of each entry.
    rows: Vec<usize>,
    /// Factor column of each entry.
    columns: Vec<usize>,
    /// The entries left of the diagonal in each factor row, by ascending column.
    left: Vec<Vec<usize>>,
    /// Multiplications one factorization takes.
    work: u64,
}

/// A factored matrix `L L^T`.
#[derive(Debug, Clone)]
pub struct Factor<'a> {
    symbolic: &'a Symbolic,
    values: Vec<f64>,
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
            for &u in &clique {
                work.spend((neighbors[u].len() + clique.len()) as u64)?;
                waiting.remove(&(neighbors[u].len(), u));
                neighbors[u] = merged(&neighbors[u], &clique, |v| v != u && v != next);
                waiting.insert((neighbors[u].len(), u));
            }
            order.push(next);
            structure.push(clique);
        }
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
        Some(Self {
            position,
            start,
            rows,
            columns,
            left,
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

    /// Factors the matrix with `values` stored at their [`Symbolic::entry`], `None` when it isn't positive definite.
    #[must_use]
    pub fn factor(&self, values: &[f64]) -> Option<Factor<'_>> {
        let n = self.position.len();
        let mut l = vec![0.0_f64; self.rows.len()];
        let mut work = vec![0.0; n];
        for j in 0..n {
            let column = self.start[j]..self.start[j + 1];
            for e in column.clone() {
                work[self.rows[e]] = values[e];
            }
            for &e in &self.left[j] {
                let k = self.columns[e];
                let ljk = l[e];
                for f in e..self.start[k + 1] {
                    work[self.rows[f]] = crate::mul_add(-ljk, l[f], work[self.rows[f]]);
                }
            }
            let diagonal = work[j];
            if diagonal.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
                return None;
            }
            let root = diagonal.sqrt();
            l[column.start] = root;
            for e in column.start + 1..column.end {
                l[e] = work[self.rows[e]] / root;
            }
            for e in column {
                work[self.rows[e]] = 0.0;
            }
        }
        Some(Factor {
            symbolic: self,
            values: l,
        })
    }
}

impl Factor<'_> {
    /// The solution `x` of `L L^T x = b`.
    #[must_use]
    pub fn solve(&self, b: &[f64]) -> Vec<f64> {
        let s = self.symbolic;
        let n = s.position.len();
        let mut y = vec![0.0; n];
        for (v, &p) in s.position.iter().enumerate() {
            y[p] = b[v];
        }
        for j in 0..n {
            y[j] /= self.values[s.start[j]];
            let yj = y[j];
            for e in s.start[j] + 1..s.start[j + 1] {
                y[s.rows[e]] = crate::mul_add(-self.values[e], yj, y[s.rows[e]]);
            }
        }
        for j in (0..n).rev() {
            let mut sum = y[j];
            for e in s.start[j] + 1..s.start[j + 1] {
                sum = crate::mul_add(-self.values[e], y[s.rows[e]], sum);
            }
            y[j] = sum / self.values[s.start[j]];
        }
        s.position.iter().map(|&p| y[p]).collect()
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
