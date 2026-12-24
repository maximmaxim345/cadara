//! Damped least-squares (Levenberg-Marquardt) solving.

use crate::jacobian::{Metric, Normal, Structure};
use crate::math;
use crate::rank::{Row, Triangular};
use crate::system::{PointDef, PointHandle, ScalarDef, ScalarHandle, System};
use nalgebra::DVector;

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
#[derive(Debug, Clone, PartialEq)]
pub struct Determination {
    vars: Vec<bool>,
    /// Whether each point is pinned down.
    points: Vec<bool>,
    scalars: Vec<bool>,
    /// The free variable slots, in the order of the components of `null`.
    free: Vec<usize>,
    /// An orthonormal basis of the directions the free variables can still move in together.
    null: Vec<Vec<f64>>,
    /// The velocity of each computed point along each direction of `null`, empty for other points.
    computed: Vec<Vec<(f64, f64)>>,
    /// The slot of the x of each point defined by its own variables.
    slots: Vec<Option<usize>>,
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
        self.scalars[h.0]
    }

    /// The velocity of the point along each of an orthonormal basis of the directions the system can still move in.
    #[must_use]
    pub fn motions(&self, h: PointHandle) -> Vec<(f64, f64)> {
        let Some(slot) = self.slots[h.0] else {
            return self.computed[h.0].clone();
        };
        let along =
            |slot: usize, n: &[f64]| self.free.binary_search(&slot).map_or(0.0, |col| n[col]);
        self.null
            .iter()
            .map(|n| (along(slot, n), along(slot + 1, n)))
            .collect()
    }

    /// How many directions the system can still move in.
    #[must_use]
    pub const fn directions(&self) -> usize {
        self.null.len()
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
pub const MAX_ITERATIONS: usize = 200;
const STAGES: u32 = 8;
/// Singular values up to this count as zero for rank and freedom, and the QR reads ones up to about twice it as zero too.
const SINGULAR: f64 = 1e-8;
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
        // Steps are damped in this metric, so with `kept` they change those quantities least.
        let metric = kept.map_or_else(
            || identity(free.len()),
            |kept| self.kept_metric(&free, kept),
        );
        self.solve_by(|sys, target| sys.descend(&free, target, &metric, MAX_ITERATIONS).0)
    }

    /// Solves with `descend`, which moves the free variables until the residuals reach a target and returns the largest gap left.
    pub(crate) fn solve_by(
        &mut self,
        descend: impl Fn(&mut Self, &DVector<f64>) -> f64,
    ) -> SolveResult {
        if self.frozen.iter().all(|frozen| *frozen) || self.constraints.is_empty() {
            let residual = self
                .residual_vector()
                .iter()
                .fold(0.0_f64, |most, r| most.max(r.abs()));
            return SolveResult {
                status: if residual < TOLERANCE {
                    SolveStatus::Converged
                } else {
                    SolveStatus::Inconsistent
                },
                residual,
            };
        }
        let start = self.vars.clone();
        let none = DVector::zeros(self.residual_vector().len());
        let mut residual = descend(self, &none);
        let drags = self
            .constraints
            .iter()
            .any(|c| matches!(c, crate::Constraint::Drag { .. }));
        if residual >= TOLERANCE && !drags {
            let stalled = std::mem::replace(&mut self.vars, start);
            let initial = self.residual_vector();
            for stage in (0..STAGES).rev() {
                residual = descend(self, &(&initial * (f64::from(stage) / f64::from(STAGES))));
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
        metric: &Metric,
        iterations: usize,
    ) -> (f64, usize) {
        let structure = Structure::new(self, free);
        let equations = Normal::new(&structure, metric);
        let mut residuals = self.residual_vector() - target;
        let assemble = |sys: &mut Self, residuals: &DVector<f64>| {
            let jacobian = sys.sparse_jacobian(free, &structure);
            equations.assemble(&structure, &jacobian, residuals.as_slice())
        };
        let (mut normal, mut gradient) = assemble(self, &residuals);
        let mut lambda = 1e-3;

        let mut taken = 0;
        while taken < iterations {
            if residuals.amax() < TOLERANCE {
                break;
            }
            taken += 1;
            let damped = equations.damped(&normal, [lambda]);
            let downhill: Vec<f64> = gradient.iter().map(|g| -g).collect();
            let [step] = equations.symbolic.factor(damped).solve(&downhill);
            let improved = step.is_some_and(|step| {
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
                (normal, gradient) = assemble(self, &residuals);
            } else {
                lambda *= 10.0;
                if lambda > 1e10 {
                    break;
                }
            }
        }
        (residuals.amax(), taken)
    }

    /// Reports degrees of freedom at the current variable values. Call after
    /// a converged solve. Drag constraints are ignored.
    #[must_use]
    pub fn analyze(&self) -> ConstraintState {
        let sys = self.without_drags();
        let free = sys.free_slots();
        if free.is_empty() {
            return ConstraintState::FullyConstrained;
        }
        if sys.constraints.is_empty() {
            return ConstraintState::UnderConstrained { dof: free.len() };
        }
        let rows = sys.jacobian_rows(&free);
        let rank = Triangular::new(free.len(), &rows, SINGULAR).rank();
        let dof = free.len() - rank;
        let repeats = || {
            let count = rows.len();
            let binding = sys.binding_rows(rows);
            if binding.len() == count {
                count > rank
            } else {
                binding.len() > Triangular::new(free.len(), &binding, SINGULAR).rank()
            }
        };
        if dof > 0 {
            ConstraintState::UnderConstrained { dof }
        } else if repeats() {
            ConstraintState::Redundant
        } else {
            ConstraintState::FullyConstrained
        }
    }

    /// The Jacobian `rows` of the constraints that must not repeat each other, all but [`crate::Constraint::Held`].
    pub(crate) fn binding_rows(&self, rows: Vec<Row>) -> Vec<Row> {
        let mut residuals = Vec::new();
        let mut binding = Vec::with_capacity(rows.len());
        for c in &self.constraints {
            c.residuals(self, &mut residuals);
            binding.resize(
                residuals.len(),
                !matches!(c, crate::Constraint::Held { .. }),
            );
        }
        rows.into_iter()
            .zip(binding)
            .filter(|(_, binding)| *binding)
            .map(|(row, _)| row)
            .collect()
    }

    /// Which variables the constraints pin down at the current values, ignoring drags.
    #[must_use]
    pub fn determined(&self) -> Determination {
        let mut sys = self.without_drags();
        let mut vars = sys.frozen.clone();
        let free = sys.free_slots();
        // Directions the free variables can still move in together.
        let null: Vec<Vec<f64>> = if free.is_empty() || sys.constraints.is_empty() {
            (0..free.len())
                .map(|col| {
                    (0..free.len())
                        .map(|i| f64::from(u8::from(i == col)))
                        .collect()
                })
                .collect()
        } else {
            let rows = sys.jacobian_rows(&free);
            Triangular::new(free.len(), &rows, SINGULAR).null_space()
        };
        for (col, &slot) in free.iter().enumerate() {
            vars[slot] = null.iter().all(|n| n[col].abs() < 1e-6);
        }
        let computed: Vec<PointHandle> = (0..sys.point_defs().len())
            .filter(|&h| !matches!(sys.point_defs()[h], PointDef::Var(_)))
            .map(PointHandle)
            .collect();
        let mut computed_motions = vec![Vec::with_capacity(null.len()); computed.len()];
        for direction in &null {
            for (at, velocity) in sys
                .point_motions(&free, direction, &computed)
                .into_iter()
                .enumerate()
            {
                computed_motions[at].push(velocity);
            }
        }
        let mut computed_motions = computed_motions.into_iter();
        let count = sys.point_defs().len();
        let (mut points, mut computed, mut slots) = (
            Vec::with_capacity(count),
            Vec::with_capacity(count),
            Vec::with_capacity(count),
        );
        for def in sys.point_defs() {
            if let PointDef::Var(slot) = *def {
                points.push(vars[slot] && vars[slot + 1]);
                computed.push(Vec::new());
                slots.push(Some(slot));
            } else {
                let velocities = computed_motions.next().unwrap_or_default();
                points.push(velocities.iter().all(|(x, y)| math::hypot(*x, *y) < 1e-6));
                computed.push(velocities);
                slots.push(None);
            }
        }
        let defs = sys.scalar_defs();
        let mut scalars = Vec::with_capacity(defs.len());
        for def in defs {
            let pinned = match *def {
                ScalarDef::Var(slot) => vars[slot],
                ScalarDef::Offset { base, .. } => scalars[base.0],
            };
            scalars.push(pinned);
        }
        Determination {
            vars,
            points,
            scalars,
            free,
            null,
            computed,
            slots,
        }
    }

    /// A copy moved by `mix` of each direction `determination` found, then solved again, `None` when it no longer solves.
    #[must_use]
    pub fn nudged(&self, determination: &Determination, mix: &[f64]) -> Option<Self> {
        let mut sys = self.without_drags();
        for (direction, &share) in determination.null.iter().zip(mix) {
            for (&slot, &component) in determination.free.iter().zip(direction) {
                sys.vars[slot] = math::mul_add(share, component, sys.vars[slot]);
            }
        }
        (sys.solve().status == SolveStatus::Converged).then_some(sys)
    }

    /// The velocity of each of `points` when the free variables move along `direction`.
    fn point_motions(
        &mut self,
        free: &[usize],
        direction: &[f64],
        points: &[PointHandle],
    ) -> Vec<(f64, f64)> {
        const STEP: f64 = 1e-6;
        let original: Vec<f64> = free.iter().map(|&slot| self.vars[slot]).collect();
        let at = |sign: f64, sys: &mut Self| -> Vec<(f64, f64)> {
            for (col, &slot) in free.iter().enumerate() {
                sys.vars[slot] = math::mul_add(sign * STEP, direction[col], original[col]);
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
            .map(|(a, b)| ((a.0 - b.0) / (2.0 * STEP), (a.1 - b.1) / (2.0 * STEP)))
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
        let mut out = Vec::with_capacity(2 * self.constraints.len());
        for c in &self.constraints {
            c.residuals(self, &mut out);
        }
        DVector::from_vec(out)
    }

    /// The metric of steps that change the `kept` quantities least, moving the free variables a little.
    pub(crate) fn kept_metric(&mut self, free: &[usize], kept: &[Kept]) -> Metric {
        let mut column = vec![None; self.vars.len()];
        for (at, &slot) in free.iter().enumerate() {
            column[slot] = Some(at);
        }
        let values = |sys: &Self, k: Kept| match k {
            Kept::Offset(a, b) => {
                let ((ax, ay), (bx, by)) = (sys.point(a), sys.point(b));
                vec![bx - ax, by - ay]
            }
            Kept::Scalar(s) => vec![sys.scalar(s)],
        };
        let mut metric = identity(free.len());
        for entry in &mut metric {
            entry.2 = MOVE_WEIGHT;
        }
        for &k in kept {
            let mut slots = Vec::new();
            match k {
                Kept::Offset(a, b) => {
                    self.point_slots(a, &mut slots);
                    self.point_slots(b, &mut slots);
                }
                Kept::Scalar(s) => slots.push(self.scalar_slot(s)),
            }
            let mut read: Vec<(usize, usize)> = slots
                .into_iter()
                .filter_map(|slot| column[slot].map(|at| (at, slot)))
                .collect();
            read.sort_unstable();
            read.dedup();
            let derivatives: Vec<Vec<f64>> = read
                .iter()
                .map(|&(_, slot)| {
                    let original = self.vars[slot];
                    let h = 1e-7 * original.abs().max(1.0);
                    self.vars[slot] = original + h;
                    let plus = values(self, k);
                    self.vars[slot] = original - h;
                    let minus = values(self, k);
                    self.vars[slot] = original;
                    plus.iter()
                        .zip(&minus)
                        .map(|(p, q)| (p - q) / (2.0 * h))
                        .collect()
                })
                .collect();
            for row in 0..derivatives.first().map_or(0, Vec::len) {
                for (x, &(a, _)) in read.iter().enumerate() {
                    for (y, &(b, _)) in read.iter().enumerate().skip(x) {
                        metric.push((a, b, derivatives[x][row] * derivatives[y][row]));
                    }
                }
            }
        }
        metric
    }
}

/// The identity metric over `n` free variables.
pub fn identity(n: usize) -> Metric {
    (0..n).map(|c| (c, c, 1.0)).collect()
}
