//! How a new Thicken starts from the part, what it takes from its first faces and the side it grows to.

use super::faces::within_bends;
use super::inputs::words;
use super::kind::{FirstPick, Kind, NewStep, Only, Takes};
use super::last_sizes::{Sizes, StartSizes};
use crate::built_model::BuiltModel;
use crate::operation::extrude::ExtrudeMode;
use crate::operation::thicken::Thicken;
use crate::topo::name::TopoRef;
use std::borrow::Cow;

/// Starts a new Thicken with the thickness accepted last, else one that suits the part.
pub fn start(thicken: &mut Thicken, from: &StartSizes) {
    let thickness = from.last.thicken.or_else(|| from.fraction(0.05));
    thicken.thickness = thickness.unwrap_or(thicken.thickness);
}

/// Keeps the thickness of a new Thicken from closing a bend of its first faces, unless one was accepted `last`.
pub fn size_to_faces(thicken: &mut Thicken, model: &BuiltModel, last: &Sizes) {
    if last.thicken.is_none() {
        thicken.thickness = within_bends(model, &thicken.faces, thicken.thickness);
    }
}

/// Grows into the body, or out of it, keeping the thickness.
pub const fn set_inside(thicken: &mut Thicken, inside: bool) {
    let thickness = thicken.thickness.abs();
    thicken.thickness = if inside { -thickness } else { thickness };
}

/// A switch of a Thicken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThickenSwitch {
    /// Grows into the body or out of it, keeping the thickness.
    Inside(bool),
}

impl Kind for Thicken {
    type Input = Only;
    type Switch = ThickenSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<Only> {
        vec![Only]
    }

    fn missing(&self, _end_face_pending: bool) -> Option<Only> {
        self.faces.is_empty().then_some(Only)
    }

    fn hint(&self, Only: Only) -> Cow<'static, str> {
        words::inputs_thicken_faces().into()
    }

    fn takes(Only: Only) -> Takes {
        Takes::Faces
    }

    fn clear(&mut self, Only: Only) {
        self.faces.clear();
    }

    fn switch(&mut self, switch: ThickenSwitch) {
        match switch {
            ThickenSwitch::Inside(inside) => set_inside(self, inside),
        }
    }

    fn held(&self, Only: Only) -> &[TopoRef] {
        &self.faces
    }

    fn take(&mut self, Only: Only, refs: Vec<TopoRef>) {
        self.faces = refs;
    }

    fn set_mode(&mut self, mode: ExtrudeMode, _owns_faces: bool) {
        self.mode = mode;
    }

    fn start(&mut self, from: &NewStep) {
        start(self, &from.sizes);
    }

    fn size_to_first_pick(&mut self, pick: &FirstPick) {
        size_to_faces(self, pick.model, pick.last);
    }
}
