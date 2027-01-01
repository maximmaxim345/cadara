use super::delete_face::picks_by_solid;
use super::moved_faces::{largest_sample, moved, Flaw, Sample, TRIAL};
use super::{body_is_empty, WalkState};
use crate::built_model::HandleAnchor;
use crate::connected_faces::parts_smooth_faces;
use crate::operation::offset_face::{OffsetFace, OffsetFaceChange};
use crate::operation::ModelingChange;
use crate::persistent_data::ModelingTransaction;
use crate::step_error::{OffsetFaceError, StepWarning};
use occara::shape::{Face, Shape, ShapeOperation};
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_offset_face(&mut self, step: Uuid, o: &OffsetFace) {
        if o.faces.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, OffsetFaceError::NoBody);
            return;
        }
        let (picked, unresolved) = self.names.resolve_each(&o.faces, Shape::as_face);
        if unresolved {
            self.lose_faces(step, &o.faces);
            self.fail(step, OffsetFaceError::MissingFace);
            return;
        }
        self.preview_moved_faces(step, &picked, 1.0);
        if o.offset == 0.0 {
            self.warn(
                step,
                "With an offset of 0 mm this step changes nothing.",
                true,
            );
            return;
        }
        let mut moves = Vec::new();
        for (solid, picks) in picks_by_solid(&self.body, &picked) {
            match offset(&solid, &picks, o.offset, !self.handle_drag) {
                Ok(made) => moves.push((solid, made)),
                Err(error) => {
                    self.fail(step, error);
                    return;
                }
            }
        }
        // Keep the ordinary resolver's faces above, including their order and duplicates.
        // The split check only tells us what was left out of a successful offset.
        if let Some(faces) = self.kept_pieces(&o.faces, &self.picked_faces(&o.faces)) {
            self.warnings.push(StepWarning {
                step,
                message: super::words::steps_offset_piece().into(),
                accept: vec![ModelingTransaction::Edit {
                    step_id: step,
                    change: ModelingChange::OffsetFace(OffsetFaceChange::SetFaces(faces)),
                }],
                pick_again: Some(OffsetFaceError::MissingFace.into()),
                only_here: false,
            });
        }
        self.replace_solids(step, moves);
    }

    /// Puts the handle on the largest of `picked`, pointing out of the body for a `side` of 1 and into it for -1.
    /// It stays there also when the faces can't move that far.
    pub(super) fn preview_moved_faces(&mut self, step: Uuid, picked: &[Face], side: f64) {
        if self.preview_step == Some(step) {
            self.preview.handle =
                largest_sample(picked).map(|(origin, normal)| HandleAnchor::Arrow {
                    origin,
                    direction: normal.map(|n| n * side),
                });
        }
    }
}

/// `solid` with `picks` moved by `distance`, or why they can't move that far.
fn offset(
    solid: &Shape,
    picks: &[Shape],
    distance: f64,
    check_crossing: bool,
) -> Result<(ShapeOperation, Shape), OffsetFaceError> {
    if parts_smooth_faces(solid, picks) {
        return Err(OffsetFaceError::Smooth);
    }
    let by = |distance: f64, check_crossing| {
        let along = |(at, n): Sample| (std::array::from_fn(|i| distance.mul_add(n[i], at[i])), n);
        let check = |operation| moved(solid, picks, operation, along, check_crossing);
        // The kernel moves every face it sees, the others by 0, and fails when one of those does
        // not come back, so then it only sees the ones around `picks`.
        // It also fails where a face, like the side of a rib, meets a round one twice, unless that one is in pieces.
        [
            Shape::offset_faces_op,
            Shape::offset_patch_op,
            Shape::offset_split_op,
        ]
        .into_iter()
        .map(|offset| check(offset(solid, picks, distance)))
        .find(|made| !matches!(made, Err(Flaw::Unsound)))
        .unwrap_or(Err(Flaw::Unsound))
    };
    by(distance, check_crossing).map_err(|flaw| match flaw {
        Flaw::InsideOut => OffsetFaceError::RadiusGone,
        Flaw::Crossing { face, other } => OffsetFaceError::Crossing { face, other },
        Flaw::Unsound if by(distance * TRIAL, false).is_ok() => OffsetFaceError::TooFar,
        Flaw::Unsound => OffsetFaceError::Kernel,
    })
}
