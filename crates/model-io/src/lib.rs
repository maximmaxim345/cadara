#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]
#![allow(clippy::cast_possible_truncation)]

//! STL, 3MF and OBJ files of built solids, DXF files of flat faces, sketches and views, PDF
//! and DXF files of the sheets of a drawing, the quantities Measure shows, STEP files imported as
//! documents and the child process that reads them, made without a UI crate.

pub mod balloons;
pub mod dimension;
pub mod dxf;
pub mod flat;
pub mod font;
pub mod interlock;
pub mod measure;
pub mod mesh_export;
pub mod page;
pub mod parts_table;
pub mod path2;
pub mod print;
mod reach;
pub mod sheet;
pub mod slices;
pub mod step_import;
#[cfg(not(target_arch = "wasm32"))]
pub mod step_reader;
pub mod together;
pub mod view;
