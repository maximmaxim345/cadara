//! Solving systems of one structure again and again, as a drag does on every pointer move.

use crate::constraint::Constraint;
use crate::jacobian::Jacobian;
use crate::solve::{identity, Prepared, SolveResult, MAX_ITERATIONS, TOLERANCE};
use crate::system::{PointDef, PointHandle, ScalarDef, ScalarHandle, System};
use crate::work::{Taken, Work};
use nalgebra::DVector;
use std::mem::{discriminant, Discriminant};

/// What a constraint reads into how many equations, whatever values it holds.
type Read = (
    Discriminant<Constraint>,
    Vec<PointHandle>,
    Vec<ScalarHandle>,
    usize,
);

/// What the structure of a system depends on.
#[derive(Debug, Clone, PartialEq)]
struct Shape {
    points: Vec<PointDef>,
    scalars: Vec<ScalarDef>,
    curves: Vec<(Vec<PointHandle>, Vec<ScalarHandle>)>,
    frozen: Vec<bool>,
    reads: Vec<Read>,
}

/// The structure of a system and its factorization order.
#[derive(Debug, Clone)]
struct Layout {
    shape: Shape,
    free: Vec<usize>,
    /// `None` when the system is too large to solve.
    prepared: Option<Prepared>,
    /// The work of preparing it.
    preparing: Taken,
}

/// Solves to the same bits as [`System::solve`], keeping the structure of the last system it solved.
#[derive(Debug, Clone, Default)]
pub struct Plan(Option<Box<Layout>>);

impl Shape {
    fn new(sys: &System) -> Self {
        Self {
            points: sys.point_defs().iter().map(|def| def.unseeded()).collect(),
            scalars: sys.scalar_defs().to_vec(),
            curves: sys
                .curve_operands()
                .map(|(points, scalars)| (points.to_vec(), scalars.to_vec()))
                .collect(),
            frozen: sys.frozen.clone(),
            reads: sys
                .constraints
                .iter()
                .map(|c| {
                    let (points, scalars, rows) = c.operands();
                    (discriminant(c), points, scalars, rows)
                })
                .collect(),
        }
    }
}

impl Layout {
    fn new(sys: &System, shape: Shape) -> Self {
        let free = sys.free_slots();
        let work = Work::new();
        let prepared = Prepared::new(sys, &free, &identity(free.len()), &work);
        Self {
            shape,
            free,
            prepared,
            preparing: work.taken(),
        }
    }

    /// The steps damped by each of `lambdas`, `None` where the damped equations have no solution.
    fn steps<const LANES: usize>(
        prepared: &Prepared,
        normal: &[f64],
        downhill: &[f64],
        lambdas: [f64; LANES],
    ) -> [Option<Vec<f64>>; LANES] {
        let damped = prepared.equations.damped(normal, lambdas);
        prepared.equations.symbolic.factor(damped).solve(downhill)
    }

    /// Descends like [`System::descend`] toward residuals `target`, returning the largest gap left, `None` when that takes more than `work`.
    fn descend(&self, sys: &mut System, target: &DVector<f64>, work: &Work) -> Option<f64> {
        let mut residuals = sys.residual_vector() - target;
        if residuals.amax() < TOLERANCE {
            return Some(residuals.amax());
        }
        let prepared = self.prepared.as_ref()?;
        work.repeat(self.preparing)?;
        let Prepared {
            structure,
            equations,
            ..
        } = prepared;
        let mut jacobian: Jacobian = structure
            .blocks
            .iter()
            .map(|b| vec![0.0; b.rows * b.columns.len()])
            .collect();
        let mut assemble = |sys: &mut System, residuals: &DVector<f64>| {
            sys.fill_jacobian(&self.free, structure, &mut jacobian);
            let (normal, gradient) = equations.assemble(structure, &jacobian, residuals.as_slice());
            let downhill: Vec<f64> = gradient.iter().map(|g| -g).collect();
            (normal, downhill)
        };
        let mut norm = residuals.norm();
        work.spend(prepared.assembling)?;
        let (mut normal, mut downhill) = assemble(sys, &residuals);
        let mut lambda = 1e-3;
        // A descent creeping along a curve fails at every lowered damping and succeeds at the one before, so both are solved for at once.
        let mut creeping = false;
        let mut failed = false;
        let mut ahead = None;
        for _ in 0..MAX_ITERATIONS {
            if residuals.amax() < TOLERANCE {
                break;
            }
            work.spend(prepared.stepping)?;
            let step = match ahead.take() {
                Some(step) => step,
                None if creeping && !failed => {
                    let [step, next] =
                        Self::steps(prepared, &normal, &downhill, [lambda, lambda * 10.0]);
                    ahead = Some(next);
                    step
                }
                None => {
                    let [step] = Self::steps(prepared, &normal, &downhill, [lambda]);
                    step
                }
            };
            let improved = step.and_then(|step| {
                let saved: Vec<f64> = self.free.iter().map(|&slot| sys.vars[slot]).collect();
                for (step, &slot) in step.iter().zip(&self.free) {
                    sys.vars[slot] += step;
                }
                let trial = sys.residual_vector() - target;
                let gap = trial.norm();
                if gap < norm {
                    norm = gap;
                    return Some(trial);
                }
                for (saved, &slot) in saved.iter().zip(&self.free) {
                    sys.vars[slot] = *saved;
                }
                None
            });
            if let Some(trial) = improved {
                residuals = trial;
                lambda = (lambda / 10.0).max(1e-12);
                work.spend(prepared.assembling)?;
                (normal, downhill) = assemble(sys, &residuals);
                creeping = failed;
                failed = false;
                ahead = None;
            } else {
                lambda *= 10.0;
                failed = true;
                if lambda > 1e10 {
                    break;
                }
            }
        }
        Some(residuals.amax())
    }
}

impl Plan {
    /// Solves `sys` like [`System::solve`], though the work of one too large may count less.
    pub fn solve(&mut self, sys: &mut System) -> SolveResult {
        let shape = Shape::new(sys);
        let layout = match self.0.take() {
            Some(layout) if layout.shape == shape => layout,
            _ => Box::new(Layout::new(sys, shape)),
        };
        let result =
            sys.bounded(|sys, work| sys.reach(|sys, target| layout.descend(sys, target, work)));
        self.0 = Some(layout);
        result
    }
}
