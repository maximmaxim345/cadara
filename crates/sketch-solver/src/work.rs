//! The work of a solve, counted from its structure so every device stops at the same place.

use crate::system::System;
use std::cell::Cell;

/// The most multiplications one solve takes, about a minute on a laptop.
///
/// What replaying a saved change does depends on it (`docs/specs/saved-format.md` section 11).
pub const MAX_WORK: u64 = 10_000_000_000;

/// How many multiplications evaluating one point or scalar counts as.
const POINT_WORK: u64 = 8;

/// How many multiplications finding a place on a curve counts as, about what a search on a spline of a few pieces takes.
const CURVE_WORK: u64 = 2_000;

/// Counts the multiplications a solve takes and stops it at the most it may.
#[derive(Debug)]
pub struct Work {
    most: u64,
    spent: Cell<u64>,
    reached: Cell<u64>,
}

/// What a part of a solve took, to count it again without doing it again.
#[derive(Debug, Clone, Copy)]
pub struct Taken {
    spent: u64,
    /// The least a [`Work`] has to allow for the part not to stop.
    reached: u64,
}

impl Work {
    pub const fn new() -> Self {
        Self::up_to(MAX_WORK)
    }

    pub const fn unlimited() -> Self {
        Self::up_to(u64::MAX)
    }

    const fn up_to(most: u64) -> Self {
        Self {
            most,
            spent: Cell::new(0),
            reached: Cell::new(0),
        }
    }

    /// `None` when less than `amount` is left.
    pub fn holds(&self, amount: u64) -> Option<()> {
        let reach = self.spent.get().saturating_add(amount);
        self.reached.set(self.reached.get().max(reach));
        (reach <= self.most).then_some(())
    }

    pub const fn spent(&self) -> u64 {
        self.spent.get()
    }

    /// Takes `amount` off, `None` when less is left.
    pub fn spend(&self, amount: u64) -> Option<()> {
        self.holds(amount)?;
        self.spent.set(self.spent.get().saturating_add(amount));
        Some(())
    }

    /// What was taken so far.
    pub const fn taken(&self) -> Taken {
        Taken {
            spent: self.spent.get(),
            reached: self.reached.get(),
        }
    }

    /// Takes what `part` took, `None` where doing it again would stop.
    pub fn repeat(&self, part: Taken) -> Option<()> {
        self.holds(part.reached)?;
        self.spend(part.spent)
    }
}

/// `a` times `b` as work.
pub const fn product(a: usize, b: usize) -> u64 {
    (a as u64).saturating_mul(b as u64)
}

/// The work of evaluating points or scalars that read `reads` of them together.
pub fn reading_work(reads: u32) -> u64 {
    POINT_WORK * u64::from(reads)
}

impl System {
    /// The work of evaluating the residuals of each constraint.
    pub(crate) fn residual_work(&self) -> Vec<u64> {
        self.constraints
            .iter()
            .map(|c| {
                let (points, scalars, _) = c.operands();
                let curves = points.iter().filter(|p| self.is_on_curve(**p)).count();
                let points = points.iter().map(|p| self.reads_of(*p));
                let scalars = scalars.iter().map(|s| self.scalar_reads_of(*s));
                let reading: u64 = points.chain(scalars).map(reading_work).sum();
                reading + CURVE_WORK * curves as u64
            })
            .collect()
    }
}
