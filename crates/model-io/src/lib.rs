#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]
#![allow(clippy::cast_possible_truncation)]

//! STL and 3MF files of built solids and the quantities Measure shows, made without a UI crate.

pub mod measure;
pub mod mesh_export;
