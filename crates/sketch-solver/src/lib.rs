#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! 2D geometric constraint solving for parametric sketches.
//!
//! A [`System`] holds point and scalar variables plus constraints between
//! them. Constraints provide residual functions only, derivatives come from
//! numeric differentiation inside the solver. The solver never runs inside
//! deterministic transaction replay, callers solve in the UI and persist the
//! resulting coordinates.

mod constraint;
mod system;

pub use constraint::Constraint;
pub use system::{PointHandle, ScalarHandle, System};
