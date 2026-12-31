//! What the steps changing faces of any body share: Delete face, Offset face, Move face and Thicken.

use crate::built_model::BuiltModel;
use crate::operation::delete_face::DeleteFace;
use crate::operation::move_face::MoveFace;
use crate::operation::offset_face::OffsetFace;
use crate::operation::ModelingOperation;
use crate::topo::name::TopoRef;

/// `distance` along the normals of `faces`, cut to half the radius of their tightest bend on that side,
/// where a hole smaller than the distance would close.
#[must_use]
pub fn within_bends(model: &BuiltModel, faces: &[TopoRef], distance: f64) -> f64 {
    model
        .tightest_radius(faces, distance > 0.0)
        .map_or(distance, |radius| {
            distance.abs().min(radius / 2.0).copysign(distance)
        })
}

/// The faces a Delete face, Offset face or Move face step holds, none for other steps.
#[must_use]
pub fn faces_of(operation: &ModelingOperation) -> &[TopoRef] {
    match operation {
        ModelingOperation::DeleteFace(DeleteFace { faces })
        | ModelingOperation::OffsetFace(OffsetFace { faces, .. })
        | ModelingOperation::MoveFace(MoveFace { faces, .. }) => faces,
        _ => &[],
    }
}

/// Brings the faces that go with those picked since `before` into `operation`, and takes those of the dropped ones away.
///
/// Delete face and Move face bring what makes up a feature with one picked face, unless `single`, and take several picked at once as they are.
/// Offset face brings what every picked face runs smoothly into, and Move face the other pieces of a round one, since
/// they can't move without them. Returns whether that changed the faces.
pub fn bring_faces(
    model: &BuiltModel,
    single: bool,
    before: Option<&ModelingOperation>,
    operation: &mut ModelingOperation,
) -> bool {
    let before = before.map_or(&[][..], faces_of);
    let none = |_: &BuiltModel, _: &TopoRef| Vec::new();
    let (faces, feature, each): (_, _, fn(&BuiltModel, &TopoRef) -> Vec<TopoRef>) = match operation
    {
        ModelingOperation::DeleteFace(DeleteFace { faces }) if !single => (faces, true, none),
        ModelingOperation::MoveFace(MoveFace { faces, .. }) => {
            (faces, !single, BuiltModel::round_pieces)
        }
        ModelingOperation::OffsetFace(OffsetFace { faces, .. }) => {
            (faces, false, BuiltModel::smooth_faces)
        }
        _ => return false,
    };
    let beyond = |all: &[TopoRef], rest: &[TopoRef]| -> Vec<TopoRef> {
        all.iter()
            .filter(|face| !rest.iter().any(|other| model.picks_same(other, face)))
            .cloned()
            .collect()
    };
    let with = |picked: Vec<TopoRef>| -> Vec<TopoRef> {
        let mut with: Vec<TopoRef> = picked.iter().flat_map(|f| each(model, f)).collect();
        if let ([only], true) = (picked.as_slice(), feature) {
            with.extend(model.connected_faces(only));
        }
        with
    };
    let count = faces.len();
    let added = beyond(faces, before);
    let dropped = with(beyond(before, faces));
    faces.retain(|held| !dropped.iter().any(|face| model.picks_same(face, held)));
    for face in with(added) {
        if !faces.iter().any(|held| model.picks_same(held, &face)) {
            faces.push(face);
        }
    }
    faces.len() != count
}
