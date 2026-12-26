use super::delete_face::{holds, picks_by_solid};
use super::edge_feature::crossing_pair;
use super::preview::nearest_on;
use super::{body_is_empty, WalkState};
use crate::built_model::HandleAnchor;
use crate::connected_faces::parts_smooth_faces;
use crate::operation::offset_face::OffsetFace;
use crate::step_error::{FaceLook, OffsetFaceError};
use occara::geom::Point;
use occara::shape::{Face, Shape, ShapeHistory, ShapeOperation, SurfaceType};
use uuid::Uuid;

/// The share of the distance that shows whether the faces can move at all.
const TRIAL: f64 = 0.01;
/// Faces smaller than this many mm² count as gone.
const NO_AREA: f64 = 1e-7;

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
            self.warn(step, "With an offset of 0 mm this step changes nothing.");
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
        self.replace_solids(step, moves);
    }

    /// Puts the handle on the largest of `picked`, pointing out of the body for a `side` of 1 and into it for -1.
    /// It stays there also when the faces can't move that far.
    pub(super) fn preview_moved_faces(&mut self, step: Uuid, picked: &[Face], side: f64) {
        if self.preview_step != Some(step) {
            return;
        }
        let largest = picked
            .iter()
            .filter_map(|face| Some((face, face.area()?)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        self.preview.handle = largest
            .and_then(|(face, _)| sample(face))
            .map(|(origin, normal)| HandleAnchor::Arrow {
                origin,
                direction: normal.map(|n| n * side),
            });
    }
}

/// A point on `face` near its middle with the outward normal there.
fn sample(face: &Face) -> Option<([f64; 3], [f64; 3])> {
    let middle = face.centroid()?;
    let at = nearest_on(face, [middle.x(), middle.y(), middle.z()])?;
    let normal = face.normal_at(&Point::new(at[0], at[1], at[2]))?;
    Some((at, normal.get_components().into()))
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
    let error = match moved(solid, picks, distance, check_crossing) {
        Ok(moved) => return Ok(moved),
        Err(OffsetFaceError::Kernel) => OffsetFaceError::Kernel,
        Err(error) => return Err(error),
    };
    Err(if moved(solid, picks, distance * TRIAL, false).is_ok() {
        OffsetFaceError::TooFar
    } else {
        error
    })
}

/// `solid` with `picks` moved. The kernel moves every face it sees, the others by 0, and fails when one of those does not
/// come back, so then it only sees the ones around `picks`.
fn moved(
    solid: &Shape,
    picks: &[Shape],
    distance: f64,
    check_crossing: bool,
) -> Result<(ShapeOperation, Shape), OffsetFaceError> {
    let check = |operation| checked(operation, solid, picks, distance, check_crossing);
    match check(solid.offset_faces_op(picks, distance)) {
        Err(OffsetFaceError::Kernel) => check(solid.offset_patch_op(picks, distance)),
        whole => whole,
    }
}

/// What `operation` made of `solid` with `picks` moved, refused where a face is lost or turned inside out
/// or the result crosses itself, since the kernel hands out such solids as sound ones.
fn checked(
    operation: ShapeOperation,
    solid: &Shape,
    picks: &[Shape],
    distance: f64,
    check_crossing: bool,
) -> Result<(ShapeOperation, Shape), OffsetFaceError> {
    let made = operation.shape().map_err(|_| OffsetFaceError::Kernel)?;
    // The kernel's checks can crash on a solid without volume, so they run only on one with volume.
    let sound = made.solids().len() == 1
        && made.volume() > 0.0
        && made.shells_are_closed()
        && made.is_valid();
    if !sound {
        return Err(OffsetFaceError::Kernel);
    }
    let left: Vec<Shape> = made.faces().map(|f| Shape::from_face(&f)).collect();
    let corners = |face: &Shape| -> Vec<u64> {
        face.vertices()
            .map(|v| Shape::from_vertex(&v).identity_hash())
            .collect()
    };
    let around: Vec<u64> = picks.iter().flat_map(corners).collect();
    let (mut moved, mut followed) = (Vec::new(), Vec::new());
    let mut count = 0;
    for face in solid.faces() {
        count += 1;
        let old = Shape::from_face(&face);
        let images = operation.modified(&old);
        let [image] = images.as_slice() else {
            return Err(OffsetFaceError::Kernel);
        };
        let Some(new) = image.as_face().filter(|_| holds(&left, image)) else {
            return Err(OffsetFaceError::Kernel);
        };
        if new.area().is_none_or(|area| area < NO_AREA) {
            return Err(OffsetFaceError::Kernel);
        }
        let picked = holds(picks, &old);
        if !picked && !corners(&old).iter().any(|v| around.contains(v)) {
            continue;
        }
        if turned(&face, &new, if picked { distance } else { 0.0 }) {
            return Err(if picked {
                OffsetFaceError::RadiusGone
            } else {
                OffsetFaceError::Kernel
            });
        }
        if picked { &mut moved } else { &mut followed }.push(image.clone());
    }
    if count != left.len() {
        return Err(OffsetFaceError::Kernel);
    }
    moved.append(&mut followed);
    let crossing = check_crossing
        .then(|| crossing_pair(&moved, &left))
        .flatten();
    if let Some((face, other)) = crossing {
        return Err(OffsetFaceError::Crossing {
            face: look(&face),
            other: look(&other),
        });
    }
    Ok((operation, made))
}

/// What a message calls `face`.
fn look(face: &Shape) -> FaceLook {
    let Some(face) = face.as_face() else {
        return FaceLook::Curved;
    };
    match face.surface_type() {
        Some(SurfaceType::Plane { .. }) => {
            let [x, y, z] = sample(&face).map_or([0.0; 3], |(_, normal)| normal);
            [
                (x, FaceLook::Right),
                (-x, FaceLook::Left),
                (y, FaceLook::Back),
                (-y, FaceLook::Front),
                (z, FaceLook::Up),
                (-z, FaceLook::Down),
            ]
            .into_iter()
            .find(|(along, _)| *along > 1.0 - 1e-6)
            .map_or(FaceLook::Slanted, |(_, look)| look)
        }
        Some(SurfaceType::Cylinder { .. }) => FaceLook::Round,
        _ => FaceLook::Curved,
    }
}

/// Whether `new`, which `face` became when moved by `distance`, looks the other way, as a hole grown beyond its axis does.
fn turned(face: &Face, new: &Face, distance: f64) -> bool {
    let Some((at, n)) = sample(face) else {
        return false;
    };
    let to = Point::new(
        distance.mul_add(n[0], at[0]),
        distance.mul_add(n[1], at[1]),
        distance.mul_add(n[2], at[2]),
    );
    new.normal_at(&to).is_some_and(|normal| {
        let (x, y, z) = normal.get_components();
        x.mul_add(n[0], y.mul_add(n[1], z * n[2])) <= 0.0
    })
}
