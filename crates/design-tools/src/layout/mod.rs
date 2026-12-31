//! What laying out a sheet needs of a model: its size and how a view turns it.
//!
//! Paper coordinates are in millimeters, with the origin at the bottom left.
//! The rules of a sheet and its views are in [`drawing_module::tool`].

pub mod lines;
pub mod parts;
mod size;

pub use drawing_module::tool::place;
pub use lines::SheetLines;
pub use size::{extent, model_size, Sides};
