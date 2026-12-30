// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../bounded_work.rs"]
mod bounded_work;
#[path = "../collinear.rs"]
mod collinear;
#[path = "../computed_points.rs"]
mod computed_points;
#[path = "../conflicts.rs"]
mod conflicts;
#[path = "../curves.rs"]
mod curves;
#[path = "../diagnostics.rs"]
mod diagnostics;
#[path = "../ellipses.rs"]
mod ellipses;
#[path = "../held.rs"]
mod held;
#[path = "../linear_algebra.rs"]
mod linear_algebra;
#[path = "../plan.rs"]
mod plan;
#[path = "../repeats.rs"]
mod repeats;
#[path = "../shared_curves.rs"]
mod shared_curves;
#[path = "../solving.rs"]
mod solving;
#[path = "../thread_safety.rs"]
mod thread_safety;
