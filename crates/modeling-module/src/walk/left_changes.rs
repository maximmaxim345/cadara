//! Which steps left a change in the body that later ones did not take back.
//!
//! Booleans of the whole body would tell, but on a body with many holes or a thread they take longer than all its
//! steps together. So this looks at a few points beside the faces a step made.

use super::cut_tools::points_on;
use super::WalkState;
use crate::operation::ModelingOperation;
use nalgebra::Vector3;
use occara::shape::{PointState, Shape};
use std::collections::HashMap;
use uuid::Uuid;

/// How far beside a face the bodies are looked at, in mm.
const BESIDE: f64 = 1e-3;

/// How many faces of a step are looked at, and how many points on each.
const MOST_FACES: usize = 2;
const FACE_POINTS: usize = 4;

/// The side of its faces a step changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Changes {
    /// It only cuts, so what it changed lies outside the faces it made.
    Outside,
    /// It only adds.
    Inside,
    Either,
    /// It keeps the faces of other steps, moved or reshaped, so it has none of its own to look for.
    Faces,
}

/// A point beside a face, and where it lies against the body now.
#[derive(Debug, Clone, Copy)]
struct Beside {
    at: [f64; 3],
    now: PointState,
}

impl WalkState<'_> {
    /// Which side of its faces the step of the snapshot at `index` changes.
    fn changes_of(&self, index: usize) -> Changes {
        let (id, after) = &self.snapshots[index];
        let Some(step) = self.steps.iter().find(|step| step.id == *id) else {
            return Changes::Either;
        };
        match &step.operation {
            ModelingOperation::Hole(_) => Changes::Outside,
            // These either add or cut.
            ModelingOperation::Extrude(_)
            | ModelingOperation::Revolve(_)
            | ModelingOperation::Sweep(_)
            | ModelingOperation::Loft(_)
            | ModelingOperation::Coil(_)
            | ModelingOperation::Gear(_)
            | ModelingOperation::Rib(_) => {
                if self.volume_of(after) < self.volume_of(&self.snapshots[index - 1].1) {
                    Changes::Outside
                } else {
                    Changes::Inside
                }
            }
            ModelingOperation::Move(_)
            | ModelingOperation::Combine(_)
            | ModelingOperation::Draft(_)
            | ModelingOperation::DeleteFace(_)
            | ModelingOperation::OffsetFace(_)
            | ModelingOperation::MoveFace(_)
            | ModelingOperation::Scale(_) => Changes::Faces,
            _ => Changes::Either,
        }
    }

    /// Those of the steps `between` whose change is in the body at `last` and still now, all of them places in the
    /// snapshots. Not a boss a later step cut away again, nor a hole another of them filled.
    ///
    /// Left out is a step the kernel can't tell this of, and one that left no face of its own, like a plug flush in a hole.
    pub(super) fn left_changes(&self, between: &[usize], last: usize) -> Vec<usize> {
        let Some(first) = between.first() else {
            return Vec::new();
        };
        let (start, end) = (&self.snapshots[first - 1].1, &self.snapshots[last].1);
        let sides = |index: usize| (&self.snapshots[index - 1].1, &self.snapshots[index].1);
        let mut own = self.own_faces(between);
        let mut looked_at: Vec<(usize, Changes, Vec<Beside>)> = between
            .iter()
            .map(|&index| {
                let changes = self.changes_of(index);
                let faces = if changes == Changes::Faces {
                    let (before, after) = sides(index);
                    smallest(only_in(after, before))
                } else {
                    let id = self.snapshots[index].0;
                    largest(own.remove(&id).unwrap_or_default())
                };
                (index, changes, points_beside(&faces, changes))
            })
            .collect();
        // All at once, as most of the time goes into the body and not into the points.
        let reshaped = looked_at.iter().any(|(_, c, _)| *c == Changes::Faces);
        if reshaped || last + 1 < self.snapshots.len() {
            // The points lie where a step left them, which a later one can have changed.
            let points = looked_at.iter().flat_map(|(.., points)| points);
            let mut at_end = states(end, points).unwrap_or_default().into_iter();
            for (.., points) in &mut looked_at {
                points.retain(|point| at_end.next() == Some(point.now));
            }
        }
        let points = looked_at.iter().flat_map(|(.., points)| points);
        let Some(at_start) = states(start, points) else {
            return Vec::new();
        };
        let mut at_start = at_start.into_iter();
        let mut earlier = Vec::new();
        let mut left = Vec::new();
        for (index, changes, points) in &looked_at {
            let (before, after) = sides(*index);
            let was: Vec<PointState> = at_start.by_ref().take(points.len()).collect();
            // The first step made the whole difference beside its faces, and so did one that only cuts or adds.
            let alone = index == first || matches!(changes, Changes::Outside | Changes::Inside);
            let is_left = alone && points.iter().zip(&was).any(|(p, was)| differ(*was, p.now))
                || index != first && changed(points, &was, before, &earlier) == Some(true)
                || *changes == Changes::Faces
                    && took_away((before, after), &earlier, (start, end)) == Some(true);
            if is_left {
                left.push(*index);
            }
            earlier.push((before, after));
        }
        left
    }

    /// The faces of the body that only one of the steps `between` made, by that step. One it shares with another step
    /// was there before, as the floor under a boss that was cut away.
    fn own_faces(&self, between: &[usize]) -> HashMap<Uuid, Vec<Shape>> {
        let mut own: HashMap<Uuid, Vec<Shape>> = between
            .iter()
            .map(|index| (self.snapshots[*index].0, Vec::new()))
            .collect();
        for face in self.body.faces() {
            let face = Shape::from_face(&face);
            if let [name, others @ ..] = self.names.names_of(&face).as_slice() {
                if others.iter().all(|other| other.step == name.step) {
                    if let Some(faces) = own.get_mut(&name.step) {
                        faces.push(face);
                    }
                }
            }
        }
        own
    }
}

/// Whether two points lie on different sides of a face, `false` where the kernel can't tell.
const fn differ(one: PointState, other: PointState) -> bool {
    matches!(
        (one, other),
        (PointState::Inside, PointState::Outside) | (PointState::Outside, PointState::Inside)
    )
}

fn states<'a>(
    shape: &Shape,
    points: impl IntoIterator<Item = &'a Beside>,
) -> Option<Vec<PointState>> {
    let points: Vec<[f64; 3]> = points.into_iter().map(|point| point.at).collect();
    if points.is_empty() {
        return Some(Vec::new());
    }
    shape.classify_points(&points, 1e-7)
}

/// Whether one of `points`, which lay `at_start` before the `earlier` steps, was not yet where it is now `before` the
/// step, and none of the `earlier` steps changed it. `None` when the kernel can't tell.
fn changed(
    points: &[Beside],
    at_start: &[PointState],
    before: &Shape,
    earlier: &[(&Shape, &Shape)],
) -> Option<bool> {
    let was = states(before, points)?;
    let moved = points.iter().zip(at_start.iter().zip(was));
    let mut moved: Vec<(Beside, bool)> = moved
        .filter(|(point, (_, was))| differ(*was, point.now))
        .map(|(point, (start, was))| (*point, *start == was))
        .collect();
    if moved.iter().any(|(_, as_at_start)| *as_at_start) {
        return Some(true);
    }
    for (before, after) in earlier {
        if moved.is_empty() {
            break;
        }
        let points = || moved.iter().map(|(point, _)| point);
        let (was, is) = (states(before, points())?, states(after, points())?);
        let mut same = was.iter().zip(&is).map(|(was, is)| was == is);
        moved.retain(|_| same.next() == Some(true));
    }
    Some(!moved.is_empty())
}

/// Whether what changed from `before` to `after` is still in the body at the `end`, looking beside the faces that are
/// gone, as the wall of a deleted hole. `start` is the body before the `earlier` steps. `None` when the kernel can't tell.
fn took_away(
    (before, after): (&Shape, &Shape),
    earlier: &[(&Shape, &Shape)],
    (start, end): (&Shape, &Shape),
) -> Option<bool> {
    let mut points = points_beside(&smallest(only_in(before, after)), Changes::Either);
    let mut now = states(after, &points)?
        .into_iter()
        .zip(states(end, &points)?);
    points.retain_mut(|point| {
        now.next().is_some_and(|(now, at_end)| {
            point.now = now;
            now == at_end
        })
    });
    changed(&points, &states(start, &points)?, before, earlier)
}

fn size(face: &Shape) -> f64 {
    face.enclosing_box().map_or(0.0, |(low, high)| {
        (Vector3::from(high) - Vector3::from(low)).norm()
    })
}

/// The largest of `faces`, as the kernel can lose a sliver.
fn largest(mut faces: Vec<Shape>) -> Vec<Shape> {
    faces.sort_by(|a, b| size(b).total_cmp(&size(a)));
    faces.truncate(MOST_FACES);
    faces
}

/// The smallest of `faces`. The large ones around a change lie mostly where nothing changed.
fn smallest(mut faces: Vec<Shape>) -> Vec<Shape> {
    faces.sort_by(|a, b| size(a).total_cmp(&size(b)));
    faces.truncate(MOST_FACES);
    faces
}

/// The faces of `shape` that `other` doesn't have.
fn only_in(shape: &Shape, other: &Shape) -> Vec<Shape> {
    let faces = |shape: &Shape| shape.faces().map(|face| Shape::from_face(&face));
    let mut known: HashMap<u64, Vec<Shape>> = HashMap::new();
    for face in faces(other) {
        known.entry(face.identity_hash()).or_default().push(face);
    }
    faces(shape)
        .filter(|face| {
            let alike = known.get(&face.identity_hash());
            !alike.is_some_and(|alike| alike.iter().any(|other| other.is_same(face)))
        })
        .collect()
}

/// Points beside each of `faces`, on the side that `changes`.
fn points_beside(faces: &[Shape], changes: Changes) -> Vec<Beside> {
    let mut points = Vec::new();
    for face in faces {
        for (at, normal) in points_on(face, FACE_POINTS, size(face) * 0.02).unwrap_or_default() {
            let beside = |side: f64| std::array::from_fn(|i| normal[i].mul_add(side, at[i]));
            if changes != Changes::Inside {
                points.push(Beside {
                    at: beside(BESIDE),
                    now: PointState::Outside,
                });
            }
            if changes != Changes::Outside {
                points.push(Beside {
                    at: beside(-BESIDE),
                    now: PointState::Inside,
                });
            }
        }
    }
    points
}
