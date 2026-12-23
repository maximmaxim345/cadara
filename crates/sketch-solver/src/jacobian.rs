//! Sparse numeric Jacobians and the normal equations they give.

use crate::sparse::Symbolic;
use crate::system::System;
use crate::work::{product, Work};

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
    /// The work of evaluating the residuals once.
    pub residual_work: u64,
    /// The work of one Jacobian and of adding up its normal equations.
    assemble_work: u64,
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
    pub fn new(sys: &System, free: &[usize], work: &Work) -> Option<Self> {
        let evaluating = sys.residual_work();
        let residual_work: u64 = evaluating.iter().sum();
        work.spend(residual_work.saturating_mul(2))?;
        let mut column = vec![usize::MAX; sys.vars.len()];
        for (at, &slot) in free.iter().enumerate() {
            column[slot] = at;
        }
        let mut values = Vec::new();
        let mut readers = vec![Vec::new(); free.len()];
        let blocks: Vec<Block> = sys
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
        let assemble_work = blocks
            .iter()
            .zip(&evaluating)
            .map(|(block, evaluating)| {
                let (rows, columns) = (block.rows, block.columns.len());
                let differences = evaluating.saturating_mul(2 * columns as u64);
                differences.saturating_add(product(rows * columns, columns + 3) / 2)
            })
            .fold(0, u64::saturating_add);
        Some(Self {
            blocks,
            readers,
            residual_work,
            assemble_work,
        })
    }

    /// The work of a new Jacobian and its products.
    pub const fn assemble_work(&self) -> u64 {
        self.assemble_work
    }
}

impl Normal {
    /// The normal equations of `structure`, `None` when solving them `steps` times takes more than `work`.
    pub fn new(structure: &Structure, metric: &Metric, steps: u64, work: &Work) -> Option<Self> {
        let n = structure.readers.len();
        let metric_columns: Vec<[usize; 2]> = metric.iter().map(|&(a, b, _)| [a, b]).collect();
        let symbolic = Symbolic::within(
            n,
            structure
                .blocks
                .iter()
                .map(|b| b.columns.as_slice())
                .chain(metric_columns.iter().map(<[usize; 2]>::as_slice)),
            steps,
            work,
        )?;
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
        Some(Self {
            symbolic,
            pairs,
            metric,
        })
    }

    /// The work of a new Jacobian and the normal equations it gives.
    pub const fn assemble_work(&self, structure: &Structure) -> u64 {
        structure
            .assemble_work
            .saturating_add(self.symbolic.entries() as u64)
    }

    /// The work of one step: damping, factoring, solving and judging it.
    pub const fn step_work(&self, structure: &Structure) -> u64 {
        let entries = (3 * self.symbolic.entries() + self.metric.len()) as u64;
        self.symbolic
            .work()
            .saturating_add(entries)
            .saturating_add(structure.residual_work)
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

    /// The rows of the Jacobian over `free` as `(column, derivative)` lists.
    pub(crate) fn jacobian_rows(&mut self, free: &[usize]) -> Vec<Vec<(usize, f64)>> {
        let structure =
            Structure::new(self, free, &Work::unlimited()).expect("the work has no end");
        let values = self.sparse_jacobian(free, &structure);
        let mut rows = Vec::new();
        for (block, values) in structure.blocks.iter().zip(&values) {
            let width = block.columns.len();
            for r in 0..block.rows {
                rows.push(
                    block
                        .columns
                        .iter()
                        .enumerate()
                        .map(|(x, &col)| (col, values[r * width + x]))
                        .collect(),
                );
            }
        }
        rows
    }
}
