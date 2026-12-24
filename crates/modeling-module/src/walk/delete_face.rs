use super::{body_is_empty, compound_of, WalkState};
use crate::connected_faces::connected_faces;
use crate::operation::delete_face::DeleteFace;
use crate::step_error::DeleteFaceError;
use occara::shape::{Face, FaceRemoval, Shape, ShapeHistory};
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_delete_face(&mut self, step: Uuid, d: &DeleteFace) {
        if d.faces.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, DeleteFaceError::NoBody);
            return;
        }
        let (picked, unresolved) = self.names.resolve_each(&d.faces, Shape::as_face);
        if unresolved {
            self.lose_faces(step, &d.faces);
            self.fail(step, DeleteFaceError::MissingFace);
            return;
        }
        let mut removals = Vec::new();
        for (solid, picks) in picks_by_solid(&self.body, &picked) {
            match remove(&solid, &picks) {
                Ok(removal) => removals.push((solid, removal)),
                Err(error) => {
                    self.fail(step, error);
                    return;
                }
            }
        }
        self.replace_solids(step, removals);
    }

    /// Puts what each solid of the body became in its place, its names carried over by the history.
    /// While `step` is the previewed draft and only adds material, the body stays and the preview holds that material.
    pub(super) fn replace_solids<H: ShapeHistory>(
        &mut self,
        step: Uuid,
        made: Vec<(Shape, (H, Shape))>,
    ) {
        let mut body = self.body.clone();
        let mut histories = Vec::new();
        for (solid, (history, made)) in made {
            let solids: Vec<Shape> = body
                .solids()
                .into_iter()
                .map(|s| if s.is_same(&solid) { made.clone() } else { s })
                .collect();
            body = match solids.as_slice() {
                [only] => only.clone(),
                several => compound_of(several),
            };
            histories.push((history, body.clone()));
        }
        let histories: Vec<(&dyn ShapeHistory, &Shape)> = histories
            .iter()
            .map(|(history, body)| (history as &dyn ShapeHistory, body))
            .collect();
        if self.preview_growth(step, &body, &histories) {
            return;
        }
        for (history, body) in histories {
            self.names.apply_history(history, body);
        }
        self.body = body;
    }
}

/// The solids of `body` that hold faces of `picked`, each with those faces.
pub(super) fn picks_by_solid(body: &Shape, picked: &[Face]) -> Vec<(Shape, Vec<Shape>)> {
    let with_picks = |solid: Shape| {
        let picks: Vec<Shape> = solid
            .faces()
            .map(|face| Shape::from_face(&face))
            .filter(|face| picked.iter().any(|p| Shape::from_face(p).is_same(face)))
            .collect();
        (!picks.is_empty()).then_some((solid, picks))
    };
    body.solids().into_iter().filter_map(with_picks).collect()
}

pub(super) fn holds(shapes: &[Shape], shape: &Shape) -> bool {
    shapes.iter().any(|s| s.is_same(shape))
}

/// `solid` without `picks`, or why the faces around them do not close the gap.
fn remove(solid: &Shape, picks: &[Shape]) -> Result<(FaceRemoval, Shape), DeleteFaceError> {
    let faces: Vec<Shape> = solid.faces().map(|f| Shape::from_face(&f)).collect();
    if picks.len() == faces.len() {
        return Err(DeleteFaceError::WholeBody);
    }
    let error = match removed(solid, &faces, picks) {
        Ok(removal) => return Ok(removal),
        Err(error) => error,
    };
    let mut whole: Vec<Shape> = Vec::new();
    for face in picks.iter().filter_map(Shape::as_face) {
        for face in connected_faces(solid, &face).iter().map(Shape::from_face) {
            if !holds(&whole, &face) {
                whole.push(face);
            }
        }
    }
    let part = whole.len() > picks.len()
        && whole.len() < faces.len()
        && removed(solid, &faces, &whole).is_ok();
    Err(if part {
        DeleteFaceError::PartPicked
    } else {
        error
    })
}

/// What the kernel makes of `solid` without `picks`, refused where it keeps one of them,
/// takes a face nobody picked or leaves a broken solid.
fn removed(
    solid: &Shape,
    faces: &[Shape],
    picks: &[Shape],
) -> Result<(FaceRemoval, Shape), DeleteFaceError> {
    let removal = solid.remove_faces_op(picks);
    let made = removal.shape().map_err(|_| DeleteFaceError::Kernel)?;
    let kept = removal.kept().len();
    if kept > 0 {
        return Err(DeleteFaceError::NeverMeet {
            kept,
            picked: picks.len(),
        });
    }
    let left: Vec<Shape> = made.faces().map(|f| Shape::from_face(&f)).collect();
    let stays = |face: &Shape| {
        holds(&left, face)
            || removal
                .modified(face)
                .iter()
                .any(|image| holds(&left, image))
    };
    // The kernel fills a pocket whole when one of its walls goes.
    if !faces.iter().all(|face| holds(picks, face) || stays(face)) {
        return Err(DeleteFaceError::TakesOthers);
    }
    // The kernel's checks can crash on a solid without volume, so they run only on one with volume.
    let sound = made.solids().len() == 1
        && made.volume() > 0.0
        && made.shells_are_closed()
        && made.is_valid();
    if sound {
        Ok((removal, made))
    } else {
        Err(DeleteFaceError::Kernel)
    }
}
