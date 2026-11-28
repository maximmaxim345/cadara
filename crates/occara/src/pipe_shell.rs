//! Sweeps and lofts along a spine with twist, taper, a fixed orientation or a guide.

use crate::ffi;
use crate::shape::{to_shapes, Face, Shape, Wire};
use std::fmt;

/// How the profile keeps its orientation along the spine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    /// Turns with the spine, staying perpendicular to it.
    Perpendicular,
    /// Keeps the orientation it was drawn in.
    Parallel,
}

/// Error building a [`PipeShell`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PipeShellError {
    #[error("The kernel could not sweep the profile along the path.")]
    Failed,
    #[error("The taper shrinks the profile to nothing before the path ends.")]
    TaperVanishes,
    #[error("Twist and taper need a path with two ends.")]
    ClosedSpine,
}

/// A sweep or loft along a spine, with the faces each profile edge swept.
pub struct PipeShell(cxx::UniquePtr<ffi::PipeShell>);

impl PipeShell {
    /// Sweeps `profile` along `spine`. `twist` (radians) turns the profile
    /// about the spine from its start to its end and needs
    /// [`Orientation::Perpendicular`]. `taper` (radians) grows the profile so
    /// its point farthest from the spine runs out at that angle.
    #[must_use]
    pub fn sweep(
        profile: &Face,
        spine: &Wire,
        orientation: Orientation,
        twist: f64,
        taper: f64,
    ) -> Self {
        Self(ffi::Face_pipe_shell(
            &profile.0,
            &spine.0,
            orientation == Orientation::Parallel,
            twist,
            taper,
        ))
    }

    /// Sweeps `profile` along `spine`, turned to face `guide`, and scaled by
    /// the guide's distance from the spine when `scale` is set.
    #[must_use]
    pub fn guided(profile: &Face, spine: &Wire, guide: &Wire, scale: bool) -> Self {
        Self(ffi::Face_guided_pipe_shell(
            &profile.0, &spine.0, &guide.0, scale,
        ))
    }

    /// Skins the closed `sections`, in order, along `spine`.
    #[must_use]
    pub fn loft(sections: &[&Wire], spine: &Wire) -> Self {
        let mut list = ffi::ShapeList_new();
        for section in sections {
            ffi::ShapeList_push_wire(list.pin_mut(), &section.0);
        }
        Self(ffi::PipeShell_loft(&list, &spine.0))
    }

    /// # Errors
    /// Returns [`PipeShellError`] when the kernel built no solid.
    pub fn shape(&self) -> Result<Shape, PipeShellError> {
        match ffi::PipeShell_status(&self.0) {
            0 => Ok(Shape(ffi::PipeShell_shape(&self.0))),
            2 => Err(PipeShellError::TaperVanishes),
            3 => Err(PipeShellError::ClosedSpine),
            _ => Err(PipeShellError::Failed),
        }
    }

    /// Faces of the result swept from `profile_sub`, an edge of a profile or section.
    #[must_use]
    pub fn generated(&self, profile_sub: &Shape) -> Vec<Shape> {
        to_shapes(&ffi::PipeShell_generated(&self.0, &profile_sub.0))
    }

    /// Cap face on the first section. `None` when the build failed.
    #[must_use]
    pub fn first_shape(&self) -> Option<Shape> {
        let shape = Shape(ffi::PipeShell_first_shape(&self.0));
        (!shape.is_null()).then_some(shape)
    }

    /// Cap face on the last section. `None` when the build failed.
    #[must_use]
    pub fn last_shape(&self) -> Option<Shape> {
        let shape = Shape(ffi::PipeShell_last_shape(&self.0));
        (!shape.is_null()).then_some(shape)
    }
}

impl fmt::Debug for PipeShell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PipeShell").finish_non_exhaustive()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
// Not `Sync`: the history queries fill the OCCT algorithm's result lists.
unsafe impl Send for PipeShell {}
