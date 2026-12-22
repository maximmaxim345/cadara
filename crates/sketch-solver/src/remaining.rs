//! The directions a solved system can still move in, taken away one constraint at a time.

use crate::math::hypot;
use crate::rank::Triangular;
use crate::solve::SINGULAR;
use crate::system::PointDef;
use crate::{mul_add, Constraint, PointHandle, ScalarHandle, System};

/// The freedom constraints added to a [`System`] have not taken yet.
///
/// Judging a constraint costs a fraction of solving with it added, so many can be tried in turn.
#[derive(Debug, Clone)]
pub struct Remaining {
    sys: System,
    /// The place of each variable slot among the free ones.
    column: Vec<Option<usize>>,
    /// How far each free variable moves along each of an orthonormal basis of the directions left.
    motions: Vec<Vec<f64>>,
    repeats: bool,
}

impl System {
    /// The freedom the constraints leave at the current values, ignoring drags.
    #[must_use]
    pub fn remaining(&self) -> Remaining {
        let sys = self.without_drags();
        let free = sys.free_slots();
        let mut column = vec![None; sys.vars.len()];
        for (at, &slot) in free.iter().enumerate() {
            column[slot] = Some(at);
        }
        let rows = sys.jacobian_rows(&free);
        let factor = Triangular::new(free.len(), &rows, SINGULAR);
        let basis = factor.null_space();
        let motions = (0..free.len())
            .map(|c| basis.iter().map(|direction| direction[c]).collect())
            .collect();
        Remaining {
            repeats: rows.len() > factor.rank(),
            sys,
            column,
            motions,
        }
    }

    /// Removes the constraints added as the `index`th and later.
    pub fn split_constraints(&mut self, index: usize) -> Vec<Constraint> {
        self.constraints.split_off(index)
    }
}

impl Remaining {
    /// How many directions are left.
    #[must_use]
    pub fn directions(&self) -> usize {
        self.motions.first().map_or(0, Vec::len)
    }

    /// Whether some of the system's own constraints follow from the others.
    #[must_use]
    pub const fn repeats(&self) -> bool {
        self.repeats
    }

    /// How far the values are from meeting `constraints`.
    #[must_use]
    pub fn gap(&self, constraints: &[Constraint]) -> f64 {
        let mut residuals = Vec::new();
        for c in constraints {
            c.residuals(&self.sys, &mut residuals);
        }
        residuals.iter().fold(0.0, |gap, r| r.abs().max(gap))
    }

    /// How much of the point's x and y is still free, each from 0 for held to 1, and 0 for computed points.
    #[must_use]
    pub fn point(&self, h: PointHandle) -> (f64, f64) {
        match self.sys.point_defs()[h.0] {
            PointDef::Var(slot) => (self.slot(slot), self.slot(slot + 1)),
            _ => (0.0, 0.0),
        }
    }

    /// How much of the scalar is still free, from 0 for held to 1.
    #[must_use]
    pub fn scalar(&self, h: ScalarHandle) -> f64 {
        self.slot(self.sys.scalar_slot(h))
    }

    fn slot(&self, slot: usize) -> f64 {
        self.column[slot].map_or(0.0, |c| norm(&self.motions[c]))
    }

    /// How independent `constraints` are of each other and of what is held already.
    ///
    /// From 0, when an equation of theirs follows from the rest, to 1, when each takes a direction nothing else touches.
    #[must_use]
    pub fn independence(&self, constraints: &[Constraint]) -> f64 {
        let mut taken: Vec<Vec<f64>> = Vec::new();
        let mut least = 1.0_f64;
        for row in self.rows(constraints) {
            let mut along = self.along(&row);
            for unit in &taken {
                let share = dot(&along, unit);
                for (a, u) in along.iter_mut().zip(unit) {
                    *a = mul_add(-share, *u, *a);
                }
            }
            let left = norm(&along);
            least = least.min(left);
            if left <= SINGULAR {
                return 0.0;
            }
            for a in &mut along {
                *a /= left;
            }
            taken.push(along);
        }
        if taken.is_empty() {
            0.0
        } else {
            least
        }
    }

    /// Takes the directions `constraints` hold away. Each equation needs some [`Self::independence`].
    pub fn take(&mut self, constraints: &[Constraint]) {
        for row in self.rows(constraints) {
            let along = self.along(&row);
            self.drop_direction(&along);
        }
    }

    /// The derivatives of the equations of `constraints` over the free variables, each scaled to length 1.
    fn rows(&self, constraints: &[Constraint]) -> Vec<Vec<(usize, f64)>> {
        let mut rows = self.sys.slopes(constraints, &self.column);
        for row in &mut rows {
            let length = row.iter().fold(0.0, |l, (_, d)| hypot(l, *d));
            // What always holds, like the angle between two sides of a regular polygon, leaves rounding alone.
            let scale = if length > SINGULAR {
                length.recip()
            } else {
                0.0
            };
            for (_, d) in row {
                *d *= scale;
            }
        }
        rows
    }

    /// A row of derivatives over the directions left.
    fn along(&self, row: &[(usize, f64)]) -> Vec<f64> {
        let mut along = vec![0.0; self.directions()];
        for &(column, d) in row {
            for (a, m) in along.iter_mut().zip(&self.motions[column]) {
                *a = mul_add(d, *m, *a);
            }
        }
        along
    }

    /// Turns the basis so that `along` lies on one direction alone, by a Householder reflection, and drops that one.
    fn drop_direction(&mut self, along: &[f64]) {
        let length = norm(along);
        let Some((pivot, lead)) = along
            .iter()
            .copied()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.abs().total_cmp(&b.abs()))
            .filter(|_| length > 0.0)
        else {
            return;
        };
        let mut mirror: Vec<(usize, f64)> = along
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, a)| *a != 0.0)
            .collect();
        for (at, a) in &mut mirror {
            if *at == pivot {
                *a = lead + length.copysign(lead);
            }
        }
        // Half the squared length of the mirror vector.
        let half = length * (length + lead.abs());
        for motions in &mut self.motions {
            let share = mirror
                .iter()
                .fold(0.0, |sum, &(at, a)| mul_add(a, motions[at], sum))
                / half;
            if share != 0.0 {
                for &(at, a) in &mirror {
                    motions[at] = mul_add(-share, a, motions[at]);
                }
            }
            motions.swap_remove(pivot);
        }
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter()
        .zip(b)
        .fold(0.0, |sum, (x, y)| mul_add(*x, *y, sum))
}

fn norm(a: &[f64]) -> f64 {
    dot(a, a).sqrt()
}
