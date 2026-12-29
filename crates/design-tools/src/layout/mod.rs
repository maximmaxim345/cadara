//! Drawing layout shared by the workspace and command planners.
//! Paper coordinates are in millimeters, with the origin at the bottom left.

pub mod lines;
pub mod place;
mod sheet;
mod start;

pub use lines::SheetLines;
pub use place::note_place;
pub use sheet::SheetChoice;
pub use start::{extent, first_sheet, middle, model_size, NoShape, Sides, SCALES};
