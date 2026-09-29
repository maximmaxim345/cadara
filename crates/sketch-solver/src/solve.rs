//! Damped least-squares (Levenberg-Marquardt) solving.

use crate::system::{PointHandle, ScalarHandle, System};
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
    /// Whether the residuals vanished.
    pub status: SolveStatus,
    /// Number of LM iterations spent.
    pub iterations: usize,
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
    point_slots: Vec<usize>,
    scalar_slots: Vec<usize>,
}

impl Determination {
    /// Whether both coordinates of the point are pinned down.
    #[must_use]
    pub fn point(&self, h: PointHandle) -> bool {
        let slot = self.point_slots[h.0];
        self.vars[slot] && self.vars[slot + 1]
    }

    /// Whether the scalar is pinned down.
    #[must_use]
    pub fn scalar(&self, h: ScalarHandle) -> bool {
        self.vars[self.scalar_slots[h.0]]
    }
}

const TOLERANCE: f64 = 1e-10;
const MAX_ITERATIONS: usize = 200;

impl System {
    /// Moves free variables until all constraint residuals vanish.
    pub fn solve(&mut self) -> SolveResult {
        let free = self.free_slots();
        if free.is_empty() || self.constraints.is_empty() {
            return SolveResult {
                status: SolveStatus::Converged,
                iterations: 0,
                residual: 0.0,
            };
        }
        let free_count = free.len();
        let mut residuals = self.residual_vector();
        let residual_count = residuals.len();
        let mut jacobian = self.numeric_jacobian(&free, residual_count);
        let mut lambda = 1e-3;
        let mut iterations = 0;

        while iterations < MAX_ITERATIONS && residuals.amax() >= TOLERANCE {
            iterations += 1;
            let damped = jacobian.transpose() * &jacobian
                + DMatrix::identity(free_count, free_count) * lambda;
            let gradient = jacobian.transpose() * &residuals;
            let Some(cholesky) = damped.cholesky() else {
                lambda *= 10.0;
                if lambda > 1e10 {
                    break;
                }
                continue;
            };
            let step = cholesky.solve(&(-gradient));

            let saved: Vec<f64> = free.iter().map(|&slot| self.vars[slot]).collect();
            for (col, &slot) in free.iter().enumerate() {
                self.vars[slot] += step[col];
            }
            let new_residuals = self.residual_vector();
            if new_residuals.norm() < residuals.norm() {
                residuals = new_residuals;
                lambda = (lambda / 10.0).max(1e-12);
                jacobian = self.numeric_jacobian(&free, residual_count);
            } else {
                for (col, &slot) in free.iter().enumerate() {
                    self.vars[slot] = saved[col];
                }
                lambda *= 10.0;
                if lambda > 1e10 {
                    break;
                }
            }
        }

        let residual = residuals.amax();
        SolveResult {
            status: if residual < TOLERANCE {
                SolveStatus::Converged
            } else {
                SolveStatus::Inconsistent
            },
            iterations,
            residual,
        }
    }

    /// Reports degrees of freedom at the current variable values. Call after
    /// a converged solve. Drag constraints are ignored.
    #[must_use]
    pub fn analyze(&self) -> ConstraintState {
        let mut sys = self.clone();
        sys.constraints
            .retain(|c| !matches!(c, crate::Constraint::Drag { .. }));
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
        let mut sys = self.clone();
        sys.constraints
            .retain(|c| !matches!(c, crate::Constraint::Drag { .. }));
        let mut vars = sys.frozen.clone();
        let free = sys.free_slots();
        if !free.is_empty() && !sys.constraints.is_empty() {
            let residual_count = sys.residual_vector().len();
            let jacobian = sys.numeric_jacobian(&free, residual_count);
            // Zero rows keep the decomposition square so it spans the whole null space.
            let rows = residual_count.max(free.len());
            let mut square = DMatrix::zeros(rows, free.len());
            square.rows_mut(0, residual_count).copy_from(&jacobian);
            let svd = square.svd(false, true);
            if let Some(v_t) = &svd.v_t {
                let null: Vec<usize> = (0..svd.singular_values.len())
                    .filter(|&k| svd.singular_values[k] < 1e-8)
                    .collect();
                for (col, &slot) in free.iter().enumerate() {
                    vars[slot] = null.iter().all(|&k| v_t[(k, col)].abs() < 1e-6);
                }
            }
        }
        Determination {
            vars,
            point_slots: sys.point_slots().to_vec(),
            scalar_slots: sys.scalar_slots().to_vec(),
        }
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

    /// Central-difference Jacobian over the free variables.
    pub(crate) fn numeric_jacobian(&mut self, free: &[usize], m: usize) -> DMatrix<f64> {
        let mut jacobian = DMatrix::zeros(m, free.len());
        for (col, &slot) in free.iter().enumerate() {
            let original = self.vars[slot];
            let h = 1e-7 * original.abs().max(1.0);
            self.vars[slot] = original + h;
            let r_plus = self.residual_vector();
            self.vars[slot] = original - h;
            let r_minus = self.residual_vector();
            self.vars[slot] = original;
            for row in 0..m {
                jacobian[(row, col)] = (r_plus[row] - r_minus[row]) / (2.0 * h);
            }
        }
        jacobian
    }
}
