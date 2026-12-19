//! The history semantics of `docs/specs/history-semantics.md`, on three in memory peers that
//! run a prototype of the new entry fields.

#[path = "../common/minimal_test_module.rs"]
mod minimal_test_module;
mod prototype;
mod support;

mod concurrency;
mod conflicts;
mod duplicate;
mod fixed_ids;
mod frozen;
mod legacy;
mod random;
mod user_state;
