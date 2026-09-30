//! Variables of a constraint system and their handles.

use crate::constraint::Constraint;

/// Handle to a 2D point variable pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PointHandle(pub(crate) usize);

/// Handle to a scalar variable (radius, angle).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScalarHandle(pub(crate) usize);

/// A 2D constraint system: variables plus constraints between them.
#[derive(Debug, Clone, Default)]
pub struct System {
    /// Flat variable vector, points occupy two consecutive slots.
    pub(crate) vars: Vec<f64>,
    /// Var indices that must not move (fixed points, driven scalars).
    pub(crate) frozen: Vec<bool>,
    /// First var slot of each point handle.
    point_slots: Vec<usize>,
    /// Var slot of each scalar handle.
    scalar_slots: Vec<usize>,
    pub(crate) constraints: Vec<Constraint>,
}

impl System {
    /// Creates an empty system.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a free 2D point variable.
    pub fn add_point(&mut self, x: f64, y: f64) -> PointHandle {
        self.push_point(x, y, false)
    }

    /// Adds an anchored 2D point excluded from solving.
    pub fn add_fixed_point(&mut self, x: f64, y: f64) -> PointHandle {
        self.push_point(x, y, true)
    }

    /// Adds a free scalar variable.
    pub fn add_scalar(&mut self, value: f64) -> ScalarHandle {
        self.push_scalar(value, false)
    }

    /// Adds an anchored scalar excluded from solving.
    pub fn add_fixed_scalar(&mut self, value: f64) -> ScalarHandle {
        self.push_scalar(value, true)
    }

    fn push_scalar(&mut self, value: f64, fixed: bool) -> ScalarHandle {
        self.scalar_slots.push(self.vars.len());
        self.vars.push(value);
        self.frozen.push(fixed);
        ScalarHandle(self.scalar_slots.len() - 1)
    }

    /// Adds a constraint between existing variables.
    pub fn constrain(&mut self, c: Constraint) {
        self.constraints.push(c);
    }

    /// Current coordinates of a point.
    #[must_use]
    pub fn point(&self, h: PointHandle) -> (f64, f64) {
        let slot = self.point_slots[h.0];
        (self.vars[slot], self.vars[slot + 1])
    }

    /// Current value of a scalar.
    #[must_use]
    pub fn scalar(&self, h: ScalarHandle) -> f64 {
        self.vars[self.scalar_slots[h.0]]
    }

    pub(crate) fn point_slots(&self) -> &[usize] {
        &self.point_slots
    }

    pub(crate) fn scalar_slots(&self) -> &[usize] {
        &self.scalar_slots
    }

    fn push_point(&mut self, x: f64, y: f64, fixed: bool) -> PointHandle {
        self.point_slots.push(self.vars.len());
        self.vars.extend([x, y]);
        self.frozen.extend([fixed, fixed]);
        PointHandle(self.point_slots.len() - 1)
    }
}
