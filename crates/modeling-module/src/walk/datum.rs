use super::{point3, WalkState};
use crate::operation::datum::{angled_frame, midway_frame, DatumKind, DatumPlane};
use crate::step_error::DatumError;
use nalgebra::Vector3;
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_datum(&mut self, step_id: Uuid, datum: &DatumPlane) {
        let base = match self.resolve_sketch_plane(&datum.base) {
            Ok(frame) => frame,
            Err(e) => {
                self.fail(step_id, e);
                return;
            }
        };
        let frame = match &datum.kind {
            DatumKind::Offset => base.offset(datum.offset),
            // Built once its field is picked.
            DatumKind::Angle { axis: None, .. } | DatumKind::Midway { second: None } => return,
            DatumKind::Angle {
                axis: Some(axis),
                angle,
            } => {
                let line = match self.resolve_axis(axis) {
                    Ok(line) => line,
                    Err(e) => {
                        self.fail_axis(step_id, axis, e, |e| DatumError::Axis(e).into());
                        return;
                    }
                };
                let (x, y, z) = line.direction().get_components();
                let origin = point3(&line.location());
                let Some(frame) = angled_frame(&base, origin, Vector3::new(x, y, z), *angle) else {
                    self.fail(step_id, DatumError::AxisAcrossBase);
                    return;
                };
                frame
            }
            DatumKind::Midway {
                second: Some(second),
            } => match self.resolve_sketch_plane(second) {
                Ok(second) => midway_frame(&base, &second),
                Err(e) => {
                    self.fail(step_id, DatumError::SecondPlane(e));
                    return;
                }
            },
        };
        self.datum_frames.insert(step_id, frame);
    }
}
