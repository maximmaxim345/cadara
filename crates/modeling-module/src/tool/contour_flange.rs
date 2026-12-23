//! The inputs of the Contour flange dialog: how a new one starts from the part and what it takes from its curve.

use super::sizes::round_nice;
use super::StepTool;
use crate::expression::Parameter;
use crate::operation::contour_flange::ContourFlange;
use crate::operation::open_chain::OpenChain;
use crate::operation::ModelingOperation;
use uuid::Uuid;

/// What the sheets of a part have in common, in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sheet {
    pub thickness: f64,
    pub bend_radius: f64,
}

impl StepTool<'_> {
    /// The sheet of the newest unsuppressed contour flange before the step `before`, or of all, with
    /// the values its expressions have now. `outer` holds the parameters of the assembly around the
    /// part.
    #[must_use]
    pub fn last_sheet(&self, before: Option<Uuid>, outer: &[Parameter]) -> Option<Sheet> {
        let steps = self.steps();
        let end = before.and_then(|before| steps.iter().position(|step| step.id == before));
        steps[..end.unwrap_or(steps.len())]
            .iter()
            .rev()
            .filter(|step| !step.suppressed)
            .find(|step| matches!(step.operation, ModelingOperation::ContourFlange(_)))
            .and_then(
                |step| match &self.persistent.resolved(step, outer).0.operation {
                    ModelingOperation::ContourFlange(flange) => Some(Sheet {
                        thickness: flange.thickness,
                        bend_radius: flange.bend_radius,
                    }),
                    _ => None,
                },
            )
    }
}

/// Starts a new contour flange with the `last` sheet, as a part is mostly bent from one.
pub const fn start(flange: &mut ContourFlange, last: Option<Sheet>) {
    if let Some(last) = last {
        flange.thickness = last.thickness;
        flange.bend_radius = last.bend_radius;
    }
}

/// Makes a new contour flange half as wide as its curve is long, and one without a `last` sheet
/// before it thin enough for a small curve.
pub fn size_to_curve(flange: &mut ContourFlange, curve: &OpenChain, last: Option<Sheet>) {
    let length = curve.length();
    flange.width = round_nice(length / 2.0);
    if last.is_none() {
        let start = ContourFlange::default();
        let most = round_nice(length / 20.0);
        flange.thickness = start.thickness.min(most);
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
