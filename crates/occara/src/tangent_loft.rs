//! Lofts that go on from the faces beside their first or last section.

use crate::error::logged;
use crate::shape::{to_shapes, LoftError, LoftSection, Shape};
use crate::{ffi, KernelError};
use std::fmt;

/// One of the two ends of a loft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoftSide {
    Start,
    End,
}

/// Why a loft can't go on from the faces beside one of its ends.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TangentLoftError {
    #[error("An edge of the section has no face beside it.")]
    NoFace(LoftSide),
    #[error("A face beside the section lies flat against it.")]
    FlatFace(LoftSide),
    /// The weights that end the fold, `None` for an end whose weight can stay, and for both when no
    /// weight helps.
    #[error("The sides of the loft fold back over themselves.")]
    Folded {
        start: Option<f64>,
        end: Option<f64>,
    },
    #[error(transparent)]
    Loft(#[from] LoftError),
}

/// An open solid loft whose sides go on from the faces of a body beside its ends without a crease.
pub struct TangentLoft(cxx::UniquePtr<ffi::TangentLoft>);

impl TangentLoft {
    /// Skins `sections` in order. An end with a weight goes on from the faces of `body` along its
    /// edges, the further the greater the weight, and one without ends as the loft likes. An end at
    /// a point has no faces beside it and ignores its weight. A loft that `cuts` goes into the body
    /// where one that adds goes out of it.
    ///
    /// # Errors
    /// Returns [`TangentLoftError`] when an edge of an end has no face to go on from, when a side
    /// runs back over itself, or when the kernel cannot skin the sections.
    pub fn through(
        sections: &[LoftSection<'_>],
        body: &Shape,
        start: Option<f64>,
        end: Option<f64>,
        cuts: bool,
    ) -> Result<Self, TangentLoftError> {
        let mut list = ffi::ShapeList_new();
        for section in sections {
            match section {
                LoftSection::Wire(wire) => ffi::ShapeList_push_wire(list.pin_mut(), &wire.0),
                LoftSection::Point(vertex) => {
                    ffi::ShapeList_push_shape(list.pin_mut(), &Shape::from_vertex(vertex).0);
                }
            }
        }
        let weight = |weight: Option<f64>| weight.unwrap_or(0.0);
        let loft = ffi::TangentLoft_through(&list, &body.0, weight(start), weight(end), cuts)
            .map_err(|error| LoftError::from(KernelError::from(error)))?;
        for side in [LoftSide::Start, LoftSide::End] {
            match ffi::TangentLoft_problem(&loft, side == LoftSide::End) {
                0 => {}
                1 => return Err(TangentLoftError::NoFace(side)),
                _ => return Err(TangentLoftError::FlatFace(side)),
            }
        }
        if ffi::TangentLoft_is_folded(&loft) {
            let lighter = |side| {
                let weight = ffi::TangentLoft_lighter_weight(&loft, side == LoftSide::End);
                (weight > 0.0).then_some(weight)
            };
            return Err(TangentLoftError::Folded {
                start: lighter(LoftSide::Start),
                end: lighter(LoftSide::End),
            });
        }
        Ok(Self(loft))
    }

    #[must_use]
    pub fn shape(&self) -> Shape {
        Shape(ffi::TangentLoft_shape(&self.0))
    }

    /// Whether an edge at `side` had two faces to go on from, of which the loft takes the steeper one.
    #[must_use]
    pub fn is_unclear(&self, side: LoftSide) -> bool {
        ffi::TangentLoft_is_unclear(&self.0, side == LoftSide::End)
    }

    /// The face on the first or the last section, `None` at a point.
    #[must_use]
    pub fn cap(&self, side: LoftSide) -> Option<Shape> {
        let cap = Shape(ffi::TangentLoft_cap(&self.0, side == LoftSide::End));
        (!cap.is_null()).then_some(cap)
    }

    /// The sides that run through `section_sub`, an edge of a section.
    #[must_use]
    pub fn generated(&self, section_sub: &Shape) -> Vec<Shape> {
        logged(ffi::TangentLoft_generated(&self.0, &section_sub.0))
            .map_or_else(Vec::new, |list| to_shapes(&list))
    }
}

impl fmt::Debug for TangentLoft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TangentLoft").finish_non_exhaustive()
    }
}

// SAFETY: Safe because the underlying C++ type contains no thread-local state
// and all internal data is properly encapsulated.
unsafe impl Send for TangentLoft {}
