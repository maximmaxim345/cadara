#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Screenshots of the debug driver (`shot PATH` in `docs/debug-driver.md`):
//! reading them as raw files or PNG files, writing them as PNG files that record the
//! scale and renderer they were taken with, comparing two shots pixel by
//! pixel, comparing a set of shots with one or two base runs, and running a
//! driver script that takes a set.
//!
//! ```
//! use shots::{compare, Shot};
//!
//! let shot = |rgba: [u8; 8]| Shot { width: 2, height: 1, rgba: rgba.to_vec(), info: Default::default() };
//! let base = shot([0, 0, 0, 255, 9, 9, 9, 255]);
//! let tip = shot([0, 0, 0, 255, 9, 11, 9, 255]);
//! let difference = compare(&base, &tip, 0).unwrap();
//! assert_eq!((difference.differing, difference.largest), (1, 2));
//! assert!(compare(&base, &tip, 2).unwrap().matches());
//! ```

mod compare;
pub mod script;
mod sets;
mod shot;

pub use compare::{compare, CompareError, Difference};
pub use sets::{compare_sets, Outcome, Row, SetError, SetReport, Verdict};
pub use shot::{Info, ReadError, Shot, WriteError};
