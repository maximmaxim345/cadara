//! The directions a solved system can still move in, taken away one constraint at a time.

use crate::math::hypot;
use crate::rank::{Row, Triangular};
use crate::solve::SINGULAR;
use crate::system::PointDef;
use crate::{mul_add, Constraint, PointHandle, ScalarHandle, System};
use std::collections::HashSet;

/// How many times the number of variables the square of the number of taken directions may reach before they are worked out again.
const READ_AGAIN: usize = 8;
/// The directions are kept until all are taken once the square of their number is within this many times the number of variables.
const FEW: usize = 32;

/// What is left of a variable from which on it is worked out in full.
const LITTLE: f64 = 1e-3;
/// Shares up to this are rounding.
const NOTHING: f64 = 1e-12;

/// The freedom constraints added to a [`System`] have not taken yet.
///
/// Judging a constraint costs a fraction of solving with it added, so many can be tried in turn.
#[derive(Debug, Clone)]
pub struct Remaining {
    sys: System,
    /// The place of each variable slot among the free ones.
    column: Vec<Option<usize>>,
    /// The derivatives of every equation held, also of those taken, over the free variables.
    rows: Vec<Row>,
    /// How far each free variable moves along the directions of [`Triangular::motions`].
    motions: Vec<Row>,
    /// The directions taken since `motions`, orthonormal over its directions.
    taken: Vec<Row>,
    /// How much of each free variable is left, the length of its motion without what `taken` holds.
    free: Vec<f64>,
    /// One more than the highest direction of `motions`.
    width: usize,
    /// How many directions `motions` moves along.
    directions: usize,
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
        let mut remaining = Remaining {
            repeats: rows.len() > factor.rank(),
            sys,
            column,
            rows,
            motions: vec![Vec::new(); free.len()],
            taken: Vec::new(),
            free: Vec::new(),
            width: 0,
            directions: 0,
        };
        remaining.read();
        remaining
    }

    /// Removes the constraints added as the `index`th and later.
    pub fn split_constraints(&mut self, index: usize) -> Vec<Constraint> {
        self.constraints.split_off(index)
    }
}

impl Remaining {
    /// How many directions are left.
    #[must_use]
    pub const fn directions(&self) -> usize {
        self.directions - self.taken.len()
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
        self.column[slot].map_or(0.0, |c| self.free[c])
    }

    /// How independent `constraints` are of each other and of what is held already.
    ///
    /// From 0, when an equation of theirs follows from the rest, to 1, when each takes a direction nothing else touches.
    #[must_use]
    pub fn independence(&self, constraints: &[Constraint]) -> f64 {
        let mut taken: Vec<Row> = Vec::new();
        let mut least = 1.0_f64;
        for row in self.rows(constraints) {
            let along = self.along(&row, &taken);
            let left = norm(&along);
            least = least.min(left);
            if left <= SINGULAR {
                return 0.0;
            }
            taken.push(unit(&along, left));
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
            let along = self.along(&row, &[]);
            let length = norm(&along);
            if length > 0.0 {
                self.taken.push(unit(&along, length));
                self.lose(&along, length);
            }
            self.rows.push(row);
        }
        // Reading again costs as much as going through this many taken directions for every constraint judged between, and more once few directions are left.
        let columns = self.motions.len();
        if self.taken.len().pow(2) > READ_AGAIN * columns && self.directions.pow(2) > FEW * columns
        {
            self.read();
        }
    }

    /// Takes the direction `along`, of `length`, off what is left of each variable. It is the last of `taken`.
    fn lose(&mut self, along: &[f64], length: f64) {
        for c in 0..self.free.len() {
            let share = dot(&self.motions[c], along) / length;
            if share.abs() < NOTHING {
                continue;
            }
            let left = mul_add(-share, share, self.free[c] * self.free[c]);
            // The rounding of a difference shows once little is left.
            self.free[c] = if left > LITTLE * LITTLE {
                left.sqrt()
            } else {
                norm(&self.along(&[(c, 1.0)], &[]))
            };
        }
    }

    /// Works out the directions the rows leave.
    fn read(&mut self) {
        self.motions = Triangular::motions(self.motions.len(), &self.rows, SINGULAR);
        let along: HashSet<usize> = self.motions.iter().flatten().map(|m| m.0).collect();
        self.directions = along.len();
        self.taken.clear();
        self.free = self
            .motions
            .iter()
            .map(|m| {
                m.iter()
                    .fold(0.0, |sum, (_, v)| mul_add(*v, *v, sum))
                    .sqrt()
            })
            .collect();
        self.width = along.iter().max().map_or(0, |k| k + 1);
    }

    /// The derivatives of the equations of `constraints` over the free variables, each scaled to length 1.
    fn rows(&self, constraints: &[Constraint]) -> Vec<Row> {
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

    /// A row of derivatives over the directions left once the orthonormal `also` are taken too.
    fn along(&self, row: &[(usize, f64)], also: &[Row]) -> Vec<f64> {
        let mut along = vec![0.0; self.width];
        for &(column, d) in row {
            add_to(&mut along, d, &self.motions[column]);
        }
        for unit in self.taken.iter().chain(also) {
            let share = dot(unit, &along);
            if share != 0.0 {
                add_to(&mut along, -share, unit);
            }
        }
        along
    }
}

/// `along` over its `length`.
fn unit(along: &[f64], length: f64) -> Row {
    let entries = along.iter().enumerate().filter(|(_, a)| **a != 0.0);
    entries.map(|(k, a)| (k, a / length)).collect()
}

fn add_to(sum: &mut [f64], share: f64, row: &[(usize, f64)]) {
    for &(k, v) in row {
        sum[k] = mul_add(share, v, sum[k]);
    }
}

fn dot(row: &[(usize, f64)], along: &[f64]) -> f64 {
    row.iter()
        .fold(0.0, |sum, &(k, v)| mul_add(v, along[k], sum))
}

fn norm(along: &[f64]) -> f64 {
    along.iter().fold(0.0, |sum, a| mul_add(*a, *a, sum)).sqrt()
}
