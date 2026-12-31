//! The one input of a Delete face, its faces.

use super::inputs::words;
use super::kind::{Kind, NoSwitch, Only, Takes};
use crate::operation::delete_face::DeleteFace;
use crate::topo::name::TopoRef;
use std::borrow::Cow;

impl Kind for DeleteFace {
    type Input = Only;
    type Switch = NoSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<Only> {
        vec![Only]
    }

    fn missing(&self, _end_face_pending: bool) -> Option<Only> {
        self.faces.is_empty().then_some(Only)
    }

    fn hint(&self, Only: Only) -> Cow<'static, str> {
        words::inputs_delete_face_faces().into()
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
}
