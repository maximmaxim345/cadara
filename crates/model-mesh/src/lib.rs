#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]
#![allow(clippy::cast_possible_truncation)]

//! The mesh of a built model, its faces and edges named for picking, made without a UI crate.

pub mod mesh_cache;
pub mod names_around;
pub mod pick_index;
pub mod rich_mesh;
pub mod snap;
mod thread;
