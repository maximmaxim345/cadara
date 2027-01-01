//! Sweeps and lofts along a spine with twist, taper, a fixed orientation or a guide.

use crate::error::logged;
use crate::geom::{Axis, Direction};
use crate::shape::{to_shapes, Face, LoftSection, Shape, Wire};
use crate::{ffi, KernelError};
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PipeShellError {
    #[error("The kernel could not sweep the profile along the path.")]
    Failed,
    #[error(transparent)]
    Kernel(#[from] KernelError),
    #[error("The taper shrinks the profile to nothing before the path ends.")]
    TaperVanishes,
    #[error("Twist and taper need a path with two ends.")]
    ClosedSpine,
}

/// How a guide scales a profile by its distance from the spine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideScale {
    Off,
    /// Relative to the distance where the spine starts, so the profile changes its own size when it lies at the other end.
    FromSpineStart,
    /// Relative to the distance at the end of the spine nearest to the profile, which keeps its own size there.
    FromProfile,
}

/// A sweep or loft along a spine, with the faces each profile edge swept.
pub struct PipeShell(Result<cxx::UniquePtr<ffi::PipeShell>, KernelError>);

impl PipeShell {
    /// Sweeps `profile` along `spine`, turned `twist` radians unless parallel, grown at `taper`.
    #[must_use]
    pub fn sweep(
        profile: &Face,
        spine: &Wire,
        orientation: Orientation,
        twist: f64,
        taper: f64,
    ) -> Self {
        Self(
            ffi::Face_pipe_shell(
                &profile.0,
                &spine.0,
                orientation == Orientation::Parallel,
                twist,
                taper,
            )
            .map_err(KernelError::from),
        )
    }

    /// Sweeps `profile` along `spine`, turned to face `guide` and scaled by it as `scale` says.
    #[must_use]
    pub fn guided(profile: &Face, spine: &Wire, guide: &Wire, scale: GuideScale) -> Self {
        Self(
            ffi::Face_guided_pipe_shell(
                &profile.0,
                &spine.0,
                &guide.0,
                scale != GuideScale::Off,
                scale == GuideScale::FromProfile,
            )
            .map_err(KernelError::from),
        )
    }

    /// Sweeps `profile` along a right handed helix of `turns` turns about `axis`,
    /// `radius` from it and starting toward `start`, rising `pitch` per turn.
    /// The profile keeps its angle to the axis, so it never twists.
    #[must_use]
    pub fn coil(
        profile: &Face,
        axis: &Axis,
        start: &Direction,
        radius: f64,
        pitch: f64,
        turns: f64,
    ) -> Self {
        Self(
            ffi::Face_coil(&profile.0, &axis.0, &start.0, radius, pitch, turns)
                .map_err(KernelError::from),
        )
    }

    /// Skins the closed `sections`, in order, along `spine`.
    #[must_use]
    pub fn loft(sections: &[LoftSection<'_>], spine: &Wire) -> Self {
        let mut list = ffi::ShapeList_new();
        for section in sections {
            match section {
                LoftSection::Wire(wire) => ffi::ShapeList_push_wire(list.pin_mut(), &wire.0),
                LoftSection::Point(vertex) => {
                    ffi::ShapeList_push_shape(list.pin_mut(), &ffi::Shape_from_vertex(&vertex.0));
                }
            }
        }
        Self(ffi::PipeShell_loft(&list, &spine.0).map_err(KernelError::from))
    }

    /// # Errors
    /// Returns [`PipeShellError`] when the kernel built no solid.
    pub fn shape(&self) -> Result<Shape, PipeShellError> {
        let pipe = self.0.as_ref().map_err(Clone::clone)?;
        match ffi::PipeShell_status(pipe) {
            0 => Ok(Shape(ffi::PipeShell_shape(pipe))),
            2 => Err(PipeShellError::TaperVanishes),
            3 => Err(PipeShellError::ClosedSpine),
            _ => Err(PipeShellError::Failed),
        }
    }

    /// Faces of the result swept from `profile_sub`, an edge of a profile or section.
    #[must_use]
    pub fn generated(&self, profile_sub: &Shape) -> Vec<Shape> {
        self.0
            .as_ref()
            .ok()
            .and_then(|pipe| logged(ffi::PipeShell_generated(pipe, &profile_sub.0)))
            .map_or_else(Vec::new, |list| to_shapes(&list))
    }

    /// Cap face on the first section. `None` when the build failed.
    #[must_use]
    pub fn first_shape(&self) -> Option<Shape> {
        let pipe = self.0.as_ref().ok()?;
        let shape = Shape(logged(ffi::PipeShell_first_shape(pipe))?);
        (!shape.is_null()).then_some(shape)
    }

    /// Cap face on the last section. `None` when the build failed.
    #[must_use]
    pub fn last_shape(&self) -> Option<Shape> {
        let pipe = self.0.as_ref().ok()?;
        let shape = Shape(logged(ffi::PipeShell_last_shape(pipe))?);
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
