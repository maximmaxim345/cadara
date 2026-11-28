//! Damped least-squares (Levenberg-Marquardt) solving.

use crate::system::{PointDef, PointHandle, ScalarHandle, System};
use nalgebra::{DMatrix, DVector};

/// Outcome of a [`System::solve`] run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolveStatus {
    /// All residuals below tolerance.
    Converged,
    /// Solver stalled with residuals remaining: constraints contradict each other.
    Inconsistent,
}

/// Solve statistics returned by [`System::solve`].
#[derive(Debug, Clone, PartialEq)]
pub struct SolveResult {
    pub status: SolveStatus,
    /// Infinity norm of the final residual vector.
    pub residual: f64,
}

/// Constraint coverage of a system, reported by [`System::analyze`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintState {
    /// Some variables remain free to move.
    UnderConstrained {
        /// Number of remaining degrees of freedom.
        dof: usize,
    },
    /// Every variable is pinned by exactly enough constraints.
    FullyConstrained,
    /// Constraints are consistent but some are redundant.
    Redundant,
}

/// Which variables of a [`System`] no longer move, reported by [`System::determined`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Determination {
    vars: Vec<bool>,
    /// Whether each point is pinned down.
    points: Vec<bool>,
    scalar_slots: Vec<usize>,
}

impl Determination {
    /// Whether the point can no longer move.
    #[must_use]
    pub fn point(&self, h: PointHandle) -> bool {
        self.points[h.0]
    }

    /// Whether the scalar is pinned down.
    #[must_use]
    pub fn scalar(&self, h: ScalarHandle) -> bool {
        self.vars[self.scalar_slots[h.0]]
    }
}

/// A quantity that [`System::solve_keeping`] changes as little as the constraints allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// The offset from the first point to the second.
    Offset(PointHandle, PointHandle),
    Scalar(ScalarHandle),
}

pub const TOLERANCE: f64 = 1e-10;
const MAX_ITERATIONS: usize = 200;
const STAGES: u32 = 8;
/// Weight of moving a variable against changing a kept quantity.
const MOVE_WEIGHT: f64 = 1e-2;

impl System {
    /// Moves free variables until all constraint residuals vanish.
    ///
    /// A system without drags that stalls is solved again from the start with its
    /// residuals shrinking to zero in stages, which reaches far targets in small steps.
    pub fn solve(&mut self) -> SolveResult {
        self.solve_in(None)
    }

    /// Like [`System::solve`], but steps toward the solution that changes `kept` least.
    pub fn solve_keeping(&mut self, kept: &[Kept]) -> SolveResult {
        self.solve_in(Some(kept))
    }

    fn solve_in(&mut self, kept: Option<&[Kept]>) -> SolveResult {
        let free = self.free_slots();
        if free.is_empty() || self.constraints.is_empty() {
            return SolveResult {
                status: SolveStatus::Converged,
                residual: 0.0,
            };
        }
        // Steps are damped in this metric, so with `kept` they change those quantities least.
        let identity = DMatrix::identity(free.len(), free.len());
        let metric = match kept {
            Some(kept) => {
                let shape = self.kept_jacobian(&free, kept);
                shape.transpose() * shape + &identity * MOVE_WEIGHT
            }
            None => identity,
        };
        let start = self.vars.clone();
        let none = DVector::zeros(self.residual_vector().len());
        let mut residual = self.descend(&free, &none, &metric, MAX_ITERATIONS).0;
        let drags = self
            .constraints
            .iter()
            .any(|c| matches!(c, crate::Constraint::Drag { .. }));
        if residual >= TOLERANCE && !drags {
            let stalled = std::mem::replace(&mut self.vars, start);
            let initial = self.residual_vector();
            for stage in (0..STAGES).rev() {
                residual = self
                    .descend(
                        &free,
                        &(&initial * (f64::from(stage) / f64::from(STAGES))),
                        &metric,
                        MAX_ITERATIONS,
                    )
                    .0;
                if residual >= TOLERANCE {
                    break;
                }
            }
            if residual >= TOLERANCE {
                self.vars = stalled;
                residual = self.residual_vector().amax();
            }
        }
        SolveResult {
            status: if residual < TOLERANCE {
                SolveStatus::Converged
            } else {
                SolveStatus::Inconsistent
            },
            residual,
        }
    }

    /// At most `iterations` damped least-squares steps until the residuals reach `target`, returning the largest gap left and the steps taken.
    pub(crate) fn descend(
        &mut self,
        free: &[usize],
        target: &DVector<f64>,
        metric: &DMatrix<f64>,
        iterations: usize,
    ) -> (f64, usize) {
        let mut residuals = self.residual_vector() - target;
        let (mut normal, mut gradient) = self.normal_equations(free, &residuals);
        let mut lambda = 1e-3;

        let mut taken = 0;
        while taken < iterations {
            if residuals.amax() < TOLERANCE {
                break;
            }
            taken += 1;
            let damped = &normal + metric * lambda;
            let improved = damped.cholesky().is_some_and(|cholesky| {
                let step = cholesky.solve(&(-&gradient));
                let saved: Vec<f64> = free.iter().map(|&slot| self.vars[slot]).collect();
                for (col, &slot) in free.iter().enumerate() {
                    self.vars[slot] += step[col];
                }
                let trial = self.residual_vector() - target;
                if trial.norm() < residuals.norm() {
                    residuals = trial;
                    true
                } else {
                    for (col, &slot) in free.iter().enumerate() {
                        self.vars[slot] = saved[col];
                    }
                    false
                }
            });
            if improved {
                lambda = (lambda / 10.0).max(1e-12);
                (normal, gradient) = self.normal_equations(free, &residuals);
            } else {
                lambda *= 10.0;
                if lambda > 1e10 {
                    break;
                }
            }
        }
        (residuals.amax(), taken)
    }

    /// The normal matrix `J^T J` and the gradient `J^T r` of the residuals at the current values.
    fn normal_equations(
        &mut self,
        free: &[usize],
        residuals: &DVector<f64>,
    ) -> (DMatrix<f64>, DVector<f64>) {
        let jacobian = self.numeric_jacobian(free, residuals.len());
        let transposed = jacobian.transpose();
        (&transposed * &jacobian, transposed * residuals)
    }

    /// Reports degrees of freedom at the current variable values. Call after
    /// a converged solve. Drag constraints are ignored.
    #[must_use]
    pub fn analyze(&self) -> ConstraintState {
        let mut sys = self.without_drags();
        let free = sys.free_slots();
        if free.is_empty() {
            return ConstraintState::FullyConstrained;
        }
        if sys.constraints.is_empty() {
            return ConstraintState::UnderConstrained { dof: free.len() };
        }
        let residual_count = sys.residual_vector().len();
        let jacobian = sys.numeric_jacobian(&free, residual_count);
        let rank = jacobian.rank(1e-8);
        let dof = free.len() - rank;
        if dof > 0 {
            ConstraintState::UnderConstrained { dof }
        } else if residual_count > rank {
            ConstraintState::Redundant
        } else {
            ConstraintState::FullyConstrained
        }
    }

    /// Which variables the constraints pin down at the current values, ignoring drags.
    #[must_use]
    pub fn determined(&self) -> Determination {
        let mut sys = self.without_drags();
        let mut vars = sys.frozen.clone();
        let free = sys.free_slots();
        // Directions the free variables can still move in together.
        let mut null: Vec<Vec<f64>> = (0..free.len())
            .map(|col| {
                (0..free.len())
                    .map(|i| f64::from(u8::from(i == col)))
                    .collect()
            })
            .collect();
        if !free.is_empty() && !sys.constraints.is_empty() {
            let residual_count = sys.residual_vector().len();
            let jacobian = sys.numeric_jacobian(&free, residual_count);
            // Zero rows keep the decomposition square so it spans the whole null space.
            let rows = residual_count.max(free.len());
            let mut square = DMatrix::zeros(rows, free.len());
            square.rows_mut(0, residual_count).copy_from(&jacobian);
            let svd = square.svd(false, true);
            if let Some(v_t) = &svd.v_t {
                null = (0..svd.singular_values.len())
                    .filter(|&k| svd.singular_values[k] < 1e-8)
                    .map(|k| v_t.row(k).iter().copied().collect())
                    .collect();
            }
        }
        for (col, &slot) in free.iter().enumerate() {
            vars[slot] = null.iter().all(|n| n[col].abs() < 1e-6);
        }
        let computed: Vec<PointHandle> = (0..sys.point_defs().len())
            .filter(|&h| !matches!(sys.point_defs()[h], PointDef::Var(_)))
            .map(PointHandle)
            .collect();
        let mut pinned = vec![true; computed.len()];
        for direction in &null {
            for (at, speed) in sys
                .point_motions(&free, direction, &computed)
                .into_iter()
                .enumerate()
            {
                pinned[at] &= speed < 1e-6;
            }
        }
        let mut pinned = pinned.into_iter();
        let points = sys
            .point_defs()
            .iter()
            .map(|def| match def {
                PointDef::Var(slot) => vars[*slot] && vars[slot + 1],
                _ => pinned.next().unwrap_or(false),
            })
            .collect();
        Determination {
            vars,
            points,
            scalar_slots: sys.scalar_slots().to_vec(),
        }
    }

    /// How fast each of `points` moves when the free variables move along `direction`.
    fn point_motions(
        &mut self,
        free: &[usize],
        direction: &[f64],
        points: &[PointHandle],
    ) -> Vec<f64> {
        const STEP: f64 = 1e-6;
        let original: Vec<f64> = free.iter().map(|&slot| self.vars[slot]).collect();
        let at = |sign: f64, sys: &mut Self| -> Vec<(f64, f64)> {
            for (col, &slot) in free.iter().enumerate() {
                sys.vars[slot] = (sign * STEP).mul_add(direction[col], original[col]);
            }
            points.iter().map(|h| sys.point(*h)).collect()
        };
        let (ahead, behind) = (at(1.0, self), at(-1.0, self));
        for (col, &slot) in free.iter().enumerate() {
            self.vars[slot] = original[col];
        }
        ahead
            .iter()
            .zip(&behind)
            .map(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1) / (2.0 * STEP))
            .collect()
    }

    fn without_drags(&self) -> Self {
        let mut sys = self.clone();
        sys.constraints
            .retain(|c| !matches!(c, crate::Constraint::Drag { .. }));
        sys
    }

    pub(crate) fn free_slots(&self) -> Vec<usize> {
        self.frozen
            .iter()
            .enumerate()
            .filter(|(_, frozen)| !**frozen)
            .map(|(i, _)| i)
            .collect()
    }

    pub(crate) fn residual_vector(&self) -> DVector<f64> {
        let mut out = Vec::new();
        for c in &self.constraints {
            c.residuals(self, &mut out);
        }
        DVector::from_vec(out)
    }

    /// How the kept quantities change with each free variable.
    fn kept_jacobian(&mut self, free: &[usize], kept: &[Kept]) -> DMatrix<f64> {
        let values = |sys: &Self| {
            let mut out = Vec::new();
            for k in kept {
                match *k {
                    Kept::Offset(a, b) => {
                        let ((ax, ay), (bx, by)) = (sys.point(a), sys.point(b));
                        out.extend([bx - ax, by - ay]);
                    }
                    Kept::Scalar(s) => out.push(sys.scalar(s)),
                }
            }
            DVector::from_vec(out)
        };
        let rows = values(self).len();
        self.central_differences(free, rows, values)
    }

    /// Central-difference Jacobian over the free variables, evaluating only the constraints that read each one.
    pub(crate) fn numeric_jacobian(&mut self, free: &[usize], m: usize) -> DMatrix<f64> {
        let mut first_rows = Vec::with_capacity(self.constraints.len());
        let mut readers: Vec<Vec<usize>> = vec![Vec::new(); self.vars.len()];
        let mut values = Vec::new();
        for (i, c) in self.constraints.iter().enumerate() {
            first_rows.push(values.len());
            c.residuals(self, &mut values);
            for slot in self.reads(c) {
                if readers[slot].last() != Some(&i) {
                    readers[slot].push(i);
                }
            }
        }
        let mut jacobian = DMatrix::zeros(m, free.len());
        let (mut plus, mut minus) = (Vec::new(), Vec::new());
        for (col, &slot) in free.iter().enumerate() {
            let original = self.vars[slot];
            let h = 1e-7 * original.abs().max(1.0);
            for &i in &readers[slot] {
                plus.clear();
                minus.clear();
                self.vars[slot] = original + h;
                self.constraints[i].residuals(self, &mut plus);
                self.vars[slot] = original - h;
                self.constraints[i].residuals(self, &mut minus);
                for (k, (p, q)) in plus.iter().zip(&minus).enumerate() {
                    jacobian[(first_rows[i] + k, col)] = (p - q) / (2.0 * h);
                }
            }
            self.vars[slot] = original;
        }
        jacobian
    }

    /// Central-difference derivatives of the `m` long `values` over the free variables.
    fn central_differences(
        &mut self,
        free: &[usize],
        m: usize,
        values: impl Fn(&Self) -> DVector<f64>,
    ) -> DMatrix<f64> {
        let mut jacobian = DMatrix::zeros(m, free.len());
        for (col, &slot) in free.iter().enumerate() {
            let original = self.vars[slot];
            let h = 1e-7 * original.abs().max(1.0);
            self.vars[slot] = original + h;
            let plus = values(self);
            self.vars[slot] = original - h;
            let minus = values(self);
            self.vars[slot] = original;
            for row in 0..m {
                jacobian[(row, col)] = (plus[row] - minus[row]) / (2.0 * h);
            }
        }
        jacobian
    }
}
