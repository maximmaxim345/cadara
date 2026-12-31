//! The one input of a Reference image, its plane.

use super::inputs::words;
use super::kind::{Kind, Only, Takes};
use crate::built_model::BuiltModel;
use crate::operation::reference_image::ReferenceImage;
use crate::operation::sketch::SketchPlane;
use std::borrow::Cow;

/// A switch of a Reference image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceImageSwitch {
    /// Shows the image mirrored.
    Flipped(bool),
}

impl Kind for ReferenceImage {
    type Input = Only;
    type Switch = ReferenceImageSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<Only> {
        vec![Only]
    }

    fn missing(&self, _end_face_pending: bool) -> Option<Only> {
        None
    }

    fn hint(&self, Only: Only) -> Cow<'static, str> {
        words::inputs_plane().into()
    }

    fn takes(Only: Only) -> Takes {
        Takes::Plane
    }

    fn clear(&mut self, Only: Only) {
        self.plane = SketchPlane::default();
    }

    fn switch(&mut self, switch: ReferenceImageSwitch) {
        match switch {
            ReferenceImageSwitch::Flipped(flipped) => self.flipped = flipped,
        }
    }

    fn take_plane(&mut self, Only: Only, plane: SketchPlane, _model: &BuiltModel) {
        self.plane = plane;
    }
}
