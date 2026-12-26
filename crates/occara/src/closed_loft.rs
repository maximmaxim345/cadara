//! Lofts whose last section meets the first.

use crate::error::logged;
use crate::shape::{to_shapes, LoftError, Shape, Wire};
use crate::{ffi, KernelError};
use std::fmt;

/// A ring through closed flat sections, smooth all the way around.
pub struct ClosedLoft(cxx::UniquePtr<ffi::ClosedLoft>);

impl ClosedLoft {
    /// Skins `sections` in order and on from the last one to the first, which takes three or more.
    ///
    /// # Errors
    /// Returns [`LoftError`] when the kernel cannot skin a ring through the sections.
    pub fn through(sections: &[&Wire]) -> Result<Self, LoftError> {
        let mut list = ffi::ShapeList_new();
        for wire in sections {
            ffi::ShapeList_push_wire(list.pin_mut(), &wire.0);
        }
        let loft = ffi::ClosedLoft_through(&list).map_err(KernelError::from)?;
        Ok(Self(loft))
    }

    #[must_use]
    pub fn shape(&self) -> Shape {
        Shape(ffi::ClosedLoft_shape(&self.0))
    }

    /// Faces of the ring that run through `section_sub`, an edge of a section.
    #[must_use]
    pub fn generated(&self, section_sub: &Shape) -> Vec<Shape> {
        logged(ffi::ClosedLoft_generated(&self.0, &section_sub.0))
            .map_or_else(Vec::new, |list| to_shapes(&list))
    }
}

impl fmt::Debug for ClosedLoft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClosedLoft").finish_non_exhaustive()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for ClosedLoft {}
