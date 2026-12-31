//! What a Rib takes from its curve.

use super::inputs::words;
use super::kind::{FirstPick, Kind, Only, Takes};
use super::sizes::Rounding;
use crate::built_model::BuiltModel;
use crate::operation::rib::Rib;
use crate::operation::rib::RibSide;
use std::borrow::Cow;

/// Makes a new Rib a tenth as thick as its curve in `model` is long.
pub fn size_to_curve(rib: &mut Rib, model: &BuiltModel, rounding: Rounding) {
    if let Some(chain) = model.open_chain(&rib.curve) {
        rib.thickness = rounding.nice(chain.length() / 10.0);
    }
}

/// Grows a Rib that took another curve than `before` held to the side the body of `model` lies nearer on.
pub fn take_curve(rib: &mut Rib, before: Option<&Rib>, model: &BuiltModel) {
    if before.is_some_and(|before| before.curve == rib.curve) {
        return;
    }
    if let Some(right) = model.rib_grows_right(&rib.curve) {
        rib.flipped = right;
    }
}

/// A switch of a Rib.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RibSwitch {
    /// Grows to the other side of the curve.
    Flipped(bool),
    /// Which way the thickness goes.
    Side(RibSide),
}

impl Kind for Rib {
    type Input = Only;
    type Switch = RibSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<Only> {
        vec![Only]
    }

    fn missing(&self, _end_face_pending: bool) -> Option<Only> {
        self.curve.is_empty().then_some(Only)
    }

    fn hint(&self, Only: Only) -> Cow<'static, str> {
        words::inputs_rib_curve().into()
    }

    fn takes(Only: Only) -> Takes {
        Takes::Other
    }

    fn clear(&mut self, Only: Only) {
        self.curve.curves.clear();
    }

    fn switch(&mut self, switch: RibSwitch) {
        match switch {
            RibSwitch::Flipped(flipped) => self.flipped = flipped,
            RibSwitch::Side(side) => self.side = side,
        }
    }

    fn size_to_first_pick(&mut self, pick: &FirstPick) {
        size_to_curve(self, pick.model, pick.rounding);
    }
}
