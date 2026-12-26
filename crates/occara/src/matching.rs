//! Which faces, edges and vertices of two shapes lie in the same place.

use crate::shape::{OperationError, Shape};
use crate::{ffi, KernelError};

/// The positions of paired subshapes in [`Shape::faces`], [`Shape::edges`] and
/// [`Shape::vertices`] of a shape before and after a change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Matches {
    pub faces: Vec<(usize, usize)>,
    pub edges: Vec<(usize, usize)>,
    pub vertices: Vec<(usize, usize)>,
}

impl Matches {
    /// Pairs the subshapes of `before` and `after` that are surely the same, which lie within
    /// `tolerance` of each other and of no other one.
    ///
    /// Two faces pair when each lies on the surface of the other, facing the same way, and they
    /// overlap, so a face with a new hole in it still pairs. Two edges pair by their curve and
    /// ends, else as the only one between two paired faces.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the kernel can't compare them.
    pub fn between(before: &Shape, after: &Shape, tolerance: f64) -> Result<Self, OperationError> {
        let found =
            ffi::Matches_between(&before.0, &after.0, tolerance).map_err(KernelError::from)?;
        let pairs = |flat: &cxx::CxxVector<usize>| -> Vec<(usize, usize)> {
            let (pairs, _) = flat.as_slice().as_chunks();
            pairs.iter().map(|[a, b]| (*a, *b)).collect()
        };
        Ok(Self {
            faces: pairs(ffi::Matches_faces(&found)),
            edges: pairs(ffi::Matches_edges(&found)),
            vertices: pairs(ffi::Matches_vertices(&found)),
        })
    }
}
