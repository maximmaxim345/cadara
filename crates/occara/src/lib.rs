#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]
// We can not implement Send on the underlying cxx managed raw pointer, therefore this
// lint is not applicable here.
#![allow(clippy::non_send_fields_in_send_ty)]

pub mod closed_loft;
pub mod draft;
mod error;
mod ffi;
pub mod flat_sides;

pub use error::KernelError;
pub mod geom;
pub mod hidden_lines;
mod make_bottle;
pub mod matching;
pub mod pipe_shell;
pub mod shape;
pub mod step;
pub mod tangent_loft;

#[doc(hidden)]
pub mod internal {
    // This function is specifically for integration testing and benchmarking.
    // It builds a bottle directly using OpenCASCADE's C++ API, to compare with the Rust implementation.
    #[doc(hidden)]
    #[must_use]
    pub fn make_bottle_cpp(width: f64, height: f64, thickness: f64) -> crate::shape::Shape {
        crate::shape::Shape(
            crate::ffi::MakeBottle_wrapper(width, height, thickness)
                .expect("the bottle builds for the sizes the tests use"),
        )
    }

    // Rust implementation of [`make_bottle_cpp`].
    #[doc(hidden)]
    pub use crate::make_bottle::make_bottle_rust;
}
