//! Damped least-squares (Levenberg-Marquardt) solving.

use crate::jacobian::{Metric, Normal, Places, Structure};
use crate::math;
use crate::rank::{Row, Triangular};
use crate::system::{PointHandle, ScalarDef, ScalarHandle, System};
use crate::work::{product, reading_work, Work};
use nalgebra::DVector;
use std::collections::BTreeMap;

/// Outcome of a [`System::solve`] run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolveStatus {
    /// All residuals below tolerance.
    Converged,
    /// Solver stalled with residuals remaining: constraints contradict each other.
    Inconsistent,
    /// Solving takes more than [`crate::MAX_WORK`], so the system stays as it was.
    TooLarge,
}

/// Solve statistics returned by [`System::solve`].
#[derive(Debug, Clone, PartialEq)]
pub struct SolveResult {
    pub status: SolveStatus,
    /// Infinity norm of the final residual vector.
    pub residual: f64,
    /// Multiplications the solve took, counted from the structure of the system.
    pub work: u64,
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
    /// The velocity of each point, see [`Self::motions`].
    points: Vec<Vec<(usize, (f64, f64))>>,
    /// Whether each scalar is pinned down.
    scalars: Vec<bool>,
    /// The free variable slots.
    free: Vec<usize>,
    /// How far each free variable moves along each direction that moves it.
    moves: Vec<Vec<(usize, f64)>>,
    directions: usize,
}

impl Determination {
    /// Whether the point can no longer move.
    #[must_use]
    pub fn point(&self, h: PointHandle) -> bool {
        still(self.points[h.0].iter().flat_map(|(_, (x, y))| [*x, *y]))
    }

    /// Whether the scalar is pinned down.
    #[must_use]
    pub fn scalar(&self, h: ScalarHandle) -> bool {
        self.scalars[h.0]
    }

    /// The velocity of the point along each direction that moves it, of an orthonormal basis of those the system can still move in.
    #[must_use]
    pub fn motions(&self, h: PointHandle) -> &[(usize, (f64, f64))] {
        &self.points[h.0]
    }

    /// The directions are numbered below this, with gaps.
    #[must_use]
    pub const fn directions(&self) -> usize {
        self.directions
    }
}

/// Whether a point or scalar with these velocities counts as pinned down.
fn still(velocities: impl Iterator<Item = f64>) -> bool {
    velocities.fold(0.0, math::hypot) < 1e-6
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
/// A solve isn't begun when its work doesn't last for this many steps, about what an easy one takes.
const FEWEST_STEPS: u64 = 10;
/// Singular values up to this count as zero for rank and freedom, and the QR reads ones up to about twice it as zero too.
const SINGULAR: f64 = 1e-8;
/// Weight of moving a variable against changing a kept quantity.
const MOVE_WEIGHT: f64 = 1e-2;

/// The equations of the steps of a descent and the work each takes.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub structure: Structure,
    pub equations: Normal,
    /// The work of a new Jacobian and its normal equations.
    pub assembling: u64,
    /// The work of one step.
    pub stepping: u64,
}

impl Prepared {
    /// `None` when that or the first steps take more than `work`.
    pub fn new(sys: &System, free: &[usize], metric: &Metric, work: &Work) -> Option<Self> {
        let structure = Structure::new(sys, free, work)?;
        work.holds(structure.assemble_work().saturating_mul(FEWEST_STEPS))?;
        let equations = Normal::new(&structure, metric, FEWEST_STEPS, work)?;
        let assembling = equations.assemble_work(&structure);
        let stepping = equations.step_work(&structure);
        work.holds(FEWEST_STEPS.saturating_mul(assembling.saturating_add(stepping)))?;
        Some(Self {
            structure,
            equations,
            assembling,
            stepping,
        })
    }
}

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
        self.bounded(|sys, work| {
            let free = sys.free_slots();
            // Steps are damped in this metric, so with `kept` they change those quantities least.
            let metric = match kept {
                None => identity(free.len()),
                Some(kept) => sys.kept_metric(&free, kept, work)?,
            };
            sys.reach(|sys, target| {
                let (gap, _) = sys.descend(&free, target, &metric, MAX_ITERATIONS, work)?;
                Some(gap)
            })
        })
    }

    /// Solves with `solve`, which returns the largest residual left, `None` when it takes more than the work it gets.
    pub(crate) fn bounded(
        &mut self,
        solve: impl FnOnce(&mut Self, &Work) -> Option<f64>,
    ) -> SolveResult {
        let work = Work::new();
        let start = self.vars.clone();
        let residual = solve(self, &work);
        if residual.is_none() {
            self.vars = start;
        }
        SolveResult {
            status: match residual {
                Some(residual) if residual < TOLERANCE => SolveStatus::Converged,
                Some(_) => SolveStatus::Inconsistent,
                None => SolveStatus::TooLarge,
            },
            residual: residual.unwrap_or(f64::INFINITY),
            work: work.spent(),
        }
    }

    /// Solves with `descend`, which moves the free variables until the residuals reach a target and returns the largest gap left, and returns the largest residual left.
    pub(crate) fn reach(
        &mut self,
        descend: impl Fn(&mut Self, &DVector<f64>) -> Option<f64>,
    ) -> Option<f64> {
        if self.frozen.iter().all(|frozen| *frozen) || self.constraints.is_empty() {
            let residuals = self.residual_vector();
            return Some(residuals.iter().fold(0.0, |most, r| most.max(r.abs())));
        }
        let start = self.vars.clone();
        let none = DVector::zeros(self.residual_vector().len());
        let mut residual = descend(self, &none)?;
        let drags = self
            .constraints
            .iter()
            .any(|c| matches!(c, crate::Constraint::Drag { .. }));
        if residual >= TOLERANCE && !drags {
            let stalled = std::mem::replace(&mut self.vars, start);
            let initial = self.residual_vector();
            for stage in (0..STAGES).rev() {
                residual = descend(self, &(&initial * (f64::from(stage) / f64::from(STAGES))))?;
                if residual >= TOLERANCE {
                    break;
                }
            }
            if residual >= TOLERANCE {
                self.vars = stalled;
                residual = self.residual_vector().amax();
            }
        }
        Some(residual)
    }

    /// At most `iterations` damped least-squares steps until the residuals reach `target`, returning the largest gap left and the steps taken, `None` when they take more than `work`.
    pub(crate) fn descend(
        &mut self,
        free: &[usize],
        target: &DVector<f64>,
        metric: &Metric,
        iterations: usize,
        work: &Work,
    ) -> Option<(f64, usize)> {
        let mut residuals = self.residual_vector() - target;
        if iterations == 0 || residuals.amax() < TOLERANCE {
            return Some((residuals.amax(), 0));
        }
        let prepared = Prepared::new(self, free, metric, work)?;
        let Prepared {
            structure,
            equations,
            ..
        } = &prepared;
        let assemble = |sys: &mut Self, residuals: &DVector<f64>| {
            let jacobian = sys.sparse_jacobian(free, structure);
            equations.assemble(structure, &jacobian, residuals.as_slice())
        };
        work.spend(prepared.assembling)?;
        let (mut normal, mut gradient) = assemble(self, &residuals);
        let mut lambda = 1e-3;

        let mut taken = 0;
        while taken < iterations {
            if residuals.amax() < TOLERANCE {
                break;
            }
            taken += 1;
            work.spend(prepared.stepping)?;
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
                work.spend(prepared.assembling)?;
                (normal, gradient) = assemble(self, &residuals);
            } else {
                lambda *= 10.0;
                if lambda > 1e10 {
                    break;
                }
            }
        }
        Some((residuals.amax(), taken))
    }

    /// Reports degrees of freedom at the current variable values. Call after
    /// a converged solve. Drag constraints are ignored. `None` when that takes more work
    /// than a solve may.
    #[must_use]
    pub fn analyze(&self) -> Option<ConstraintState> {
        let sys = self.without_drags();
        let free = sys.free_slots();
        if free.is_empty() {
            return Some(ConstraintState::FullyConstrained);
        }
        if sys.constraints.is_empty() {
            return Some(ConstraintState::UnderConstrained { dof: free.len() });
        }
        let rows = sys.holding_rows(&free, &sys.places_read());
        let work = Work::new();
        let rank = Triangular::within(free.len(), &rows, SINGULAR, &work)?.rank();
        let dof = free.len() - rank;
        if dof > 0 {
            return Some(ConstraintState::UnderConstrained { dof });
        }
        let count = rows.len();
        let binding = sys.binding_rows(rows);
        let repeats = if binding.len() == count {
            count > rank
        } else {
            binding.len() > Triangular::within(free.len(), &binding, SINGULAR, &work)?.rank()
        };
        Some(if repeats {
            ConstraintState::Redundant
        } else {
            ConstraintState::FullyConstrained
        })
    }

    /// The rows of [`Self::holding_rows`] that must not repeat each other, see [`crate::Constraint::may_repeat`].
    pub(crate) fn binding_rows(&self, rows: Vec<Row>) -> Vec<Row> {
        let mut holding = Vec::new();
        let mut binding = Vec::with_capacity(rows.len());
        for c in &self.constraints {
            holding.clear();
            c.holding(self, &mut holding);
            let rows = holding.iter().filter(|holds| **holds).count();
            binding.resize(binding.len() + rows, !c.may_repeat());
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
        let sys = self.without_drags();
        let free = sys.free_slots();
        let mut column = vec![None; sys.vars.len()];
        for (at, &slot) in free.iter().enumerate() {
            column[slot] = Some(at);
        }
        let places = sys.places_read();
        let rows = sys.holding_rows(&free, &places);
        let moves = Triangular::motions(free.len(), &rows, SINGULAR);
        let points = (0..sys.point_defs().len())
            .map(|h| {
                let mut motions: BTreeMap<usize, (f64, f64)> = BTreeMap::new();
                for (at, (x, y)) in sys.point_slopes(PointHandle(h), &column, &places) {
                    for &(direction, share) in &moves[at] {
                        let motion = motions.entry(direction).or_default();
                        motion.0 = math::mul_add(share, x, motion.0);
                        motion.1 = math::mul_add(share, y, motion.1);
                    }
                }
                motions.into_iter().collect()
            })
            .collect();
        let mut scalars = Vec::with_capacity(sys.scalar_defs().len());
        for def in sys.scalar_defs() {
            scalars.push(match *def {
                ScalarDef::Var(slot) => {
                    column[slot].is_none_or(|at: usize| still(moves[at].iter().map(|(_, v)| *v)))
                }
                ScalarDef::Offset { base, .. } => scalars[base.0],
            });
        }
        Determination {
            points,
            scalars,
            directions: moves
                .iter()
                .flatten()
                .map(|(k, _)| k + 1)
                .max()
                .unwrap_or(0),
            free,
            moves,
        }
    }

    /// A copy moved by `mix` of each direction `determination` found, then solved again, `None` when it no longer solves.
    #[must_use]
    pub fn nudged(&self, determination: &Determination, mix: &[f64]) -> Option<Self> {
        let mut sys = self.without_drags();
        for (&slot, moves) in determination.free.iter().zip(&determination.moves) {
            sys.vars[slot] = moves.iter().fold(sys.vars[slot], |at, &(k, share)| {
                math::mul_add(share, mix[k], at)
            });
        }
        (sys.solve().status == SolveStatus::Converged).then_some(sys)
    }

    fn without_drags(&self) -> Self {
        let mut sys = self.clone();
        sys.constraints
            .retain(|c| !matches!(c, crate::Constraint::Drag { .. }));
        sys
    }

    /// Whether each equation holds something at the current values, see [`crate::Constraint::Touch`].
    pub(crate) fn holding(&self) -> Vec<bool> {
        let mut out = Vec::new();
        for c in &self.constraints {
            c.holding(self, &mut out);
        }
        out
    }

    /// The Jacobian rows of the equations that hold something at the current values.
    pub(crate) fn holding_rows(&self, free: &[usize], places: &Places) -> Vec<Row> {
        let holding = self.holding();
        let rows = self.jacobian_rows(free, places).into_iter().zip(holding);
        rows.filter_map(|(row, holds)| holds.then_some(row))
            .collect()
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
    pub(crate) fn kept_metric(
        &mut self,
        free: &[usize],
        kept: &[Kept],
        work: &Work,
    ) -> Option<Metric> {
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
            let evaluating = match k {
                Kept::Offset(a, b) => reading_work(self.reads_of(a) + self.reads_of(b)),
                Kept::Scalar(s) => reading_work(self.scalar_reads_of(s)),
            };
            work.spend(evaluating)?;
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
            work.spend(2 * read.len() as u64 * evaluating + product(read.len(), read.len()))?;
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
        Some(metric)
    }
}

/// The identity metric over `n` free variables.
pub fn identity(n: usize) -> Metric {
    (0..n).map(|c| (c, c, 1.0)).collect()
}
