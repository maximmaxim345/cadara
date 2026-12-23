#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Tests of the app in a browser, run by `cargo make test-wasm`.
//!
//! The crate has no code of its own. Its tests live here since `wasm-pack test` builds every
//! test of a crate, and those of `cadara` run natively only.
