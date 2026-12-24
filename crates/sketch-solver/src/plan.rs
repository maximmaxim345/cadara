//! Solving systems of one structure again and again, as a drag does on every pointer move.

use crate::constraint::Constraint;
use crate::jacobian::{Jacobian, Normal, Structure};
use crate::solve::{identity, SolveResult, MAX_ITERATIONS, TOLERANCE};
use crate::system::{PointDef, PointHandle, ScalarDef, ScalarHandle, System};
use nalgebra::DVector;
use std::mem::{discriminant, Discriminant};

/// What a constraint reads, whatever values it holds.
type Read = (
    Discriminant<Constraint>,
    Vec<PointHandle>,
    Vec<ScalarHandle>,
);

/// What the structure of a system depends on.
#[derive(Debug, Clone, PartialEq)]
struct Shape {
    points: Vec<PointDef>,
    /// The points and scalars each curve is worked out from.
    curves: Vec<(Vec<PointHandle>, Vec<ScalarHandle>)>,
    scalars: Vec<ScalarDef>,
    frozen: Vec<bool>,
    reads: Vec<Read>,
}

/// The structure of a system and its factorization order.
#[derive(Debug, Clone)]
struct Layout {
    shape: Shape,
    free: Vec<usize>,
    structure: Structure,
    equations: Normal,
}

/// Solves to the same bits as [`System::solve`], keeping the structure of the last system it solved.
#[derive(Debug, Clone, Default)]
pub struct Plan(Option<Box<Layout>>);

impl Shape {
    fn new(sys: &System) -> Self {
        Self {
            points: sys.point_defs().iter().map(PointDef::unseeded).collect(),
            curves: sys
                .curve_defs()
                .iter()
                .map(|curve| (curve.points.clone(), curve.scalars.clone()))
                .collect(),
            scalars: sys.scalar_defs().to_vec(),
            frozen: sys.frozen.clone(),
            reads: sys
                .constraints
                .iter()
                .map(|c| {
                    let (points, scalars) = c.operands();
                    (discriminant(c), points, scalars)
                })
                .collect(),
        }
    }
}

impl Layout {
    fn new(sys: &System, shape: Shape) -> Self {
        let free = sys.free_slots();
        let structure = Structure::new(sys, &free);
        let equations = Normal::new(&structure, &identity(free.len()));
        Self {
            shape,
            free,
            structure,
            equations,
        }
    }

    /// The steps damped by each of `lambdas`, `None` where the damped equations have no solution.
    fn steps<const LANES: usize>(
        &self,
        normal: &[f64],
        downhill: &[f64],
        lambdas: [f64; LANES],
    ) -> [Option<Vec<f64>>; LANES] {
        let damped = self.equations.damped(normal, lambdas);
        self.equations.symbolic.factor(damped).solve(downhill)
    }

    /// Descends like [`System::descend`] toward residuals `target`, returning the largest gap left.
    fn descend(&self, sys: &mut System, target: &DVector<f64>) -> f64 {
        let mut jacobian: Jacobian = self
            .structure
            .blocks
            .iter()
            .map(|b| vec![0.0; b.rows * b.columns.len()])
            .collect();
        let mut assemble = |sys: &mut System, residuals: &DVector<f64>| {
            sys.fill_jacobian(&self.free, &self.structure, &mut jacobian);
            let (normal, gradient) =
                self.equations
                    .assemble(&self.structure, &jacobian, residuals.as_slice());
            let downhill: Vec<f64> = gradient.iter().map(|g| -g).collect();
            (normal, downhill)
        };
        let mut residuals = sys.residual_vector() - target;
        let mut norm = residuals.norm();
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
            let step = match ahead.take() {
                Some(step) => step,
                None if creeping && !failed => {
                    let [step, next] = self.steps(&normal, &downhill, [lambda, lambda * 10.0]);
                    ahead = Some(next);
                    step
                }
                None => {
                    let [step] = self.steps(&normal, &downhill, [lambda]);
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
        residuals.amax()
    }
}

impl Plan {
    /// Solves `sys` like [`System::solve`].
    pub fn solve(&mut self, sys: &mut System) -> SolveResult {
        let shape = Shape::new(sys);
        let layout = match self.0.take() {
            Some(layout) if layout.shape == shape => layout,
            _ => Box::new(Layout::new(sys, shape)),
        };
        let result = sys.solve_by(|sys, target| layout.descend(sys, target));
        self.0 = Some(layout);
        result
    }
}
