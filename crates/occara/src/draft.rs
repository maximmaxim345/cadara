//! Faces of a solid tilted about a neutral plane, as a mold needs them.

use crate::error::logged;
use crate::geom::{Direction, Point};
use crate::shape::{shape_list, Face, Shape, ShapeHistory};
use crate::{ffi, KernelError};
use std::fmt;

/// Error tilting the faces of a solid, holding the subshape of the solid the kernel stopped at.
#[derive(Debug, Clone, thiserror::Error)]
pub enum FaceDraftError {
    /// `chain` is the place in the list of the face the kernel followed to this one, `None`
    /// when the surfaces tilt and the kernel stopped later.
    #[error("The kernel can't tilt the surface of a face.")]
    Face { face: Shape, chain: Option<usize> },
    #[error("The kernel finds no edge between two of the tilted faces.")]
    Edge(Shape),
    #[error("The kernel finds no corner between the tilted faces.")]
    Vertex(Shape),
    #[error(transparent)]
    Kernel(#[from] KernelError),
}

/// Faces of a solid tilted about a neutral plane.
///
/// The history maps every face, edge and vertex of the solid to the one it became.
pub struct FaceDraft(Result<cxx::UniquePtr<ffi::FaceDraft>, KernelError>);

impl FaceDraft {
    /// Tilts `faces` of `solid` and the faces running smoothly on from them to `angle` radians
    /// from `pull`, about the plane across `pull` through `neutral`, so they narrow the
    /// solid along `pull`. A negative angle widens it.
    #[must_use]
    pub fn new(
        solid: &Shape,
        faces: &[&Face],
        pull: &Direction,
        angle: f64,
        neutral: &Point,
    ) -> Self {
        let faces: Vec<Shape> = faces.iter().map(|face| Shape::from_face(face)).collect();
        Self(
            ffi::FaceDraft_create(&solid.0, &shape_list(&faces), &pull.0, angle, &neutral.0)
                .map_err(KernelError::from),
        )
    }

    /// # Errors
    /// Returns [`FaceDraftError`] when the kernel can't tilt the faces.
    pub fn shape(&self) -> Result<Shape, FaceDraftError> {
        let draft = self.0.as_ref().map_err(Clone::clone)?;
        let problem = || Shape(ffi::FaceDraft_problem(draft));
        match ffi::FaceDraft_status(draft) {
            0 => Ok(Shape(ffi::FaceDraft_shape(draft))),
            1 => Err(FaceDraftError::Face {
                face: problem(),
                chain: usize::try_from(ffi::FaceDraft_stopped_on(draft)).ok(),
            }),
            2 => Err(FaceDraftError::Edge(problem())),
            _ => Err(FaceDraftError::Vertex(problem())),
        }
    }
}

impl ShapeHistory for FaceDraft {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        self.0
            .as_ref()
            .ok()
            .and_then(|draft| logged(ffi::FaceDraft_image(draft, &sub.0)))
            .map(Shape)
            .filter(|image| !image.is_null())
            .into_iter()
            .collect()
    }

    fn generated(&self, _: &Shape) -> Vec<Shape> {
        Vec::new()
    }

    fn is_deleted(&self, _: &Shape) -> bool {
        false
    }
}

impl fmt::Debug for FaceDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FaceDraft").finish_non_exhaustive()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for FaceDraft {}
