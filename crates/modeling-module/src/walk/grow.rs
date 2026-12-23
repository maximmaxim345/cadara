//! Solids grown by a distance on every side, checked since the kernel hands out broken ones as sound.

use super::edge_feature::round_down;
use super::preview::nearest_on;
use super::WalkState;
use crate::body::Body;
use crate::step_error::{CombineError, Length};
use occara::geom::Point;
use occara::shape::{Face, PointState, Shape, ShapeOperation, SurfaceType, Vertex};
use std::time::Duration;

/// The least distance in mm, below which the kernel's tolerance hides what it did.
const SMALLEST: f64 = 1e-3;
/// How many points beside the solid are checked at most, and at least on each face.
const MOST_POINTS: usize = 240;
const LEAST_ON_FACE: usize = 3;
/// How far beside the new faces the points lie, as a share of the distance.
const BESIDE: f64 = 0.1;
/// At most one in so many points may lie inside when moved out too far, as some do at inner corners.
const ONE_BEYOND_IN: usize = 4;
/// The smaller gaps tried to name one that works, as shares of the gap.
const TRIALS: [f64; 3] = [0.5, 0.25, 0.1];

/// `solid` with every face moved out by `distance` and its sharp edges still sharp, with the history from it.
/// `None` when the kernel can't make it.
pub(super) fn grown(solid: &Shape, distance: f64) -> Option<(ShapeOperation, Shape)> {
    let flat = solid
        .faces()
        .all(|face| matches!(face.surface_type(), Some(SurfaceType::Plane { .. })));
    // Only the second way closes a slot narrower than the growth, and only between flat faces.
    [false, true]
        .into_iter()
        .filter(|cross_all| !cross_all || flat)
        .find_map(|cross_all| {
            let growth = solid.grow_op(distance, cross_all);
            let made = growth.shape().ok()?;
            is_grown(solid, &made, distance).then_some((growth, made))
        })
}

/// Whether `made` is one sound solid holding everything nearer to `solid` than `distance`.
fn is_grown(solid: &Shape, made: &Shape, distance: f64) -> bool {
    // The kernel's checks can crash on a solid without volume, so they run only on one with volume.
    made.solids().len() == 1
        && made.volume() > solid.volume()
        && made.shells_are_closed()
        && made.is_valid()
        && covers(solid, made, distance)
        && made.self_intersects() == Some(false)
}

/// Whether points spread over `solid` lie inside `made` when moved out by a little less than `distance`,
/// and most of them outside when moved out by a little more.
fn covers(solid: &Shape, made: &Shape, distance: f64) -> bool {
    // Meshing writes into the shape, so it works on a copy.
    let Some((copy, mesh)) = solid.deep_copy().ok().and_then(|copy| {
        let (min, max) = copy.enclosing_box()?;
        let size = (0..3).map(|i| max[i] - min[i]).fold(0.0, f64::max);
        let mesh = copy.mesh_mapped(size * 0.01).ok()?;
        Some((copy, mesh))
    }) else {
        return false;
    };
    let faces: Vec<Face> = copy.faces().collect();
    let on_face = (MOST_POINTS / faces.len().max(1)).max(LEAST_ON_FACE);
    let mut inner = Vec::new();
    let mut outer = Vec::new();
    for (face, span) in faces.iter().zip(mesh.face_spans()) {
        let triangles: Vec<&[usize]> = mesh.indices()[span.start..span.start + span.count]
            .chunks(3)
            .collect();
        for triangle in triangles
            .iter()
            .step_by(triangles.len().div_ceil(on_face).max(1))
        {
            let middle = std::array::from_fn(|i| {
                triangle.iter().map(|v| mesh.vertices()[*v][i]).sum::<f64>() / 3.0
            });
            let Some(at) = nearest_on(face, middle) else {
                continue;
            };
            let Some(normal) = face.normal_at(&Point::new(at[0], at[1], at[2])) else {
                continue;
            };
            let normal: [f64; 3] = normal.get_components().into();
            let moved = |share: f64| -> [f64; 3] {
                std::array::from_fn(|i| (normal[i] * distance).mul_add(share, at[i]))
            };
            inner.push(moved(1.0 - BESIDE));
            outer.push(moved(1.0 + BESIDE));
        }
    }
    let held = |points: &[[f64; 3]]| -> Option<Vec<[f64; 3]>> {
        let states = made.classify_points(points, 1e-6)?;
        let inside = points
            .iter()
            .zip(states)
            .filter(|(_, state)| *state == PointState::Inside);
        Some(inside.map(|(at, _)| *at).collect())
    };
    if inner.is_empty() || held(&inner).is_none_or(|held| held.len() < inner.len()) {
        return false;
    }
    let few = |points: &[[f64; 3]]| points.len() * ONE_BEYOND_IN <= outer.len();
    held(&outer).is_some_and(|mut beyond| {
        if !few(&beyond) {
            // Between the windings of a spring they lie near the next one. Measuring that takes far longer.
            beyond.retain(|at| {
                Shape::from_vertex(&Vertex::from_point(&Point::new(at[0], at[1], at[2])))
                    .distance(&copy)
                    .is_none_or(|to| to.value > distance)
            });
        }
        few(&beyond)
    })
}

impl WalkState<'_> {
    /// Why `tool` can't grow by `gap`, which took `spent` to find out, with a smaller gap that works when one is found in time.
    pub(super) fn growth_error(&mut self, tool: &Body, gap: f64, spent: Duration) -> CombineError {
        let id = Box::new(tool.id.clone());
        let shells = tool
            .shape
            .solids()
            .iter()
            .map(|s| s.children().len())
            .sum::<usize>();
        if shells > 1 {
            return CombineError::GapHollow { tool: id };
        }
        let sources = self.sources;
        let started = sources.now();
        let budget = self.diagnosis_left;
        let mut trials = TRIALS
            .iter()
            .map(|share| round_down(gap * share))
            .filter(|trial| *trial >= SMALLEST);
        let error = loop {
            let Some(trial) = trials.next() else {
                break CombineError::GapKernel { tool: id };
            };
            // A smaller gap takes about as long as the one that failed.
            if sources.now().duration_since(started) + spent >= budget {
                break CombineError::GapUntried { tool: id };
            }
            if grown(&tool.shape, trial).is_some() {
                break CombineError::GapTooLarge {
                    tool: id,
                    works: Length::mm(trial),
                };
            }
        };
        self.diagnosis_left = budget.saturating_sub(sources.now().duration_since(started));
        error
    }
}
