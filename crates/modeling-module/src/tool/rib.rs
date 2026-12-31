//! What a Rib takes from its curve.

use super::sizes::Rounding;
use crate::built_model::BuiltModel;
use crate::operation::rib::Rib;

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
