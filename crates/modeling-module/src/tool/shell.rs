//! How a new Shell starts from the part.

use super::inputs::words;
use super::kind::{Kind, NewStep, NoSwitch, Only, Takes};
use super::last_sizes::StartSizes;
use crate::operation::shell::Shell;
use crate::topo::name::TopoRef;
use std::borrow::Cow;

/// Starts a new Shell with the thickness accepted last, else a wall inside the body that suits the part.
pub fn start(shell: &mut Shell, from: &StartSizes) {
    shell.thickness = from.last.shell.unwrap_or_else(|| {
        let wall = from.fraction(0.05);
        -wall.unwrap_or_else(|| from.rounding.size(0.1, 0.005))
    });
}

/// Hollows the body out to a wall of `thickness` within its faces.
pub const fn wall_inside(shell: &mut Shell, thickness: f64) {
    shell.thickness = -thickness;
}

impl Kind for Shell {
    type Input = Only;
    type Switch = NoSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<Only> {
        vec![Only]
    }

    fn missing(&self, _end_face_pending: bool) -> Option<Only> {
        self.faces.is_empty().then_some(Only)
    }

    fn hint(&self, Only: Only) -> Cow<'static, str> {
        words::inputs_shell_faces().into()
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
}
