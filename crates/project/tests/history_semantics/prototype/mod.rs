//! A prototype of the rules in `docs/specs/history-semantics.md`, written for these tests only.
//! It changes no type and no code path of the crate: the entries live here, and `legacy` reads
//! a log of the real crate to check that entries without the new fields replay as today.

pub mod entry;
pub mod legacy;
pub mod log;
pub mod mirror;
pub mod peer;
pub mod review;

pub use entry::{Entry, Key, Op, Payload, Value, MAIN};
pub use peer::{send, sync_all, Choice, Peer, Stale};
