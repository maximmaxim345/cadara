//! Sparse numeric Jacobians and the normal equations they give.

use crate::constraint::{held_gaps, Equations, Vec2};
use crate::real::Dual;
use crate::sparse::Symbolic;
use crate::system::{PointHandle, ScalarHandle, System};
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
    /// Number of free columns.
    columns: usize,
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
        let mut assemble_work = 0_u64;
        let blocks = sys
            .constraints
            .iter()
            .zip(evaluating)
            .map(|(c, evaluating)| {
                let first_row = values.len();
                c.residuals(sys, &mut values);
                let mut columns: Vec<usize> = sys.reads(c).into_iter().map(|s| column[s]).collect();
                columns.sort_unstable();
                columns.dedup();
                let (rows, count) = (values.len() - first_row, columns.len());
                let differences = evaluating.saturating_mul(2 * count as u64);
                assemble_work = assemble_work
                    .saturating_add(differences)
                    .saturating_add(product(rows * count, count + 3) / 2);
                work.holds(assemble_work)?;
                Some(Block {
                    first_row,
                    rows,
                    columns,
                })
            })
            .collect::<Option<Vec<Block>>>()?;
        Some(Self {
            blocks,
            columns: free.len(),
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
        let n = structure.columns;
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
        let mut gradient = vec![0.0; structure.columns];
        for ((block, values), pairs) in structure.blocks.iter().zip(jacobian).zip(&self.pairs) {
            let width = block.columns.len();
            for r in 0..block.rows {
                let row = &values[r * width..(r + 1) * width];
                let residual = residuals[block.first_row + r];
                let mut pairs = pairs.iter();
                for (x, (&dx, &column)) in row.iter().zip(&block.columns).enumerate() {
                    gradient[column] = crate::mul_add(dx, residual, gradient[column]);
                    for (&dy, &at) in row[x..].iter().zip(&mut pairs) {
                        normal[at] = crate::mul_add(dx, dy, normal[at]);
                    }
                }
            }
        }
        (normal, gradient)
    }

    /// `normal` with each of `lambdas` times the metric added.
    pub fn damped<const LANES: usize>(
        &self,
        normal: &[f64],
        lambdas: [f64; LANES],
    ) -> Vec<[f64; LANES]> {
        let mut damped: Vec<[f64; LANES]> = normal.iter().map(|&v| [v; LANES]).collect();
        for &(at, value) in &self.metric {
            for (entry, lambda) in damped[at].iter_mut().zip(lambdas) {
                *entry = crate::mul_add(lambda, value, *entry);
            }
        }
        damped
    }
}

/// Fills `values` with the central-difference derivatives of the rows of `block`.
struct Differences<'a> {
    sys: &'a mut System,
    free: &'a [usize],
    block: &'a Block,
    values: &'a mut [f64],
}

impl Equations for Differences<'_> {
    type Number = f64;
    type Output = ();

    fn of<const POINTS: usize, const SCALARS: usize, const ROWS: usize>(
        self,
        points: [PointHandle; POINTS],
        scalars: [ScalarHandle; SCALARS],
        residuals: impl Fn([Vec2<f64>; POINTS], [f64; SCALARS]) -> [f64; ROWS],
    ) {
        let Self {
            sys,
            free,
            block,
            values,
        } = self;
        let width = block.columns.len();
        let (stored, places) = (sys.values(points, scalars), sys.places(points, scalars));
        for (at, &column) in block.columns.iter().enumerate() {
            let slot = free[column];
            let original = sys.vars[slot];
            let h = 1e-7 * original.abs().max(1.0);
            let mut moved = |value: f64| {
                let Some((point_slots, scalar_slots)) = &places else {
                    sys.vars[slot] = value;
                    let (points, scalars) = sys.values(points, scalars);
                    return residuals(points, scalars);
                };
                let (mut points, mut scalars) = stored;
                for (point, first) in points.iter_mut().zip(point_slots) {
                    if *first == slot {
                        point.0 = value;
                    }
                    if *first + 1 == slot {
                        point.1 = value;
                    }
                }
                for (scalar, at) in scalars.iter_mut().zip(scalar_slots) {
                    if *at == slot {
                        *scalar = value;
                    }
                }
                residuals(points, scalars)
            };
            let plus = moved(original + h);
            let minus = moved(original - h);
            sys.vars[slot] = original;
            for row in 0..ROWS {
                values[row * width + at] = (plus[row] - minus[row]) / (2.0 * h);
            }
        }
    }

    fn held(self, points: &[(PointHandle, Vec2<f64>)], scalars: &[(ScalarHandle, f64)]) {
        let Self {
            sys,
            free,
            block,
            values,
        } = self;
        let width = block.columns.len();
        for (at, &column) in block.columns.iter().enumerate() {
            let slot = free[column];
            let original = sys.vars[slot];
            let h = 1e-7 * original.abs().max(1.0);
            sys.vars[slot] = original + h;
            let plus = held_gaps(sys, points, scalars);
            sys.vars[slot] = original - h;
            let minus = held_gaps(sys, points, scalars);
            sys.vars[slot] = original;
            for (row, (plus, minus)) in plus.iter().zip(&minus).enumerate() {
                values[row * width + at] = (plus - minus) / (2.0 * h);
            }
        }
    }
}

/// Reads the derivatives of the rows by the variable `var` gives a slope.
struct Slopes<'a, F> {
    sys: &'a System,
    var: F,
    out: &'a mut Vec<f64>,
}

impl<F: Fn(usize) -> Dual> Equations for Slopes<'_, F> {
    type Number = Dual;
    type Output = ();

    fn of<const POINTS: usize, const SCALARS: usize, const ROWS: usize>(
        self,
        points: [PointHandle; POINTS],
        scalars: [ScalarHandle; SCALARS],
        residuals: impl Fn([Vec2<Dual>; POINTS], [Dual; SCALARS]) -> [Dual; ROWS],
    ) {
        let points = points.map(|p| self.sys.point_at(p, &self.var));
        let scalars = scalars.map(|s| self.sys.scalar_at(s, &self.var));
        self.out
            .extend(residuals(points, scalars).map(|residual| residual.slope));
    }

    fn held(self, points: &[(PointHandle, Vec2<f64>)], scalars: &[(ScalarHandle, f64)]) {
        for (p, _) in points {
            let (x, y) = self.sys.point_at(*p, &self.var);
            self.out.extend([x.slope, y.slope]);
        }
        let scalars = scalars
            .iter()
            .map(|(s, _)| self.sys.scalar_at(*s, &self.var));
        self.out.extend(scalars.map(|scalar| scalar.slope));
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
        self.fill_jacobian(free, structure, &mut values);
        values
    }

    /// Like [`System::sparse_jacobian`], over the values of an earlier Jacobian of `structure`.
    pub(crate) fn fill_jacobian(
        &mut self,
        free: &[usize],
        structure: &Structure,
        values: &mut Jacobian,
    ) {
        let constraints = std::mem::take(&mut self.constraints);
        for ((constraint, block), values) in constraints.iter().zip(&structure.blocks).zip(values) {
            constraint.equations(Differences {
                sys: self,
                free,
                block,
                values,
            });
        }
        self.constraints = constraints;
    }

    /// The rows of the exact Jacobian over `free` as `(column, derivative)` lists.
    ///
    /// The rounding of a difference quotient can make a constraint that repeats another look independent.
    /// Steps of a solve keep [`Self::sparse_jacobian`], since saved sketches rest on every bit of where they end.
    pub(crate) fn jacobian_rows(&self, free: &[usize]) -> Vec<Vec<(usize, f64)>> {
        let mut column = vec![None; self.vars.len()];
        for (at, &slot) in free.iter().enumerate() {
            column[slot] = Some(at);
        }
        let mut rows = Vec::new();
        let (mut values, mut residuals) = (Vec::new(), Vec::new());
        for c in &self.constraints {
            let mut slots = self.reads(c);
            slots.sort_unstable();
            slots.dedup();
            let first = rows.len();
            c.residuals(self, &mut values);
            rows.resize(values.len(), Vec::new());
            for slot in slots {
                residuals.clear();
                c.equations(Slopes {
                    sys: self,
                    var: self.along(slot),
                    out: &mut residuals,
                });
                let column = column[slot].expect("a constraint reads free slots only");
                for (row, residual) in rows[first..].iter_mut().zip(&residuals) {
                    row.push((column, *residual));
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
