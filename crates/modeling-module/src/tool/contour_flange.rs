//! The inputs of the Contour flange dialog: how a new one starts from the part and what it takes from its curve.

use super::inputs::words;
use super::kind::{FirstPick, Kind, NewStep, Only, Takes};
use super::sizes::Rounding;
use super::StepTool;
use crate::built_model::BuiltModel;
use crate::expression::Parameter;
use crate::operation::contour_flange::ContourFlange;
use crate::operation::contour_flange::WidthSide;
use crate::operation::extrude::ExtrudeMode;
use crate::operation::open_chain::OpenChain;
use crate::operation::ModelingOperation;
use std::borrow::Cow;
use uuid::Uuid;

/// What the sheets of a part have in common, in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sheet {
    /// That of the newest contour flange. A flange or conversion has the thickness of the sheet it
    /// is bent from, which isn't known here.
    pub thickness: Option<f64>,
    /// That of the newest contour flange, flange or conversion.
    pub bend_radius: f64,
}

impl StepTool<'_> {
    /// The sheet of the unsuppressed steps before the step `before`, or of all, with the values
    /// their expressions have now. `outer` holds the parameters of the assembly around the part.
    #[must_use]
    pub fn last_sheet(&self, before: Option<Uuid>, outer: &[Parameter]) -> Option<Sheet> {
        let steps = self.steps();
        let end = before.and_then(|before| steps.iter().position(|step| step.id == before));
        let mut bend_radius = None;
        for step in steps[..end.unwrap_or(steps.len())].iter().rev() {
            if step.suppressed
                || !matches!(
                    step.operation,
                    ModelingOperation::ContourFlange(_)
                        | ModelingOperation::Flange(_)
                        | ModelingOperation::ConvertToSheet(_)
                )
            {
                continue;
            }
            match &self.persistent.resolved(step, outer).0.operation {
                ModelingOperation::ContourFlange(flange) => {
                    return Some(Sheet {
                        thickness: Some(flange.thickness),
                        bend_radius: bend_radius.unwrap_or(flange.bend_radius),
                    });
                }
                ModelingOperation::Flange(flange) => {
                    bend_radius.get_or_insert(flange.bend_radius);
                }
                ModelingOperation::ConvertToSheet(convert) => {
                    bend_radius.get_or_insert(convert.bend_radius);
                }
                _ => {}
            }
        }
        bend_radius.map(|bend_radius| Sheet {
            thickness: None,
            bend_radius,
        })
    }
}

/// Starts a new contour flange with the `last` sheet, as a part is mostly bent from one.
pub const fn start(flange: &mut ContourFlange, last: Option<Sheet>) {
    if let Some(last) = last {
        if let Some(thickness) = last.thickness {
            flange.thickness = thickness;
        }
        flange.bend_radius = last.bend_radius;
    }
}

/// Makes a new contour flange half as wide as its curve is long, and what no
/// `last` sheet before it says thin enough for a small curve.
pub fn size_to_curve(
    flange: &mut ContourFlange,
    curve: &OpenChain,
    last: Option<Sheet>,
    rounding: Rounding,
) {
    let length = curve.length();
    flange.width = rounding.nice(length / 2.0);
    let start = ContourFlange::default();
    let most = rounding.nice(length / 20.0);
    if last.is_none_or(|last| last.thickness.is_none()) {
        flange.thickness = start.thickness.min(most);
    }
    if last.is_none() {
        flange.bend_radius = start.bend_radius.min(most);
    }
}

/// Settles the side of a newly taken curve. While it holds a curve of `before` the sheet stays on
/// that one's side, else it lies where the curve turns to, so the curve is the outside of most bends.
pub fn take_curve(flange: &mut ContourFlange, before: &ContourFlange, curve: &OpenChain) {
    let kept = before
        .curve
        .curves
        .iter()
        .filter(|_| before.curve.sketch == flange.curve.sketch)
        .find(|kept| flange.curve.curves.contains(kept));
    let right = kept.map_or_else(
        || curve.turn() < -1e-9,
        |kept| before.right_of.contains(kept) == curve.runs_forward(*kept),
    );
    flange.put_right_of(|entity| curve.runs_forward(entity) == right);
}

/// Settles the side of the curve `flange` took since `before`, see [`take_curve`].
pub fn settle(flange: &mut ContourFlange, before: Option<&ContourFlange>, model: &BuiltModel) {
    let new = ContourFlange::default();
    let before = before.unwrap_or(&new);
    if before.curve == flange.curve {
        return;
    }
    if let Some(chain) = model.open_chain(&flange.curve) {
        take_curve(flange, before, &chain);
    }
}

/// A switch of a Contour flange.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContourFlangeSwitch {
    /// Lays the sheet to the right of its first curve ([`ContourFlange::lies_right`]).
    LiesRight(bool),
    /// Which way the width goes.
    Side(WidthSide),
}

impl Kind for ContourFlange {
    type Input = Only;
    type Switch = ContourFlangeSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<Only> {
        vec![Only]
    }

    fn missing(&self, _end_face_pending: bool) -> Option<Only> {
        self.curve.is_empty().then_some(Only)
    }

    fn hint(&self, Only: Only) -> Cow<'static, str> {
        words::inputs_contour_flange_curve().into()
    }

    fn takes(Only: Only) -> Takes {
        Takes::Other
    }

    fn clear(&mut self, Only: Only) {
        self.curve.curves.clear();
    }

    fn switch(&mut self, switch: ContourFlangeSwitch) {
        match switch {
            ContourFlangeSwitch::LiesRight(right) => {
                if self.lies_right() != right {
                    self.flip();
                }
            }
            ContourFlangeSwitch::Side(side) => self.side = side,
        }
    }

    fn set_mode(&mut self, mode: ExtrudeMode, _owns_faces: bool) {
        self.mode = mode;
    }

    fn start(&mut self, from: &NewStep) {
        start(self, from.sheet);
    }

    fn size_to_first_pick(&mut self, pick: &FirstPick) {
        if let Some(chain) = pick.shown.open_chain(&self.curve) {
            size_to_curve(self, &chain, pick.sheet, pick.rounding);
        }
    }
}
