//! The work of a solve, counted from its structure so every device stops at the same place.

use crate::system::System;
use std::cell::Cell;

/// The most multiplications one solve takes, about a minute on a laptop.
///
/// What replaying a saved change does depends on it (`docs/specs/saved-format.md` section 11).
pub const MAX_WORK: u64 = 10_000_000_000;

/// How many multiplications evaluating one point or scalar counts as.
const POINT_WORK: u64 = 8;

/// What is left of the multiplications a solve may take.
#[derive(Debug)]
pub struct Work(Cell<u64>);

impl Work {
    pub const fn new() -> Self {
        Self(Cell::new(MAX_WORK))
    }

    pub const fn unlimited() -> Self {
        Self(Cell::new(u64::MAX))
    }

    /// `None` when less than `amount` is left.
    pub fn holds(&self, amount: u64) -> Option<()> {
        (amount <= self.0.get()).then_some(())
    }

    pub const fn spent(&self) -> u64 {
        MAX_WORK - self.0.get()
    }

    /// Takes `amount` off, `None` when less is left.
    pub fn spend(&self, amount: u64) -> Option<()> {
        self.0.set(self.0.get().checked_sub(amount)?);
        Some(())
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
                let (points, scalars) = c.operands();
                let points = points.iter().map(|p| self.reads_of(*p));
                let scalars = scalars.iter().map(|s| self.scalar_reads_of(*s));
                points.chain(scalars).map(reading_work).sum()
            })
            .collect()
    }
}
