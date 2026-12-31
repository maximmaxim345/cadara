//! How a new Offset face starts from the part and what it takes from its first faces.

use super::faces::within_bends;
use super::inputs::words;
use super::kind::{FirstPick, Kind, NewStep, NoSwitch, Only, Takes};
use super::last_sizes::StartSizes;
use crate::built_model::BuiltModel;
use crate::operation::offset_face::OffsetFace;
use crate::topo::name::TopoRef;
use std::borrow::Cow;

/// Starts a new Offset face with a distance that suits the part.
pub fn start(offset: &mut OffsetFace, from: &StartSizes) {
    offset.offset = from.fraction(0.05).unwrap_or(offset.offset);
}

/// Keeps the distance of a new Offset face from closing a bend of its first faces.
pub fn size_to_faces(offset: &mut OffsetFace, model: &BuiltModel) {
    offset.offset = within_bends(model, &offset.faces, offset.offset);
}

impl Kind for OffsetFace {
    type Input = Only;
    type Switch = NoSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<Only> {
        vec![Only]
    }

    fn missing(&self, _end_face_pending: bool) -> Option<Only> {
        self.faces.is_empty().then_some(Only)
    }

    fn hint(&self, Only: Only) -> Cow<'static, str> {
        words::inputs_offset_face_faces().into()
    }

    fn takes(Only: Only) -> Takes {
        Takes::Faces
    }

    fn clear(&mut self, Only: Only) {
        self.faces.clear();
    }

    fn switch(&mut self, switch: NoSwitch) {
        match switch {}
    }

    fn held(&self, Only: Only) -> &[TopoRef] {
        &self.faces
    }

    fn take(&mut self, Only: Only, refs: Vec<TopoRef>) {
        self.faces = refs;
    }

    fn start(&mut self, from: &NewStep) {
        start(self, &from.sizes);
    }

    fn size_to_first_pick(&mut self, pick: &FirstPick) {
        size_to_faces(self, pick.model);
    }
}
