#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Tests that saved projects replay to the same data natively and on the web.
//!
//! The crate has no code of its own. Its tests live here so that every test
//! binary links on `wasm32-unknown-unknown`, which `wasm-pack test` builds all of.
