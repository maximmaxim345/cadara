//! Topological naming: persistent references to subshapes of the built model.
//!
//! Every feature is a topology transformer: it consumes named topology and
//! emits new topology whose names record *why they exist* and which earlier
//! named topology caused them to exist. That creates a semantic name graph:
//! an edge on a chamfer can point to the chamfer step, the chamfered edge,
//! and the adjacent named face, and that chamfered edge may itself point back
//! through an extrude to a sketch-region boundary fragment. After every
//! kernel operation the registry remaps semantic names to live B-Rep
//! subshapes using kernel history (`modified`, `generated`, `is_deleted`).
//! One semantic name may resolve to several live fragments after a cut or
//! split; user references carry a selector, adjacency, and a geometric
//! fingerprint to choose one fragment or intentionally target all fragments.

pub mod name;
pub mod registry;
