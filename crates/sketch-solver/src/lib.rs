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
//!
//! # Example
//!
//! ```
//! use sketch_solver::{Constraint, SolveStatus, System};
//!
//! let mut sys = System::new();
//! let p0 = sys.add_fixed_point(0.0, 0.0);
//! let p1 = sys.add_point(2.1, 0.1);
//! let p2 = sys.add_point(1.9, 0.9);
//! let p3 = sys.add_point(0.2, 1.0);
//! sys.constrain(Constraint::Horizontal(p0, p1));
//! sys.constrain(Constraint::Horizontal(p3, p2));
//! sys.constrain(Constraint::Vertical(p0, p3));
//! sys.constrain(Constraint::Vertical(p1, p2));
//! sys.constrain(Constraint::Distance(p0, p1, 2.0));
//! sys.constrain(Constraint::Distance(p0, p3, 1.0));
//! assert_eq!(sys.solve().status, SolveStatus::Converged);
//! let (x, y) = sys.point(p2);
//! assert!((x - 2.0).abs() < 1e-8 && (y - 1.0).abs() < 1e-8);
//! ```

mod constraint;
mod solve;
mod system;

pub use constraint::Constraint;
pub use solve::{ConstraintState, Determination, SolveResult, SolveStatus};
pub use system::{PointHandle, ScalarHandle, System};
