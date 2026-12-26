//! What the steps that move faces of a body have in common.

use super::delete_face::holds;
use super::edge_feature::crossing_pair;
use super::preview::nearest_on;
use crate::step_error::FaceLook;
use occara::geom::Point;
use occara::shape::{Face, Shape, ShapeHistory, ShapeOperation, SurfaceType};

/// The share of a move that shows whether the faces can move at all.
pub(super) const TRIAL: f64 = 0.01;
/// Faces smaller than this many mm² count as gone.
const NO_AREA: f64 = 1e-7;

/// A point on a face near its middle with the outward normal there.
pub(super) type Sample = ([f64; 3], [f64; 3]);

/// What is wrong with a body whose faces moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flaw {
    /// The kernel gave no sound solid with every face in it.
    Unsound,
    /// A moved face looks the other way, as a hole closed beyond its axis does.
    InsideOut,
    Crossing {
        face: FaceLook,
        other: FaceLook,
    },
}

pub(super) fn sample(face: &Face) -> Option<Sample> {
    let middle = face.centroid()?;
    let at = nearest_on(face, [middle.x(), middle.y(), middle.z()])?;
    let normal = face.normal_at(&Point::new(at[0], at[1], at[2]))?;
    Some((at, normal.get_components().into()))
}

/// The sample of the largest of `faces`, where the handle of a step moving them stands.
pub(super) fn largest_sample(faces: &[Face]) -> Option<Sample> {
    faces
        .iter()
        .filter_map(|face| Some((face, face.area()?)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .and_then(|(face, _)| sample(face))
}

/// What `operation` makes of `solid` with `picks` moved, refused where a face is lost or turned inside out
/// or the result crosses itself, since the kernel hands out such solids as sound ones.
/// `carried` says where the move takes a sample of a picked face.
pub(super) fn moved(
    solid: &Shape,
    picks: &[Shape],
    operation: ShapeOperation,
    carried: impl Fn(Sample) -> Sample,
    check_crossing: bool,
) -> Result<(ShapeOperation, Shape), Flaw> {
    let made = operation.shape().map_err(|_| Flaw::Unsound)?;
    // The kernel's checks can crash on a solid without volume, so they run only on one with volume.
    let sound = made.solids().len() == 1
        && made.volume() > 0.0
        && made.shells_are_closed()
        && made.is_valid();
    if !sound {
        return Err(Flaw::Unsound);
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
            return Err(Flaw::Unsound);
        };
        let Some(new) = image.as_face().filter(|_| holds(&left, image)) else {
            return Err(Flaw::Unsound);
        };
        // An imported body may hold such small faces before the move.
        let is_gone = |face: &Face| face.area().is_none_or(|area| area < NO_AREA);
        if is_gone(&new) && !is_gone(&face) {
            return Err(Flaw::Unsound);
        }
        let picked = holds(picks, &old);
        if !picked && !corners(&old).iter().any(|v| around.contains(v)) {
            continue;
        }
        let expected = sample(&face).map(|at| if picked { carried(at) } else { at });
        if expected.is_some_and(|expected| looks_away(&new, expected)) {
            return Err(if picked {
                Flaw::InsideOut
            } else {
                Flaw::Unsound
            });
        }
        if picked { &mut moved } else { &mut followed }.push(image.clone());
    }
    if count != left.len() {
        return Err(Flaw::Unsound);
    }
    moved.append(&mut followed);
    let crossing = check_crossing
        .then(|| crossing_pair(&moved, &left))
        .flatten();
    if let Some((face, other)) = crossing {
        return Err(Flaw::Crossing {
            face: look(&face),
            other: look(&other),
        });
    }
    Ok((operation, made))
}

/// Whether `face` looks away from the normal of `expected` at its point.
fn looks_away(face: &Face, (at, n): Sample) -> bool {
    face.normal_at(&Point::new(at[0], at[1], at[2]))
        .is_some_and(|normal| {
            let (x, y, z) = normal.get_components();
            x.mul_add(n[0], y.mul_add(n[1], z * n[2])) <= 0.0
        })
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
