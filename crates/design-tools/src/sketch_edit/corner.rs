//! Fillets and chamfers of the corners of a sketch, decided by the tool the dialog of the desktop
//! uses.
use super::{id, problem, unique, wire, Change, Editor, Error, Input, Sketch, Target};
use crate::input;
use modeling_module::{
    operation::sketch_fillet::{ChamferKind, CornerShape, FilletValue, FilletValues},
    session_data::FilletDialog,
    tool::{sketch_fillet as tool, sketch_names::SketchPick},
};
use serde_json::{json, Value};
use texts::untranslated;
use uuid::Uuid;
use wire::Corner;

/// The shape, numbers and swapped sides of `corner`. Numbers its shape has no use for keep `held`.
const fn sizes(corner: &Corner, held: FilletValues) -> (CornerShape, FilletValues, bool) {
    let mut values = held;
    let (shape, flip) = match corner {
        Corner::Fillet { radius_mm } => {
            values.radius = *radius_mm;
            (CornerShape::Fillet, false)
        }
        Corner::Chamfer { distance_mm } => {
            values.distance = *distance_mm;
            (CornerShape::Chamfer(ChamferKind::Equal), false)
        }
        Corner::ChamferDistances {
            first_mm,
            second_mm,
            flip,
        } => {
            values.distance = *first_mm;
            values.second_distance = *second_mm;
            (CornerShape::Chamfer(ChamferKind::TwoDistances), *flip)
        }
        Corner::ChamferAngle {
            distance_mm,
            angle_deg,
            flip,
        } => {
            values.distance = *distance_mm;
            values.angle = angle_deg.to_radians();
            (CornerShape::Chamfer(ChamferKind::DistanceAngle), *flip)
        }
    };
    (shape, values, flip)
}

impl Editor<'_> {
    pub(super) fn add_corner(
        &self,
        corners: &[Target],
        shape: &Corner,
    ) -> Result<(Uuid, Vec<Change>), Error> {
        let (shape, values, flip) = sizes(shape, FilletValues::default());
        let dialog = FilletDialog {
            shape,
            corners: Vec::new(),
            values,
            flip,
        };
        self.make_corners(self.seed, dialog, Some(corners))
    }

    pub(super) fn edit_corner(
        &self,
        target: &Target,
        corners: Option<&[Target]>,
        shape: Option<&Corner>,
    ) -> Result<(Uuid, Vec<Change>), Error> {
        let id = id(target)?;
        unique(&self.stored.fillets, id)?;
        let mut dialog = tool::stored(self.shown, id).ok_or(Error::Stale)?;
        if let Some(shape) = shape {
            let (shape, values, flip) = sizes(shape, dialog.values);
            if !tool::becomes(dialog.shape, shape, true) {
                return Err(problem(untranslated(
                    "A fillet stays a fillet and a chamfer a chamfer. Delete it to create the other one.",
                )));
            }
            let sized = FilletValue::of(dialog.shape)
                .iter()
                .flat_map(|value| tool::value_dimensions(self.shown, id, *value));
            for dimension in sized {
                if self.step.formula(&Input::Dimension(dimension)).is_some() {
                    return Err(problem(untranslated(
                        "A size of this corner has a formula. Change it in the window of the app.",
                    )));
                }
            }
            dialog = FilletDialog {
                shape,
                values,
                flip,
                ..dialog
            };
        }
        self.make_corners(id, dialog, corners)
    }

    /// Makes fillet `id` as `dialog` says, at `corners` instead of its own when given.
    fn make_corners(
        &self,
        id: Uuid,
        mut dialog: FilletDialog,
        corners: Option<&[Target]>,
    ) -> Result<(Uuid, Vec<Change>), Error> {
        if let Some(corners) = corners {
            dialog.corners.clear();
            for corner in corners {
                let point = self.point(corner)?;
                if self.shown.polygon_of(point).is_some() {
                    return Err(problem(untranslated("A polygon keeps its corners.")));
                }
                let pick = SketchPick::Point(point);
                let sharp = tool::picked(self.shown, id, &dialog, &mut None, pick)
                    .map_err(Error::Design)?
                    .ok_or_else(|| {
                        input(untranslated(
                            "corners takes points where two curves of the sketch meet.",
                        ))
                    })?;
                if dialog.corners.contains(&sharp) {
                    return Err(input(untranslated("corners names one corner twice.")));
                }
                dialog.corners.push(sharp);
            }
        }
        let changes = tool::changes(self.shown, id, &dialog).map_err(Error::Design)?;
        Ok((id, changes))
    }

    pub(super) fn release_corner(&self, target: &Target) -> Result<(Uuid, Vec<Change>), Error> {
        let id = id(target)?;
        unique(&self.stored.fillets, id)?;
        Ok((id, vec![Change::ReleaseFillet { id }]))
    }
}

/// The corners of fillet `id` and the dimensions its numbers are in.
pub(super) fn report(after: &Sketch, id: Uuid) -> Result<Value, Error> {
    let fillet = after.fillet(id).ok_or(Error::Stale)?;
    let sizes: serde_json::Map<String, Value> = FilletValue::of(fillet.shape)
        .iter()
        .map(|value| {
            let name = match value {
                FilletValue::Radius => "radius_constraints",
                FilletValue::Distance => "distance_constraints",
                FilletValue::SecondDistance => "second_distance_constraints",
                FilletValue::Angle => "angle_constraints",
            };
            (
                name.to_owned(),
                json!(tool::value_dimensions(after, id, *value)),
            )
        })
        .collect();
    let corners: Vec<Value> = fillet
        .corners
        .iter()
        .map(|c| json!({"corner": c.sharp, "curve": c.curve}))
        .collect();
    Ok(json!({"corners": corners, "sizes": sizes}))
}
