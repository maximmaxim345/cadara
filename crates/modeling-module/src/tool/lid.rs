//! How a new Lid starts.

use super::inputs::words;
use super::kind::{Kind, NewStep, Only, Takes};
use super::last_sizes::StartSizes;
use crate::operation::lid::Lid;
use std::borrow::Cow;

/// Starts a new Lid like the one accepted last, without its rim.
pub fn start(lid: &mut Lid, from: &StartSizes) {
    if let Some(last) = &from.last.lid {
        lid.clone_from(last);
    }
}

/// A switch of a Lid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LidSwitch {
    /// Gives the lip a ridge that snaps into the body.
    Snap(bool),
}

impl Kind for Lid {
    type Input = Only;
    type Switch = LidSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<Only> {
        vec![Only]
    }

    fn missing(&self, _end_face_pending: bool) -> Option<Only> {
        self.rim.is_none().then_some(Only)
    }

    fn hint(&self, Only: Only) -> Cow<'static, str> {
        words::inputs_lid_rim().into()
    }

    fn takes(Only: Only) -> Takes {
        Takes::Other
    }

    fn clear(&mut self, Only: Only) {
        self.rim = None;
    }

    fn switch(&mut self, switch: LidSwitch) {
        match switch {
            LidSwitch::Snap(snap) => self.snap = snap,
        }
    }

    fn start(&mut self, from: &NewStep) {
        start(self, &from.sizes);
    }
}
