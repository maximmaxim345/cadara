//! Sparse numeric Jacobians and the normal equations they give.

use crate::constraint::Constraint;
use crate::real::Dual;
use crate::sparse::Symbolic;
use crate::system::{PointHandle, System};

/// The residual rows of one constraint and the free columns they read.
#[derive(Debug, Clone)]
pub struct Block {
    pub first_row: usize,
    pub rows: usize,
    /// Free columns read, ascending.
    pub columns: Vec<usize>,
}

/// Which free columns each constraint's rows depend on.
#[derive(Debug, Clone)]
pub struct Structure {
    pub blocks: Vec<Block>,
    /// The blocks reading each free column, with the column's place in the block.
    readers: Vec<Vec<(usize, usize)>>,
}

/// Derivatives of each block's rows, row by row over its columns.
pub type Jacobian = Vec<Vec<f64>>;

/// A symmetric matrix over the free columns as `(a, b, value)` with `a <= b`, an entry listed twice adding up.
pub type Metric = Vec<(usize, usize, f64)>;

/// The normal equations `J^T J + lambda M` of a structure, stored for a sparse factorization.
#[derive(Debug, Clone)]
pub struct Normal {
    pub symbolic: Symbolic,
    /// Per block, where each pair of its columns is stored, row by row over the upper triangle.
    pairs: Vec<Vec<usize>>,
    /// Where each metric entry is stored.
    metric: Vec<(usize, f64)>,
}

impl Structure {
    /// The structure of the constraints of `sys` over `free`.
    pub fn new(sys: &System, free: &[usize]) -> Self {
        let mut column = vec![usize::MAX; sys.vars.len()];
        for (at, &slot) in free.iter().enumerate() {
            column[slot] = at;
        }
        let mut values = Vec::new();
        let mut readers = vec![Vec::new(); free.len()];
        let blocks = sys
            .constraints
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let first_row = values.len();
                c.residuals(sys, &mut values);
                let mut columns: Vec<usize> = sys.reads(c).into_iter().map(|s| column[s]).collect();
                columns.sort_unstable();
                columns.dedup();
                for (at, &c) in columns.iter().enumerate() {
                    readers[c].push((i, at));
                }
                Block {
                    first_row,
                    rows: values.len() - first_row,
                    columns,
                }
            })
            .collect();
        Self { blocks, readers }
    }
}

impl Normal {
    pub fn new(structure: &Structure, metric: &Metric) -> Self {
        let n = structure.readers.len();
        let metric_columns: Vec<[usize; 2]> = metric.iter().map(|&(a, b, _)| [a, b]).collect();
        let symbolic = Symbolic::new(
            n,
            structure
                .blocks
                .iter()
                .map(|b| b.columns.as_slice())
                .chain(metric_columns.iter().map(<[usize; 2]>::as_slice)),
        );
        let stored = |a: usize, b: usize| {
            symbolic
                .entry(a, b)
                .expect("the structure holds every pair of a clique")
        };
        let pairs = structure
            .blocks
            .iter()
            .map(|b| {
                let mut out = Vec::new();
                for (x, &a) in b.columns.iter().enumerate() {
                    for &c in &b.columns[x..] {
                        out.push(stored(a, c));
                    }
                }
                out
            })
            .collect();
        let metric = metric
            .iter()
            .map(|&(a, b, value)| (stored(a, b), value))
            .collect();
        Self {
            symbolic,
            pairs,
            metric,
        }
    }

    /// The stored values of `J^T J` and the gradient `J^T r`.
    pub fn assemble(
        &self,
        structure: &Structure,
        jacobian: &Jacobian,
        residuals: &[f64],
    ) -> (Vec<f64>, Vec<f64>) {
        let mut normal = vec![0.0; self.symbolic.entries()];
        let mut gradient = vec![0.0; structure.readers.len()];
        for ((block, values), pairs) in structure.blocks.iter().zip(jacobian).zip(&self.pairs) {
            let width = block.columns.len();
            for r in 0..block.rows {
                let row = &values[r * width..(r + 1) * width];
                let residual = residuals[block.first_row + r];
                let mut at = 0;
                for (x, &dx) in row.iter().enumerate() {
                    gradient[block.columns[x]] =
                        crate::mul_add(dx, residual, gradient[block.columns[x]]);
                    for &dy in &row[x..] {
                        normal[pairs[at]] = crate::mul_add(dx, dy, normal[pairs[at]]);
                        at += 1;
                    }
                }
            }
        }
        (normal, gradient)
    }

    /// `normal` with `lambda` times the metric added.
    pub fn damped(&self, normal: &[f64], lambda: f64) -> Vec<f64> {
        let mut damped = normal.to_vec();
        for &(at, value) in &self.metric {
            damped[at] = crate::mul_add(lambda, value, damped[at]);
        }
        damped
    }
}

impl System {
    /// Central-difference derivatives of the rows of `structure`, evaluating only the constraints that read each column.
    pub(crate) fn sparse_jacobian(&mut self, free: &[usize], structure: &Structure) -> Jacobian {
        let mut values: Jacobian = structure
            .blocks
            .iter()
            .map(|b| vec![0.0; b.rows * b.columns.len()])
            .collect();
        let (mut plus, mut minus) = (Vec::new(), Vec::new());
        for (col, &slot) in free.iter().enumerate() {
            let original = self.vars[slot];
            let h = 1e-7 * original.abs().max(1.0);
            for &(i, at) in &structure.readers[col] {
                plus.clear();
                minus.clear();
                self.vars[slot] = original + h;
                self.constraints[i].residuals(self, &mut plus);
                self.vars[slot] = original - h;
                self.constraints[i].residuals(self, &mut minus);
                let width = structure.blocks[i].columns.len();
                for (k, (p, q)) in plus.iter().zip(&minus).enumerate() {
                    values[i][k * width + at] = (p - q) / (2.0 * h);
                }
            }
            self.vars[slot] = original;
        }
        values
    }

    /// The rows of the exact Jacobian over `free` as `(column, derivative)` lists.
    pub(crate) fn jacobian_rows(&self, free: &[usize]) -> Vec<Vec<(usize, f64)>> {
        let mut column = vec![None; self.vars.len()];
        for (at, &slot) in free.iter().enumerate() {
            column[slot] = Some(at);
        }
        self.slopes(&self.constraints, &column)
    }

    /// The exact derivatives of the equations of `constraints` as `(column, derivative)` lists, `column` holding that of each free slot.
    ///
    /// The rounding of a difference quotient can make a constraint that repeats another look independent.
    /// Steps of a solve keep [`Self::sparse_jacobian`], since saved sketches rest on every bit of where they end.
    pub(crate) fn slopes(
        &self,
        constraints: &[Constraint],
        column: &[Option<usize>],
    ) -> Vec<Vec<(usize, f64)>> {
        let mut rows = Vec::new();
        let (mut values, mut residuals) = (Vec::new(), Vec::new());
        for c in constraints {
            let mut slots = self.reads(c);
            slots.sort_unstable();
            slots.dedup();
            let first = rows.len();
            c.residuals(self, &mut values);
            rows.resize(values.len(), Vec::new());
            for slot in slots {
                residuals.clear();
                c.equations(&self.along(slot), self, &mut residuals);
                let column = column[slot].expect("a constraint reads free slots only");
                for (row, residual) in rows[first..].iter_mut().zip(&residuals) {
                    row.push((column, residual.slope));
                }
            }
        }
        rows
    }

    /// How the point moves with each free variable it depends on, as `(column, (x, y))`, `column` holding that of each free slot.
    pub(crate) fn point_slopes(
        &self,
        h: PointHandle,
        column: &[Option<usize>],
    ) -> Vec<(usize, (f64, f64))> {
        let mut slots = Vec::new();
        self.point_slots(h, &mut slots);
        slots.sort_unstable();
        slots.dedup();
        slots
            .into_iter()
            .filter_map(|slot| {
                let (x, y) = self.point_at(h, &self.along(slot));
                Some((column[slot]?, (x.slope, y.slope)))
            })
            .collect()
    }

    /// The variables, that of `slot` as the one derivatives are taken along.
    fn along(&self, slot: usize) -> impl Fn(usize) -> Dual + '_ {
        move |at| {
            if at == slot {
                Dual::variable(self.vars[at])
            } else {
                self.vars[at].into()
            }
        }
    }
}
