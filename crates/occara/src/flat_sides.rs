//! Flat faces put on planes.

use crate::error::logged;
use crate::shape::{listed, Shape, ShapeHistory};
use crate::{ffi, KernelError};
use std::fmt;

/// A solid with a plane under each of its flat faces and a line under each straight edge between two of them.
///
/// The kernel skins lofts with splines, also where a side is flat. On planes it builds fillets, shells and offsets
/// exactly, and other steps take a plane for flat.
pub struct FlatSides(cxx::UniquePtr<ffi::FlatSides>);

impl FlatSides {
    /// Swaps the flat faces of `solid`. Those that lie off their plane by more than the kernel's tolerance of 1e-7
    /// or fold back over themselves stay as they are, like all others.
    ///
    /// # Errors
    /// Returns [`FlatSidesError`] when the kernel fails on a face.
    pub fn of(solid: &Shape) -> Result<Self, FlatSidesError> {
        Ok(Self(
            ffi::FlatSides_of(&solid.0).map_err(KernelError::from)?,
        ))
    }

    /// The solid given where nothing is swapped.
    #[must_use]
    pub fn shape(&self) -> Shape {
        Shape(ffi::FlatSides_shape(&self.0))
    }

    /// Whether a face was swapped.
    #[must_use]
    pub fn any(&self) -> bool {
        ffi::FlatSides_any(&self.0)
    }
}

/// Error returned when the kernel cannot put the flat faces of a solid on planes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Failed to put the flat faces on planes: {0}")]
pub struct FlatSidesError(#[from] KernelError);

impl ShapeHistory for FlatSides {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        listed(ffi::FlatSides_modified(&self.0, &sub.0))
    }

    fn generated(&self, _sub: &Shape) -> Vec<Shape> {
        Vec::new()
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        logged(ffi::FlatSides_is_deleted(&self.0, &sub.0)).unwrap_or(false)
    }
}

impl fmt::Debug for FlatSides {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FlatSides").finish_non_exhaustive()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for FlatSides {}
