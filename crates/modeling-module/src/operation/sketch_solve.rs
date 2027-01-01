//! Mapping between the sketch data model and the constraint solver.

use super::sketch::{
    axis_ends, projected_point_ids, DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint,
    SketchEntity, SketchPoint, ORIGIN, X_AXIS, Y_AXIS,
};
use crate::operation::sketch_curves::{add_curve, add_moved_curve};
use crate::operation::sketch_freedom::{
    behind_motions, nudge, rigid_groups, slide, together, Moving, SketchFreedom, NUDGES,
};
use crate::operation::sketch_offset::{OffsetCurve, OffsetPoint};
use crate::operation::sketch_pattern::{linear_instance, row_counts, PatternKind, SketchPattern};
use crate::operation::sketch_placement::{Derived, Group};
use crate::operation::sketch_polygon::{polygon_part, PolygonFit, PolygonPart, SketchPolygon};
use crate::operation::sketch_spline::{back_end, carry_arms, moved_ovals};
use crate::operation::Operation;
use sketch_solver::math;
use sketch_solver::{
    Constraint, ConstraintState, Contact, CurveHandle, Ellipse, Kept, Plan, PointHandle,
    ScalarHandle, SolveStatus, Swap, System, Touched,
};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI};
use std::sync::{Arc, Mutex, PoisonError};
use uuid::Uuid;

/// Positions and radii after solving, which the UI commits as `MovePoint` and `SetCircleRadius` changes.
#[derive(Debug, Clone, PartialEq)]
pub struct SolvedSketch {
    pub status: SolveStatus,
    /// Constraint coverage, present when the solve converged.
    pub state: Option<ConstraintState>,
    pub positions: Vec<(Uuid, Point2D)>,
    /// Solved radii of circles and ellipses, see [`SketchEntity::saved_radius`].
    pub radii: Vec<(Uuid, f64)>,
}

/// Line endpoints as solver handles, `None` when the entity is not a line or
/// references missing points.
fn line_handles(
    sketch: &Sketch,
    points: &HashMap<Uuid, PointHandle>,
    id: Uuid,
) -> Option<(PointHandle, PointHandle)> {
    let SketchEntity::Line { start, end } = sketch.entity(id)? else {
        return None;
    };
    Some((*points.get(&start)?, *points.get(&end)?))
}

/// Center and radius scalar of a circle or arc entity.
fn round_handles(
    sketch: &Sketch,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    id: Uuid,
) -> Option<(PointHandle, ScalarHandle)> {
    let (_, entity) = sketch.entities.iter().find(|(i, _)| *i == id)?;
    let center = match entity {
        SketchEntity::Circle { center, .. } | SketchEntity::Arc { center, .. } => center,
        SketchEntity::Line { .. }
        | SketchEntity::Spline { .. }
        | SketchEntity::Curve(_)
        | SketchEntity::Text(_)
        | SketchEntity::Ellipse { .. }
        | SketchEntity::EllipticalArc { .. }
        | SketchEntity::Projected { .. } => return None,
    };
    Some((*points.get(center)?, *scalars.get(&id)?))
}

/// An ellipse or the one an elliptical arc lies on.
fn oval_handles(
    sketch: &Sketch,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    id: Uuid,
) -> Option<Ellipse> {
    let (_, entity) = sketch.entities.iter().find(|(i, _)| *i == id)?;
    let oval = entity.oval()?;
    Some(Ellipse {
        center: *points.get(&oval.center)?,
        major: *points.get(&oval.major)?,
        minor: *scalars.get(&id)?,
    })
}

/// A sketch as solver variables and constraints.
#[derive(Debug, Clone)]
struct Translated {
    sys: System,
    points: HashMap<Uuid, PointHandle>,
    /// Radius scalar of every circle and arc, of every ellipse the one beside its axis point, and the length of the other side of every arm that has its own.
    scalars: HashMap<Uuid, ScalarHandle>,
    /// The solver constraint index of each translated sketch constraint, in sketch order.
    constraints: Vec<(Uuid, usize)>,
    /// What the Fixes hold, which a solve leaves exactly there.
    held: Solution,
}

#[allow(clippy::too_many_lines, reason = "one arm per entity kind")]
fn translate(sketch: &Sketch, fixed_radii: &HashSet<Uuid>) -> Translated {
    translate_from(sketch, fixed_radii, sketch, &[])
}

/// [`translate`], each Fix holding its geometry where `stored` has it.
#[allow(clippy::too_many_lines, reason = "one arm per entity kind")]
fn translate_from(
    sketch: &Sketch,
    fixed_radii: &HashSet<Uuid>,
    stored: &Sketch,
    changes: &[SketchChange],
) -> Translated {
    let mut sys = System::new();
    let mut points: HashMap<Uuid, PointHandle> = HashMap::new();
    let mut scalars: HashMap<Uuid, ScalarHandle> = HashMap::new();
    points.insert(ORIGIN, sys.add_fixed_point(0.0, 0.0));
    for (id, pos) in axis_ends() {
        points.insert(id, sys.add_fixed_point(pos.x, pos.y));
    }

    let mut copies: HashSet<Uuid> = sketch
        .pattern_copies()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    copies.extend(sketch.turned_corners());
    for (id, p) in sketch.points.iter().filter(|(id, _)| !copies.contains(id)) {
        let handle = if p.fixed {
            sys.add_fixed_point(p.pos.x, p.pos.y)
        } else {
            sys.add_point(p.pos.x, p.pos.y)
        };
        points.insert(*id, handle);
    }

    // What is copied may lie on a curve of any size, so the sizes come first.
    let held = still_circles(sketch);
    let sized: Vec<(Uuid, &SketchEntity)> = sketch
        .entities
        .iter()
        .filter(|(id, _)| !copies.contains(id))
        .map(|(id, entity)| (*id, entity))
        .collect();
    for (id, entity) in &sized {
        let is_held = fixed_radii.contains(id) || held.contains(id);
        if let Some((size, is_fixed)) = size_of(sketch, *id, entity, is_held) {
            let scalar = if is_fixed {
                sys.add_fixed_scalar(size)
            } else {
                sys.add_scalar(size)
            };
            scalars.insert(*id, scalar);
        }
    }
    translate_pattern_scalars(sketch, &mut sys, &mut scalars);
    translate_derived_points(sketch, &mut sys, &mut points, &scalars);
    for (id, entity) in sized {
        tie_ends(sketch, id, entity, &points, &scalars, &mut sys);
    }
    tie_polygon_circles(sketch, &points, &scalars, &held, &mut sys);
    // Copies of a pattern whose references have no position yet hold still.
    for (id, p) in &sketch.points {
        points
            .entry(*id)
            .or_insert_with(|| sys.add_fixed_point(p.pos.x, p.pos.y));
    }

    // Nothing else reads these lengths, so they only count as free sizes.
    for (arm, length) in sketch.other_sides() {
        if !copies.contains(&arm) {
            scalars.insert(arm, sys.add_scalar(length));
        }
    }

    // Constraints referencing missing ids are skipped, data may be mid-edit.
    let mut constraints = Vec::new();
    let mut curves = HashMap::new();
    let mut held: Solution = (vec![], vec![]);
    for (id, constraint) in sketch
        .constraints
        .iter()
        .filter(|(id, _)| !sketch.is_driven(*id))
    {
        let index = sys.constraint_count();
        if let SketchConstraint::Fix { geometry } = constraint {
            hold(stored, *geometry, &points, &scalars, &mut sys, &mut held);
        } else {
            let new_tangent = matches!(constraint, SketchConstraint::Tangent { .. })
                && changes.iter().any(|change| {
                    matches!(change, SketchChange::AddConstraint { id: added, .. } if added == id)
                });
            translate_constraint(
                sketch,
                &points,
                &scalars,
                &mut curves,
                constraint,
                new_tangent,
                &mut sys,
            );
        }
        if sys.constraint_count() > index {
            constraints.push((*id, index));
        }
    }
    Translated {
        sys,
        points,
        scalars,
        constraints,
        held,
    }
}

/// The radius `entity` has in the solver and whether it stays, as it does with `is_held`. `None` for one without a radius.
fn size_of(sketch: &Sketch, id: Uuid, entity: &SketchEntity, is_held: bool) -> Option<(f64, bool)> {
    let projected = |center: Uuid| center == projected_point_ids(id)[2];
    match *entity {
        SketchEntity::Circle { center, radius } => Some((radius, projected(center) || is_held)),
        SketchEntity::Arc { center, start, .. } => {
            let (c, s) = (
                sketch.point_position(center)?,
                sketch.point_position(start)?,
            );
            Some((s.distance(c), projected(center)))
        }
        SketchEntity::Ellipse { center, minor, .. }
        | SketchEntity::EllipticalArc { center, minor, .. } => {
            Some((minor, projected(center) || is_held))
        }
        // A spline is worked out from its points and arms and a text from its line, which carry everything the solver moves.
        SketchEntity::Line { .. }
        | SketchEntity::Spline { .. }
        | SketchEntity::Curve(_)
        | SketchEntity::Text(_)
        | SketchEntity::Projected { .. } => None,
    }
}

/// Holds the ends of an arc or elliptical arc on it.
fn tie_ends(
    sketch: &Sketch,
    id: Uuid,
    entity: &SketchEntity,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    sys: &mut System,
) {
    match *entity {
        SketchEntity::Arc { center, start, end } if center != projected_point_ids(id)[2] => {
            if let (Some(&radius), Some(&center), Some(&start), Some(&end)) = (
                scalars.get(&id),
                points.get(&center),
                points.get(&start),
                points.get(&end),
            ) {
                for point in [start, end] {
                    sys.constrain(Constraint::PointAtRadius {
                        center,
                        point,
                        radius,
                    });
                }
            }
        }
        SketchEntity::Ellipse { center, .. } | SketchEntity::EllipticalArc { center, .. }
            if center != projected_point_ids(id)[2] =>
        {
            let Some(ellipse) = oval_handles(sketch, points, scalars, id) else {
                return;
            };
            for end in sketch.end_points(id).into_iter().flatten() {
                if let Some(&point) = points.get(&end) {
                    sys.constrain(Constraint::PointOnEllipse { point, ellipse });
                }
            }
        }
        _ => {}
    }
}

/// Holds the points of `geometry`, the radius it is saved with and the arms of a spline as `stored` has them, noting them in `held`.
fn hold(
    stored: &Sketch,
    geometry: Uuid,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    sys: &mut System,
    held: &mut Solution,
) {
    let at: Vec<(Uuid, Point2D)> = stored
        .fixed_points(geometry)
        .into_iter()
        .filter(|id| points.contains_key(id))
        .filter_map(|id| Some((id, stored.point_position(id)?)))
        .collect();
    let radii: Vec<(Uuid, f64)> = stored
        .entity(geometry)
        .and_then(|entity| entity.saved_radius())
        .map(|radius| (geometry, radius))
        .into_iter()
        .chain(stored.sides_of(geometry))
        .filter(|(id, _)| scalars.contains_key(id))
        .collect();
    if !at.is_empty() {
        sys.constrain(Constraint::Held {
            points: at.iter().map(|(id, p)| (points[id], (p.x, p.y))).collect(),
            scalars: radii.iter().map(|(id, r)| (scalars[id], *r)).collect(),
        });
    }
    held.0.extend(at);
    held.1.extend(radii);
}

/// Whether constraint `id` holds with everything where it is.
pub(super) fn is_met(sketch: &Sketch, id: Uuid) -> bool {
    /// The most a constraint is off after a solve, seen by one that reads the positions again.
    const NEAR: f64 = 1e-7;
    let mut still = sketch.clone();
    still.constraints.retain(|(c, _)| *c == id);
    for (_, point) in &mut still.points {
        point.fixed = true;
    }
    let sizes = still.entities.iter().map(|(id, _)| *id).collect();
    let mut sys = translate(&still, &sizes).sys;
    // With nothing free the solver takes any sketch as solved, so it gets a number nothing reads.
    sys.add_scalar(0.0);
    sys.solve().residual < NEAR
}

/// The constraints of `sketch` that over define it, see [`System::conflicts`], among those `blamed` takes, automatic ones leaving a smallest set first.
fn conflicts(
    sketch: &Sketch,
    changes: &[SketchChange],
    blamed: impl Fn(Uuid) -> bool,
) -> Vec<Uuid> {
    let translated = translate_from(sketch, &HashSet::new(), sketch, changes);
    let index = |translated: &Translated, id: Uuid| {
        translated
            .constraints
            .iter()
            .find(|(c, _)| *c == id)
            .map(|(_, index)| *index)
    };
    let mut swaps = Vec::new();
    for (holder, without, mut tangents) in touch_holders(sketch) {
        // A tangent along a spline adds points of its own, so its two forms don't share their handles.
        tangents.retain(|id| !runs_along_curve(sketch, *id));
        // Both translations add the same points and radii in the same order, so the form's handles hold here.
        let alone = translate_from(&without, &HashSet::new(), &without, changes);
        for tangent in tangents {
            if let (Some(dropped), Some(at), Some(other)) = (
                index(&translated, holder),
                index(&translated, tangent),
                index(&alone, tangent),
            ) {
                swaps.push(Swap {
                    dropped,
                    index: at,
                    form: alone.sys.constraint(other).clone(),
                });
            }
        }
    }
    let mut candidates: Vec<(Uuid, usize)> = translated
        .constraints
        .iter()
        .copied()
        .filter(|(id, _)| blamed(*id))
        .collect();
    candidates.sort_by_key(|(id, _)| !sketch.is_automatic(*id));
    let indices: Vec<usize> = candidates.iter().map(|(_, index)| *index).collect();
    let found = translated.sys.conflicts(&indices, &swaps);
    translated
        .constraints
        .into_iter()
        .filter(|(_, index)| found.contains(index))
        .map(|(id, _)| id)
        .collect()
}

/// Whether `id` is a Tangent held at a place of a curve that [`add_curve`] adds.
fn runs_along_curve(sketch: &Sketch, id: Uuid) -> bool {
    let oval = |id: Uuid| sketch.entity(id).is_some_and(|e| e.oval().is_some());
    let line = |id: Uuid| matches!(sketch.entity(id), Some(SketchEntity::Line { .. }));
    sketch.constraints.iter().any(|(i, c)| match *c {
        SketchConstraint::Tangent { a, b, .. } if *i == id => {
            sketch.is_free_curve(a)
                || sketch.is_free_curve(b)
                || (oval(a) && !line(b))
                || (oval(b) && !line(a))
        }
        _ => false,
    })
}

/// The constraints a Tangent finds the point its curves touch at through, each with the sketch without it and the Tangents whose touch it changes.
fn touch_holders(sketch: &Sketch) -> Vec<(Uuid, Sketch, Vec<Uuid>)> {
    let tangents: Vec<(Uuid, Uuid, Uuid)> = sketch
        .constraints
        .iter()
        .filter_map(|(id, c)| match *c {
            SketchConstraint::Tangent { a, b, .. } => Some((*id, a, b)),
            _ => None,
        })
        .collect();
    if tangents.is_empty() {
        return vec![];
    }
    let touches = |sketch: &Sketch| -> Vec<Option<Uuid>> {
        tangents
            .iter()
            .map(|&(_, a, b)| touch_point(sketch, a, b))
            .collect()
    };
    let touching = touches(sketch);
    sketch
        .constraints
        .iter()
        .filter(|(id, c)| {
            matches!(
                c,
                SketchConstraint::Coincident { .. }
                    | SketchConstraint::PointOnEntity { .. }
                    | SketchConstraint::Midpoint { .. }
            ) && !sketch.is_driven(*id)
        })
        .filter_map(|(id, _)| {
            let mut without = sketch.clone();
            without.constraints.retain(|(c, _)| c != id);
            let changed: Vec<Uuid> = touches(&without)
                .into_iter()
                .zip(&touching)
                .zip(&tangents)
                .filter(|((after, before), _)| after != *before)
                .map(|(_, &(tangent, _, _))| tangent)
                .collect();
            (!changed.is_empty()).then_some((*id, without, changed))
        })
        .collect()
}

/// The circles of the polygons that hold still, since placing them would move what they are placed from.
fn still_circles(sketch: &Sketch) -> HashSet<Uuid> {
    if !sketch.settles {
        return HashSet::new();
    }
    let order = sketch.placement_order();
    let still = order.groups().flat_map(|group| match group {
        Group::Circle { items, .. } => items.as_slice(),
        Group::One(_) | Group::Woven { .. } => &[],
    });
    still
        .filter_map(|item| match item {
            Derived::Polygon(id) => Some(polygon_part(*id, PolygonPart::Circle)),
            Derived::Pattern(_) => None,
        })
        .collect()
}

/// Adds the points of every polygon and pattern in the order the sketch places them.
fn translate_derived_points(
    sketch: &Sketch,
    sys: &mut System,
    points: &mut HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
) {
    if !sketch.settles {
        // Corners come before each pattern copying them, and once more after for polygons centered on the last one's copies.
        for (id, pattern) in sketch.copying_patterns() {
            translate_polygon_corners(sketch, sys, points);
            translate_pattern_points(sketch, *id, pattern, sys, points);
        }
        translate_polygon_corners(sketch, sys, points);
        for (id, pattern) in sketch.copying_patterns() {
            translate_offset_points(sketch, *id, pattern, sys, points, scalars);
        }
        return;
    }
    let add =
        |derived: Derived, sys: &mut System, points: &mut HashMap<Uuid, PointHandle>| match derived
        {
            Derived::Polygon(id) => {
                if let Some(polygon) = sketch.polygon(id) {
                    translate_corners(id, *polygon, sys, points);
                }
            }
            Derived::Pattern(id) => {
                if let Some(pattern) = sketch.pattern(id) {
                    translate_pattern_points(sketch, id, pattern, sys, points);
                    translate_offset_points(sketch, id, pattern, sys, points, scalars);
                }
            }
        };
    for group in sketch.placement_order().groups() {
        match group {
            Group::One(derived) => add(*derived, sys, points),
            Group::Woven { items, passes } => {
                for _ in 0..*passes {
                    for derived in items {
                        add(*derived, sys, points);
                    }
                }
            }
            // Placing it would move what it is placed from, so it holds still.
            Group::Circle { items, .. } => {
                for id in items.iter().flat_map(|item| sketch.points_made_by(*item)) {
                    if let Some(at) = sketch.point_position(id) {
                        points.insert(id, sys.add_fixed_point(at.x, at.y));
                    }
                }
            }
        }
    }
}

/// Adds the copy points of a pattern as points computed from their sources.
fn translate_pattern_points(
    sketch: &Sketch,
    pattern_id: Uuid,
    pattern: &SketchPattern,
    sys: &mut System,
    points: &mut HashMap<Uuid, PointHandle>,
) {
    let sources = pattern.copied_points(sketch);
    let copy = |source: Uuid, index: u32| pattern.copy_id(pattern_id, source, index);
    match &pattern.kind {
        PatternKind::Linear { first, second } => {
            let Some(along) = line_handles(sketch, points, first.direction) else {
                return;
            };
            let across = match second {
                Some(row) => match line_handles(sketch, points, row.direction) {
                    Some(handles) => Some((handles, row.spacing)),
                    None => return,
                },
                None => None,
            };
            let (columns, rows) = row_counts(first, second.as_ref());
            for i in 0..columns {
                for j in 0..rows {
                    for (source, point) in &sources {
                        let Some(&base) = points.get(point) else {
                            continue;
                        };
                        let handle = match (j, across) {
                            (0, _) if i == 0 => continue,
                            (0, _) => {
                                sys.add_translated_point(base, along, f64::from(i) * first.spacing)
                            }
                            (_, Some((line, spacing))) => {
                                let row_start = if i == 0 {
                                    base
                                } else {
                                    points[&copy(*source, i)]
                                };
                                sys.add_translated_point(row_start, line, f64::from(j) * spacing)
                            }
                            (_, None) => continue,
                        };
                        points.insert(copy(*source, linear_instance(i, j)), handle);
                    }
                }
            }
        }
        PatternKind::Circular {
            center,
            count,
            angle,
            spread,
        } => {
            let Some(&center) = points.get(center) else {
                return;
            };
            let step = PatternKind::circular_step(*count, *angle, *spread);
            for index in pattern.kind.instances() {
                for (source, point) in &sources {
                    if let Some(&base) = points.get(point) {
                        let handle = sys.add_rotated_point(base, center, f64::from(index) * step);
                        points.insert(copy(*source, index), handle);
                    }
                }
            }
        }
        PatternKind::Mirror { axis } => {
            let Some(axis) = line_handles(sketch, points, *axis) else {
                return;
            };
            for (source, point) in &sources {
                if let Some(&base) = points.get(point) {
                    points.insert(copy(*source, 1), sys.add_mirrored_point(base, axis));
                }
            }
        }
        PatternKind::Offset { .. } => {}
    }
}

/// Adds the copy points of an offset, after the polygon corners its sources may end on.
fn translate_offset_points(
    sketch: &Sketch,
    pattern_id: Uuid,
    pattern: &SketchPattern,
    sys: &mut System,
    points: &mut HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
) {
    let Some(plan) = pattern.offset_plan(sketch) else {
        return;
    };
    for (source, def) in &plan.points {
        if let Some(handle) = offset_handle(sketch, sys, points, scalars, *def) {
            points.insert(pattern.copy_id(pattern_id, *source, 1), handle);
        }
    }
}

/// Adds the corners after the first of every polygon not placed yet as corner 0 turned about the center.
fn translate_polygon_corners(
    sketch: &Sketch,
    sys: &mut System,
    points: &mut HashMap<Uuid, PointHandle>,
) {
    for (id, polygon) in &sketch.polygons {
        if !points.contains_key(&polygon_part(*id, PolygonPart::Corner(1))) {
            translate_corners(*id, *polygon, sys, points);
        }
    }
}

/// Adds the corners after the first of polygon `id`, once its center and first corner have a place.
fn translate_corners(
    id: Uuid,
    polygon: SketchPolygon,
    sys: &mut System,
    points: &mut HashMap<Uuid, PointHandle>,
) {
    let first = polygon_part(id, PolygonPart::Corner(0));
    let (Some(&center), Some(&base)) = (points.get(&polygon.center), points.get(&first)) else {
        return;
    };
    for k in 1..polygon.sides {
        let handle = sys.add_rotated_point(base, center, f64::from(k) * polygon.step());
        points.insert(polygon_part(id, PolygonPart::Corner(k)), handle);
    }
}

/// Gives each pattern copy the radius scalar of its source, offset copies that radius plus their offset.
fn translate_pattern_scalars(
    sketch: &Sketch,
    sys: &mut System,
    scalars: &mut HashMap<Uuid, ScalarHandle>,
) {
    for (pattern_id, pattern) in sketch.copying_patterns() {
        let radii = pattern
            .offset_plan(sketch)
            .map_or_else(Vec::new, |plan| plan.radii);
        for index in pattern.kind.instances() {
            for source in &pattern.sources {
                if let Some(&scalar) = scalars.get(source) {
                    let delta = radii.iter().find(|(id, _)| id == source);
                    let copy = delta.map_or(scalar, |(_, d)| sys.add_offset_scalar(scalar, *d));
                    scalars.insert(pattern.copy_id(*pattern_id, *source, index), copy);
                }
            }
        }
    }
}

/// Ties each polygon's circle to its corners: through corner 0, or touching side 0. Those that hold
/// still, `held`, lie where their center was before it moved.
fn tie_polygon_circles(
    sketch: &Sketch,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    held: &HashSet<Uuid>,
    sys: &mut System,
) {
    for (id, polygon) in &sketch.polygons {
        if held.contains(&polygon_part(*id, PolygonPart::Circle)) {
            continue;
        }
        let corner = |k| {
            points
                .get(&polygon_part(*id, PolygonPart::Corner(k)))
                .copied()
        };
        let (Some(&center), Some(&radius), Some(c0), Some(c1)) = (
            points.get(&polygon.center),
            scalars.get(&polygon_part(*id, PolygonPart::Circle)),
            corner(0),
            corner(1 % polygon.sides.max(1)),
        ) else {
            continue;
        };
        sys.constrain(match polygon.fit {
            PolygonFit::Inscribed => Constraint::PointAtRadius {
                center,
                point: c0,
                radius,
            },
            PolygonFit::Circumscribed => Constraint::TangentLineCircle {
                a: c0,
                b: c1,
                center,
                radius,
            },
        });
    }
}

/// The computed point of an offset copy, `None` while a point it reads has no handle.
fn offset_handle(
    sketch: &Sketch,
    sys: &mut System,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    def: OffsetPoint,
) -> Option<PointHandle> {
    let handle = |id: Uuid| points.get(&id).copied();
    let mut curve = |c: OffsetCurve| {
        Some(match c {
            OffsetCurve::Line { a, b, distance } => sketch_solver::OffsetCurve::Line {
                a: handle(a)?,
                b: handle(b)?,
                distance,
            },
            OffsetCurve::Circle {
                center,
                through,
                delta,
            } => sketch_solver::OffsetCurve::Circle {
                center: handle(center)?,
                through: handle(through)?,
                delta,
            },
            OffsetCurve::Free {
                curve,
                distance,
                end,
            } => sketch_solver::OffsetCurve::Free {
                curve: add_moved_curve(sketch, points, scalars, (curve, distance), sys)?,
                end,
            },
        })
    };
    Some(match def {
        OffsetPoint::Line {
            base,
            line,
            distance,
        } => sys.add_line_offset_point(handle(base)?, (handle(line.0)?, handle(line.1)?), distance),
        OffsetPoint::Radial {
            base,
            center,
            delta,
        } => sys.add_radial_offset_point(handle(base)?, handle(center)?, delta),
        OffsetPoint::Corner {
            near,
            first,
            second,
        } => {
            let (first, second) = (curve(first)?, curve(second)?);
            sys.add_corner_point(handle(near)?, first, second)
        }
        OffsetPoint::End {
            curve,
            distance,
            end,
        } => {
            let moved = add_moved_curve(sketch, points, scalars, (curve, distance), sys)?;
            sys.add_contact(moved, Contact::End(end)).0
        }
    })
}

/// Solves the sketch, pulling a point toward a drag target when given.
#[must_use]
pub fn solve_sketch(sketch: &Sketch, drag: Option<(Uuid, Point2D)>) -> SolvedSketch {
    solve_changed(sketch, drag, &[])
}

fn solve_changed(
    sketch: &Sketch,
    drag: Option<(Uuid, Point2D)>,
    changes: &[SketchChange],
) -> SolvedSketch {
    let mut translated = translate_from(sketch, &HashSet::new(), sketch, changes);
    if let Some((id, target)) = drag {
        if let Some(&p) = translated.points.get(&id) {
            translated.sys.constrain(Constraint::Drag {
                p,
                target: (target.x, target.y),
                weight: 0.05,
            });
        }
    }

    let result = translated.sys.solve();
    let state = (result.status == SolveStatus::Converged)
        .then(|| translated.sys.analyze())
        .flatten();
    let (mut positions, mut radii) = read_solution(sketch, &translated);
    if result.status == SolveStatus::Converged {
        let pulled: Vec<Uuid> = drag.iter().map(|(id, _)| *id).collect();
        carry(sketch, &pulled, &mut positions, &mut radii);
    }
    SolvedSketch {
        status: result.status,
        state,
        positions,
        radii,
    }
}

/// Moves arms and ellipses along with their points like [`carry_arms`], then puts what is held on such a curve back onto it.
fn carry(
    sketch: &Sketch,
    pulled: &[Uuid],
    positions: &mut Vec<(Uuid, Point2D)>,
    radii: &mut Vec<(Uuid, f64)>,
) {
    let solved = positions.clone();
    carry_arms(sketch, pulled, positions);
    if *positions == solved {
        return;
    }
    let bends = |id: Uuid| {
        sketch.is_free_curve(id) || sketch.entity(id).is_some_and(|e| e.oval().is_some())
    };
    let held = sketch
        .constraints
        .iter()
        .filter(|(id, _)| !sketch.is_driven(*id))
        .flat_map(|(_, c)| match *c {
            SketchConstraint::PointOnEntity { entity, .. } => vec![entity],
            SketchConstraint::Tangent { a, b, .. } => vec![a, b],
            _ => vec![],
        })
        .filter(|id| bends(*id));
    let mut shapes: HashSet<Uuid> = held.collect();
    // The solver may change the width of an ellipse to move it, but it moves whole.
    let mut sizes: Vec<(Uuid, f64)> = radii.clone();
    for oval in moved_ovals(sketch, pulled) {
        let went = solved.iter().find(|(id, _)| *id == oval.center);
        if went.is_none_or(|(_, to)| sketch.point_position(oval.center) == Some(*to)) {
            continue;
        }
        shapes.insert(oval.id);
        if let Some((_, size)) = sizes.iter_mut().find(|(id, _)| *id == oval.id) {
            *size = oval.minor;
        }
    }
    if shapes.is_empty() {
        return;
    }
    let mut still = sketch.clone();
    apply_solution(
        &mut still,
        &SolvedSketch {
            status: SolveStatus::Converged,
            state: None,
            positions: positions.clone(),
            radii: sizes,
        },
    );
    let points: HashSet<Uuid> = shapes
        .iter()
        .filter_map(|id| still.entity(*id))
        .flat_map(|e| e.points())
        .collect();
    // What is held on the curves gives way first, then the curves do.
    for rigid in [true, false] {
        let mut still = still.clone();
        for (id, p) in &mut still.points {
            p.fixed |= pulled.contains(id) || (rigid && points.contains(id));
        }
        let fixed = if rigid {
            shapes.clone()
        } else {
            HashSet::new()
        };
        let mut translated = translate(&still, &fixed);
        // With nothing free the solver takes any sketch as solved, so it gets a number nothing reads.
        translated.sys.add_scalar(0.0);
        if translated.sys.solve().status == SolveStatus::Converged {
            (*positions, *radii) = read_solution(&still, &translated);
            return;
        }
    }
    // Where the arms leave no place for it, the curve bends as the solver had it.
    *positions = solved;
}

/// Solves after a typed value, keeping line offsets and radii where the nearest shape stalls or turns a line.
#[must_use]
pub fn solve_typed(sketch: &Sketch) -> SolvedSketch {
    let plain = solve_sketch(sketch, None);
    let turned = turned_lines(sketch, &plain);
    let settled = plain.status == SolveStatus::Converged && turned == 0;
    if settled || plain.status == SolveStatus::TooLarge {
        return plain;
    }
    let mut translated = translate(sketch, &HashSet::new());
    let kept: Vec<Kept> = sketch
        .entities
        .iter()
        .filter_map(|(id, _)| {
            line_handles(sketch, &translated.points, *id)
                .map(|(a, b)| Kept::Offset(a, b))
                .or_else(|| translated.scalars.get(id).map(|s| Kept::Scalar(*s)))
        })
        .collect();
    if translated.sys.solve_keeping(&kept).status != SolveStatus::Converged {
        return plain;
    }
    let (mut positions, mut radii) = read_solution(sketch, &translated);
    carry(sketch, &[], &mut positions, &mut radii);
    let shaped = SolvedSketch {
        status: SolveStatus::Converged,
        state: translated.sys.analyze(),
        positions,
        radii,
    };
    if plain.status == SolveStatus::Converged && turned_lines(sketch, &shaped) >= turned {
        return plain;
    }
    shaped
}

/// Solves with every polygon's size held, else like [`solve_sketch`].
fn solve_polygons(sketch: &Sketch) -> SolvedSketch {
    let circles: HashSet<Uuid> = sketch
        .polygons
        .iter()
        .map(|(id, _)| polygon_part(*id, PolygonPart::Circle))
        .collect();
    let mut translated = translate(sketch, &circles);
    if circles.is_empty() || translated.sys.solve().status != SolveStatus::Converged {
        return solve_sketch(sketch, None);
    }
    let (mut positions, mut radii) = read_solution(sketch, &translated);
    carry(sketch, &[], &mut positions, &mut radii);
    SolvedSketch {
        status: SolveStatus::Converged,
        state: None,
        positions,
        radii,
    }
}

/// How many lines of `sketch` collapse or turn more than 45 degrees.
fn turned_lines(sketch: &Sketch, solved: &SolvedSketch) -> usize {
    let after: HashMap<Uuid, Point2D> = solved.positions.iter().copied().collect();
    sketch
        .entities
        .iter()
        .filter_map(|(_, entity)| match entity {
            SketchEntity::Line { start, end } => Some((*start, *end)),
            _ => None,
        })
        .filter(|(start, end)| {
            let (Some(from), Some(to), Some(new_from), Some(new_to)) = (
                sketch.point_position(*start),
                sketch.point_position(*end),
                after.get(start),
                after.get(end),
            ) else {
                return false;
            };
            let old = (to.x - from.x, to.y - from.y);
            let new = (new_to.x - new_from.x, new_to.y - new_from.y);
            math::mul_add(old.0, new.0, old.1 * new.1)
                <= FRAC_1_SQRT_2 * math::hypot(old.0, old.1) * math::hypot(new.0, new.1)
        })
        .count()
}

/// What a curve can be tangent to besides another curve.
enum Partner {
    Straight((PointHandle, PointHandle)),
    Round((PointHandle, ScalarHandle)),
}

use Partner::{Round, Straight};

/// Holds `curve` tangent to `partner`, at the point `touch` when they share one, else wherever they touch.
fn tangent_along(
    sys: &mut System,
    curve: CurveHandle,
    partner: Option<Partner>,
    touch: Option<PointHandle>,
) {
    let constraint = match (partner, touch) {
        (Some(Straight(b)), Some(touch)) => {
            let a = sys.add_contact(curve, Contact::Nearest(touch));
            Constraint::Parallel { a, b }
        }
        (Some(Round((center, _))), Some(touch)) => {
            let a = sys.add_contact(curve, Contact::Nearest(touch));
            let b = (center, touch);
            Constraint::Perpendicular { a, b }
        }
        (Some(Straight((a, b))), None) => {
            let touching = sys.touching_line(curve, a, b);
            let contact = sys.add_contact(curve, touching);
            let other = Touched::Line(a, b);
            Constraint::Touch { contact, other }
        }
        (Some(Round((center, radius))), None) => {
            let touching = sys.touching_circle(curve, center, radius);
            let contact = sys.add_contact(curve, touching);
            let other = Touched::Circle { center, radius };
            Constraint::Touch { contact, other }
        }
        (None, _) => return,
    };
    sys.constrain(constraint);
}

/// Holds two curves tangent to each other, at the point `touch` when they share one, else wherever they touch.
fn tangent_curves(sys: &mut System, curves: [CurveHandle; 2], touch: Option<PointHandle>) {
    let [a, b] = curves;
    if let Some(touch) = touch {
        let [a, b] = curves.map(|curve| sys.add_contact(curve, Contact::Nearest(touch)));
        sys.constrain(Constraint::Parallel { a, b });
        return;
    }
    let [on_a, on_b] = sys.touching(a, b);
    let (contact, (at, ahead)) = (sys.add_contact(a, on_a), sys.add_contact(b, on_b));
    let other = Touched::Contact(at, ahead);
    sys.constrain(Constraint::Touch { contact, other });
}

/// The curve of `id` in `sys`, added by [`add_curve`] the first time and kept in `curves`, so all held on it share the work of placing it.
fn curve_handle(
    sketch: &Sketch,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    curves: &mut HashMap<Uuid, CurveHandle>,
    id: Uuid,
    sys: &mut System,
) -> Option<CurveHandle> {
    if let Some(curve) = curves.get(&id) {
        return Some(*curve);
    }
    let curve = add_curve(sketch, points, scalars, id, sys)?;
    curves.insert(id, curve);
    Some(curve)
}

#[allow(clippy::too_many_lines, reason = "one arm per constraint kind")]
fn translate_constraint(
    sketch: &Sketch,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    curves: &mut HashMap<Uuid, CurveHandle>,
    constraint: &SketchConstraint,
    new_tangent: bool,
    sys: &mut System,
) {
    let point = |id: &Uuid| points.get(id).copied();
    let line = |id: Uuid| line_handles(sketch, points, id);
    let round = |id: Uuid| round_handles(sketch, points, scalars, id);
    let oval = |id: Uuid| oval_handles(sketch, points, scalars, id);
    let center = |id: Uuid| round(id).map(|(c, _)| c).or_else(|| Some(oval(id)?.center));
    match *constraint {
        SketchConstraint::Coincident { a, b } => {
            if let (Some(a), Some(b)) = (point(&a), point(&b)) {
                sys.constrain(Constraint::Coincident(a, b));
            }
        }
        SketchConstraint::Horizontal { line: id } => {
            if let Some((a, b)) = line(id) {
                sys.constrain(Constraint::Horizontal(a, b));
            }
        }
        SketchConstraint::Vertical { line: id } => {
            if let Some((a, b)) = line(id) {
                sys.constrain(Constraint::Vertical(a, b));
            }
        }
        SketchConstraint::HorizontalPoints { a, b } => {
            if let (Some(a), Some(b)) = (point(&a), point(&b)) {
                sys.constrain(Constraint::Horizontal(a, b));
            }
        }
        SketchConstraint::VerticalPoints { a, b } => {
            if let (Some(a), Some(b)) = (point(&a), point(&b)) {
                sys.constrain(Constraint::Vertical(a, b));
            }
        }
        SketchConstraint::Distance { a, b, value, axis } => {
            if let (Some(a), Some(b)) = (point(&a), point(&b)) {
                let ((ax, ay), (bx, by)) = (sys.point(a), sys.point(b));
                // Keeps the points in their current order so the residual stays smooth.
                sys.constrain(match axis {
                    DistanceAxis::Aligned => Constraint::Distance(a, b, value),
                    DistanceAxis::Horizontal => {
                        Constraint::HorizontalDistance(a, b, value.copysign(bx - ax))
                    }
                    DistanceAxis::Vertical => {
                        Constraint::VerticalDistance(a, b, value.copysign(by - ay))
                    }
                });
            }
        }
        SketchConstraint::PointLineDistance {
            point: p,
            line: l,
            value,
        } => {
            if let (Some(point), Some((a, b))) = (point(&p), line(l)) {
                let ((ax, ay), (bx, by), (px, py)) = (sys.point(a), sys.point(b), sys.point(point));
                let side = math::mul_add(bx - ax, py - ay, -((by - ay) * (px - ax)));
                // Keeps the point on its current side so the residual stays smooth.
                let value = value.copysign(side);
                sys.constrain(Constraint::PointLineDistance { point, a, b, value });
            }
        }
        SketchConstraint::Radius { entity, value } => {
            if let Some(&scalar) = scalars.get(&entity) {
                sys.constrain(Constraint::ScalarValue(scalar, value));
            }
        }
        SketchConstraint::ArmLength { arm, value } => {
            if let Some(&scalar) = scalars.get(&arm) {
                sys.constrain(Constraint::ScalarValue(scalar, value));
            }
        }
        SketchConstraint::Parallel { a, b } => {
            if let (Some(a), Some(b)) = (line(a), line(b)) {
                sys.constrain(Constraint::Parallel { a, b });
            }
        }
        SketchConstraint::Collinear { a, b } => {
            if let (Some(a), Some(b)) = (line(a), line(b)) {
                sys.constrain(Constraint::Collinear { a, b });
            }
        }
        SketchConstraint::Perpendicular { a, b } => {
            if let (Some(a), Some(b)) = (line(a), line(b)) {
                sys.constrain(Constraint::Perpendicular { a, b });
            }
        }
        SketchConstraint::Angle {
            a,
            b,
            radians,
            reversed,
        } => {
            if let (Some(a), Some((b0, b1))) = (line(a), line(b)) {
                let b = if reversed { (b1, b0) } else { (b0, b1) };
                sys.constrain(Constraint::Angle { a, b, radians });
            }
        }
        SketchConstraint::EqualLength { a, b } => {
            if let (Some(a), Some(b)) = (line(a), line(b)) {
                sys.constrain(Constraint::EqualLength { a, b });
            }
        }
        SketchConstraint::EqualDistance { a, b } => {
            if let (Some(a0), Some(a1), Some(b0), Some(b1)) =
                (point(&a[0]), point(&a[1]), point(&b[0]), point(&b[1]))
            {
                sys.constrain(Constraint::EqualLength {
                    a: (a0, a1),
                    b: (b0, b1),
                });
            }
        }
        SketchConstraint::Tangent { a, b, internal } => {
            // The distance form loses rank exactly at a touch on a shared point.
            let touch = touch_point(sketch, a, b).and_then(|id| point(&id));
            if let Some((ellipse, (a, b))) = oval(a).zip(line(b)).or_else(|| oval(b).zip(line(a))) {
                sys.constrain(touch.map_or(
                    Constraint::TangentLineEllipse { a, b, ellipse },
                    |point| Constraint::AlongEllipse {
                        a,
                        b,
                        point,
                        ellipse,
                    },
                ));
                return;
            }
            let curves = [a, b].map(|id| curve_handle(sketch, points, scalars, curves, id, sys));
            if curves.iter().any(Option::is_some) {
                let other = |id: Uuid| line(id).map(Straight).or_else(|| round(id).map(Round));
                match curves {
                    [Some(a), Some(b)] => tangent_curves(sys, [a, b], touch),
                    [Some(curve), None] => tangent_along(sys, curve, other(b), touch),
                    [None, Some(curve)] => tangent_along(sys, curve, other(a), touch),
                    [None, None] => {}
                }
                return;
            }
            match (line(a), round(a), line(b), round(b)) {
                (Some(l), _, _, Some((center, radius)))
                | (_, Some((center, radius)), Some(l), _) => {
                    sys.constrain(touch.map_or(
                        Constraint::TangentLineCircle {
                            a: l.0,
                            b: l.1,
                            center,
                            radius,
                        },
                        |p| {
                            let ((cx, cy), (px, py)) = (sys.point(center), sys.point(p));
                            let ((ax, ay), (bx, by)) = (sys.point(l.0), sys.point(l.1));
                            let turn = math::mul_add(px - cx, by - ay, -(py - cy) * (bx - ax));
                            // The line keeps the side it runs to, so a solve never folds it back over the curve.
                            if turn.abs() > 0.0 {
                                Constraint::Angle {
                                    a: (center, p),
                                    b: l,
                                    radians: FRAC_PI_2.copysign(turn),
                                }
                            } else {
                                Constraint::Perpendicular {
                                    a: l,
                                    b: (center, p),
                                }
                            }
                        },
                    ));
                }
                (_, Some((c1, r1)), _, Some((c2, r2))) => {
                    sys.constrain(touch.map_or(
                        Constraint::TangentCircles {
                            c1,
                            r1,
                            c2,
                            r2,
                            internal,
                        },
                        |p| {
                            let ((ax, ay), (bx, by)) = (sys.point(c1), sys.point(c2));
                            let (px, py) = sys.point(p);
                            let side = math::mul_add(px - ax, px - bx, (py - ay) * (py - by));
                            // A new Tangent chooses the side. Older sketches can have the
                            // other side in their stored positions and must keep solving there.
                            if new_tangent || side.abs() > 0.0 {
                                let inside = if new_tangent { internal } else { side > 0.0 };
                                Constraint::Angle {
                                    a: (c1, p),
                                    b: (c2, p),
                                    radians: if inside { 0.0 } else { PI },
                                }
                            } else {
                                Constraint::Parallel {
                                    a: (c1, p),
                                    b: (c2, p),
                                }
                            }
                        },
                    ));
                }
                // Another device may name two lines or a curve that is gone.
                _ => {}
            }
        }
        SketchConstraint::PointOnEntity { point: p, entity } => {
            let Some(p) = point(&p) else { return };
            if let Some((a, b)) = line(entity) {
                sys.constrain(Constraint::PointOnLine { point: p, a, b });
            } else if let Some((center, radius)) = round(entity) {
                sys.constrain(Constraint::PointAtRadius {
                    center,
                    point: p,
                    radius,
                });
            } else if let Some(ellipse) = oval(entity) {
                sys.constrain(Constraint::PointOnEllipse { point: p, ellipse });
            } else if let Some(curve) = curve_handle(sketch, points, scalars, curves, entity, sys) {
                // On the line along the curve at the place nearest to it, so the point is held to the curve and slides along.
                let (a, b) = sys.add_contact(curve, Contact::Nearest(p));
                sys.constrain(Constraint::PointOnLine { point: p, a, b });
            }
        }
        SketchConstraint::Symmetric { a, b, axis } => {
            if let (Some(p), Some(q), Some((la, lb))) = (point(&a), point(&b), line(axis)) {
                sys.constrain(Constraint::Symmetric { p, q, a: la, b: lb });
            }
        }
        SketchConstraint::Concentric { a, b } => {
            if let (Some(a), Some(b)) = (center(a), center(b)) {
                sys.constrain(Constraint::Coincident(a, b));
            }
        }
        SketchConstraint::EqualRadius { a, b } => {
            // Two pieces of one ellipse share the axis that ends at a point, this keeps the other.
            let radius = |id: Uuid| {
                let across = || oval(id).map(|ellipse| ellipse.minor);
                round(id).map(|(_, radius)| radius).or_else(across)
            };
            if let (Some(a), Some(b)) = (radius(a), radius(b)) {
                sys.constrain(Constraint::EqualScalar(a, b));
            }
        }
        SketchConstraint::Midpoint { point: p, line: id } => {
            if let (Some(p), Some((a, b))) = (point(&p), line(id)) {
                sys.constrain(Constraint::Midpoint { p, a, b });
            }
        }
        SketchConstraint::MidpointBetween { point: p, a, b } => {
            if let (Some(p), Some(a), Some(b)) = (point(&p), point(&a), point(&b)) {
                sys.constrain(Constraint::Midpoint { p, a, b });
            }
        }
        SketchConstraint::Fix { .. } => {
            debug_assert!(false, "`translate_from` holds fixed geometry");
        }
    }
}

/// The first line joining these two points, in either direction.
#[must_use]
pub fn line_between(sketch: &Sketch, a: Uuid, b: Uuid) -> Option<Uuid> {
    sketch.entities.iter().find_map(|(id, entity)| {
        let SketchEntity::Line { start, end } = *entity else {
            return None;
        };
        ((start, end) == (a, b) || (start, end) == (b, a)).then_some(*id)
    })
}

/// Whether two circles or arcs of different size touch from inside at a
/// shared point, or one lies inside the other when they have no shared point.
///
/// Of equal size only an arc running on where the other ends does.
#[must_use]
pub fn touches_inside(sketch: &Sketch, a: Uuid, b: Uuid) -> bool {
    let circle = |id| {
        let entity = sketch.entity(id)?;
        let center = sketch.point_position(entity.center()?)?;
        let radius = match entity {
            SketchEntity::Circle { radius, .. } => radius,
            SketchEntity::Arc { start, .. } => center.distance(sketch.point_position(start)?),
            _ => return None,
        };
        Some((center, radius))
    };
    let (Some((ca, ra)), Some((cb, rb))) = (circle(a), circle(b)) else {
        return false;
    };
    let gap = (ra - rb).abs();
    let tolerance = 1e-6 * ra.max(rb);
    if gap <= tolerance && !runs_on(sketch, a, b) {
        return false;
    }
    touch_point(sketch, a, b)
        .and_then(|p| sketch.point_position(p))
        .map_or_else(
            || ca.distance(cb) <= gap + tolerance,
            |p| math::mul_add(p.x - ca.x, p.x - cb.x, (p.y - ca.y) * (p.y - cb.y)) > 0.0,
        )
}

/// Whether one of two arcs starts at the point they touch in and the other ends there.
fn runs_on(sketch: &Sketch, a: Uuid, b: Uuid) -> bool {
    let ends = |id| match sketch.entity(id)? {
        SketchEntity::Arc { start, end, .. } => Some((start, end)),
        _ => None,
    };
    let (Some((a_start, a_end)), Some((b_start, b_end))) = (ends(a), ends(b)) else {
        return false;
    };
    sketch.joined_points(a_end, b_start) || sketch.joined_points(b_end, a_start)
}

/// A point on both curves: an end of each, a point held on one, or points made coincident.
#[must_use]
pub fn touch_point(sketch: &Sketch, a: Uuid, b: Uuid) -> Option<Uuid> {
    let mut parent: HashMap<Uuid, Uuid> = HashMap::new();
    let root = |parent: &HashMap<Uuid, Uuid>, mut id: Uuid| {
        while let Some(&next) = parent.get(&id) {
            id = next;
        }
        id
    };
    let mut held: Vec<(Uuid, Uuid)> = vec![(ORIGIN, X_AXIS), (ORIGIN, Y_AXIS)];
    for (_, constraint) in sketch
        .constraints
        .iter()
        .filter(|(id, _)| !sketch.is_driven(*id))
    {
        match *constraint {
            SketchConstraint::Coincident { a, b } => {
                let (a, b) = (root(&parent, a), root(&parent, b));
                if a != b {
                    parent.insert(a, b);
                }
            }
            SketchConstraint::PointOnEntity { point, entity }
            | SketchConstraint::Midpoint {
                point,
                line: entity,
            } => held.push((point, entity)),
            _ => {}
        }
    }
    let on = |curve: Uuid| {
        sketch
            .end_points(curve)
            .into_iter()
            .flatten()
            .chain(held.iter().filter(|(_, e)| *e == curve).map(|(p, _)| *p))
            .collect::<Vec<_>>()
    };
    let on_b: Vec<Uuid> = on(b).into_iter().map(|p| root(&parent, p)).collect();
    on(a)
        .into_iter()
        .find(|p| on_b.contains(&root(&parent, *p)))
}

/// What adding constraints would do to a sketch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Addition {
    /// Every constraint takes freedom away.
    Constrains,
    /// A constraint follows from the others and takes no freedom away.
    Implied,
    /// A constraint contradicts these existing constraints.
    Conflicts(Vec<Uuid>),
    /// The sketch already contradicts itself.
    Inconsistent,
    /// Solving the sketch with them takes more than [`sketch_solver::MAX_WORK`].
    TooLarge,
}

/// What a sketch that takes more work to solve than [`sketch_solver::MAX_WORK`] says.
pub const TOO_LARGE_TO_SOLVE: &str =
    "This sketch is too large to solve. Split it into several sketches.";

/// Solves the sketch and returns `MovePoint`s for the converged positions.
#[must_use]
pub fn converged_moves(sketch: &Sketch) -> Vec<SketchChange> {
    edit_moves(sketch, &[])
}

/// The solve of an edit before its positions are stored, including the side of each new Tangent.
pub(super) fn edit_moves(sketch: &Sketch, changes: &[SketchChange]) -> Vec<SketchChange> {
    moves(sketch, plain(sketch, changes))
}

/// Like [`converged_moves`], but turning polygons onto the constraints of their sides rather than resizing them where it can, as after a side count change.
#[must_use]
pub fn polygon_moves(sketch: &Sketch) -> Vec<SketchChange> {
    moves(sketch, solve_polygons(sketch))
}

/// Like [`converged_moves`], solving with [`solve_typed`].
#[must_use]
pub fn typed_moves(sketch: &Sketch) -> Vec<SketchChange> {
    moves(sketch, solve_typed(sketch))
}

fn moves(sketch: &Sketch, solved: SolvedSketch) -> Vec<SketchChange> {
    if solved.status != SolveStatus::Converged {
        return Vec::new();
    }
    // Copies are placed from their sources, so only the sources move.
    let mut copies: HashSet<Uuid> = sketch
        .pattern_copies()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    copies.extend(sketch.turned_corners());
    let stored: HashMap<Uuid, Point2D> = sketch.points.iter().map(|(id, p)| (*id, p.pos)).collect();
    let moves = solved
        .positions
        .into_iter()
        .filter(|(id, pos)| {
            !copies.contains(id) && stored.get(id).is_some_and(|p| p.distance(*pos) > 1e-12)
        })
        .map(|(id, pos)| SketchChange::MovePoint { id, pos });
    let radii = solved
        .radii
        .into_iter()
        .filter(|(id, radius)| {
            !copies.contains(id)
                && sketch.entities.iter().any(|(i, e)| {
                    i == id && e.saved_radius().is_some_and(|r| (r - radius).abs() > 1e-12)
                })
        })
        .map(|(id, radius)| SketchChange::SetCircleRadius { id, radius });
    moves.chain(radii).collect()
}

/// Writes a solve's positions and radii into the sketch at once, placing the pattern copies from them.
pub fn apply_solution(sketch: &mut Sketch, solved: &SolvedSketch) {
    move_to(sketch, &solved.positions, &solved.radii);
}

/// Writes point positions and radii into the sketch at once, placing the pattern copies from them.
pub fn move_to(sketch: &mut Sketch, positions: &[(Uuid, Point2D)], radii: &[(Uuid, f64)]) {
    let before = sketch.clone();
    move_from(sketch, positions, radii, &before);
}

/// Like [`apply_solution`], for the sketch the walk or a drag shows of `stored`, from where what is
/// placed from itself is placed.
pub fn apply_solution_from(sketch: &mut Sketch, solved: &SolvedSketch, stored: &Sketch) {
    move_from(sketch, &solved.positions, &solved.radii, stored);
}

fn move_from(
    sketch: &mut Sketch,
    positions: &[(Uuid, Point2D)],
    radii: &[(Uuid, f64)],
    stored: &Sketch,
) {
    let mut copies: HashSet<Uuid> = sketch
        .pattern_copies()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    copies.extend(sketch.turned_corners());
    let positions: HashMap<Uuid, Point2D> = positions.iter().copied().collect();
    let radii: HashMap<Uuid, f64> = radii.iter().copied().collect();
    for (id, point) in &mut sketch.points {
        if let Some(pos) = positions.get(id).filter(|_| !copies.contains(id)) {
            point.pos = *pos;
        }
    }
    for (id, entity) in &mut sketch.entities {
        if let (Some(radius), Some(solved)) = (entity.saved_radius_mut(), radii.get(id)) {
            *radius = *solved;
        }
    }
    sketch.place_derived(stored);
}

fn plain(sketch: &Sketch, changes: &[SketchChange]) -> SolvedSketch {
    solve_changed(sketch, None, changes)
}

/// Why the degrees of freedom left in a sketch are not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unsolved {
    Contradicts,
    TooLarge,
}

/// Degrees of freedom left.
const fn freedom(solved: &SolvedSketch) -> Result<usize, Unsolved> {
    match (solved.status, solved.state) {
        (SolveStatus::Converged, Some(ConstraintState::UnderConstrained { dof })) => Ok(dof),
        (SolveStatus::Converged, Some(_)) => Ok(0),
        (SolveStatus::Inconsistent, _) => Err(Unsolved::Contradicts),
        (SolveStatus::Converged, None) | (SolveStatus::TooLarge, _) => Err(Unsolved::TooLarge),
    }
}

/// What adding constraints does to the degrees of freedom of a sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trial {
    Constrains,
    Implied,
    Conflicts,
    Inconsistent,
    TooLarge,
}

/// How adding `changes` one after another affects the degrees of freedom, solving with `solve`.
fn trial(
    sketch: &Sketch,
    changes: &[SketchChange],
    solve: fn(&Sketch, &[SketchChange]) -> SolvedSketch,
) -> Trial {
    let mut left = match freedom(&solve(sketch, &[])) {
        Ok(left) => left,
        Err(Unsolved::Contradicts) => return Trial::Inconsistent,
        Err(Unsolved::TooLarge) => return Trial::TooLarge,
    };
    let mut trial = sketch.clone();
    for change in changes {
        trial.apply_change(change.clone());
        match freedom(&solve(&trial, changes)) {
            Err(Unsolved::Contradicts) => return Trial::Conflicts,
            Err(Unsolved::TooLarge) => return Trial::TooLarge,
            Ok(next) if next >= left => return Trial::Implied,
            Ok(next) => left = next,
        }
    }
    Trial::Constrains
}

/// Whether each of `changes`, added one after another, takes freedom from the sketch.
#[must_use]
pub fn constrains(sketch: &Sketch, changes: &[SketchChange]) -> bool {
    trial(sketch, changes, plain) == Trial::Constrains
}

/// Whether one of `changes`, added one after another, follows from the constraints before it.
#[must_use]
pub fn implied(sketch: &Sketch, changes: &[SketchChange]) -> bool {
    trial(sketch, changes, plain) == Trial::Implied
}

/// `changes` without those that follow from the sketch and the changes kept before them, and whether a kept one contradicts the sketch, which [`classify_addition`] then reports. Every kept change takes freedom when none contradicts.
#[must_use]
pub fn taking_freedom(sketch: &Sketch, changes: Vec<SketchChange>) -> (Vec<SketchChange>, bool) {
    let Ok(mut left) = freedom(&plain(sketch, &[])) else {
        return (changes, true);
    };
    let mut trial = sketch.clone();
    let mut kept = vec![];
    let mut contradicts = false;
    for change in changes {
        let mut next = trial.clone();
        next.apply_change(change.clone());
        kept.push(change);
        match freedom(&plain(&next, &kept)) {
            Ok(after) if after >= left => {
                kept.pop();
                continue;
            }
            Ok(after) => left = after,
            Err(_) => contradicts = true,
        }
        trial = next;
    }
    (kept, contradicts)
}

/// A minimal set of automatic constraints that, with the user constraints, make `changes` take no freedom from `sketch`. Empty when the user constraints alone do.
#[must_use]
pub fn implying_automatic(sketch: &Sketch, changes: &[SketchChange]) -> Vec<Uuid> {
    let seeds: Vec<Uuid> = changes
        .iter()
        .filter_map(|change| match change {
            SketchChange::AddConstraint { constraint, .. } => Some(constraint.refs()),
            _ => None,
        })
        .flatten()
        .collect();
    // Only the geometry the changes touch can hold them.
    let sketch = &connected(sketch, &seeds);
    let takes_none = |kept: &[Uuid]| {
        let mut base = sketch.clone();
        base.constraints
            .retain(|(id, _)| !sketch.is_automatic(*id) || kept.contains(id));
        let mut added = base.clone();
        for change in changes {
            added.apply_change(change.clone());
        }
        matches!(
            (freedom(&plain(&base, &[])), freedom(&plain(&added, changes))),
            (Ok(before), Ok(after)) if after >= before
        )
    };
    let automatic: Vec<Uuid> = sketch
        .constraints
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| sketch.is_automatic(*id))
        .collect();
    if takes_none(&[]) || !takes_none(&automatic) {
        return vec![];
    }
    let mut kept = automatic.clone();
    for id in &automatic {
        let without: Vec<Uuid> = kept.iter().copied().filter(|k| k != id).collect();
        if takes_none(&without) {
            kept = without;
        }
    }
    kept
}

/// Classifies adding `changes`, naming the constraints a contradiction comes from.
#[must_use]
pub fn classify_addition(sketch: &Sketch, changes: &[SketchChange]) -> Addition {
    let sketch = &*sketch.with_anchors_as_fixes();
    match trial(sketch, changes, plain) {
        Trial::Constrains => Addition::Constrains,
        Trial::Implied => Addition::Implied,
        Trial::Inconsistent => Addition::Inconsistent,
        Trial::TooLarge => Addition::TooLarge,
        Trial::Conflicts => {
            let mut added = sketch.clone();
            for change in changes {
                added.apply_change(change.clone());
            }
            let (ids, seeds): (Vec<Uuid>, Vec<Vec<Uuid>>) = changes
                .iter()
                .filter_map(|change| match change {
                    SketchChange::AddConstraint { id, constraint } => {
                        Some((*id, constraint.refs()))
                    }
                    _ => None,
                })
                .unzip();
            // Repeats elsewhere in the sketch are no part of what the changes conflict with.
            let near = connected(&added, &seeds.concat());
            let added = if !ids.is_empty()
                && ids
                    .iter()
                    .all(|id| near.constraints.iter().any(|(c, _)| c == id))
            {
                near
            } else {
                added
            };
            Addition::Conflicts(conflicts(&added, changes, |id| {
                sketch.constraints.iter().any(|(i, _)| *i == id) && !sketch.is_driven(id)
            }))
        }
    }
}

/// Like [`classify_addition`] for a dimension with a typed value, solving with [`solve_typed`].
#[must_use]
pub fn classify_typed(sketch: &Sketch, changes: &[SketchChange]) -> Addition {
    if trial(sketch, changes, |sketch, _| solve_typed(sketch)) == Trial::Constrains {
        Addition::Constrains
    } else {
        classify_addition(sketch, changes)
    }
}

/// The variable geometry of a sketch in groups joined through entities, patterns and constraints.
struct Groups {
    variable: HashSet<Uuid>,
    parent: HashMap<Uuid, Uuid>,
}

impl Groups {
    /// Groups `sketch`, joining through the constraints `joins` takes.
    fn new(sketch: &Sketch, joins: impl Fn(Uuid, &SketchConstraint) -> bool) -> Self {
        let variable: HashSet<Uuid> = sketch
            .points
            .iter()
            .filter(|(_, p)| !p.fixed)
            .map(|(id, _)| *id)
            .chain(
                sketch
                    .entities
                    .iter()
                    .filter(|(_, e)| {
                        !matches!(e, SketchEntity::Projected { .. } | SketchEntity::Curve(_))
                    })
                    .map(|(id, _)| *id),
            )
            .collect();
        let parent = variable.iter().map(|id| (*id, *id)).collect();
        let mut groups = Self { variable, parent };
        for (id, entity) in &sketch.entities {
            groups.join(std::iter::once(*id).chain(entity.points()));
        }
        for (id, constraint) in &sketch.constraints {
            if joins(*id, constraint) {
                groups.join(constraint.refs());
            }
        }
        let copies = sketch.pattern_copies();
        for (pattern_id, pattern) in &sketch.patterns {
            let mut ids = pattern.sources.clone();
            ids.extend(pattern.source_points(sketch));
            ids.extend(
                copies
                    .iter()
                    .filter(|(_, copy)| copy.pattern == *pattern_id)
                    .map(|(id, _)| *id),
            );
            match &pattern.kind {
                PatternKind::Mirror { axis } => ids.push(*axis),
                PatternKind::Linear { first, second } => {
                    ids.push(first.direction);
                    ids.extend(second.iter().map(|row| row.direction));
                }
                PatternKind::Circular { center, .. } => ids.push(*center),
                PatternKind::Offset { .. } => {}
            }
            groups.join(ids);
        }
        for (id, polygon) in &sketch.polygons {
            groups.join(polygon.parts(*id).into_iter().map(|(part, _)| part));
        }
        groups
    }

    fn join(&mut self, ids: impl IntoIterator<Item = Uuid>) {
        let mut first = None;
        for mut id in ids {
            let Some(root) = self.root(id) else { continue };
            let first = *first.get_or_insert(root);
            // Points the whole chain at the root, so chains stay short however many joins there are.
            while let Some(next) = self.parent.insert(id, first).filter(|next| *next != id) {
                id = next;
            }
        }
    }

    /// The representative of `id`'s group, `None` for geometry that never moves.
    fn root(&self, id: Uuid) -> Option<Uuid> {
        if !self.variable.contains(&id) {
            return None;
        }
        let mut at = id;
        while self.parent[&at] != at {
            at = self.parent[&at];
        }
        Some(at)
    }
}

/// The geometry of `sketch` that `seeds` connect to through entities,
/// constraints and patterns, with every fixed point and projected edge.
fn connected(sketch: &Sketch, seeds: &[Uuid]) -> Sketch {
    let groups = Groups::new(sketch, |_, _| true);
    let roots: HashSet<Uuid> = seeds.iter().filter_map(|id| groups.root(*id)).collect();
    let inside = |id: &Uuid| groups.root(*id).is_some_and(|r| roots.contains(&r));
    let projected = sketch.projected_points();
    let mut sub = sketch.clone();
    sub.points.retain(|(id, p)| p.fixed || inside(id));
    // A walked sketch holds a projected edge as a line, arc or circle, and its copies are only told apart from drawn ones by the edges it shares corners with.
    sub.entities
        .retain(|(id, e)| projected.resolves(*id, e) || inside(id));
    sub.constraints.retain(|(_, c)| c.refs().iter().any(inside));
    sub.patterns.retain(|(_, p)| p.sources.iter().any(inside));
    sub.polygons
        .retain(|(id, _)| inside(&polygon_part(*id, PolygonPart::Corner(0))));
    sub
}

/// The reference of the automatic attachment `id` that snapped onto the others.
fn follower(sketch: &Sketch, id: Uuid, constraint: &SketchConstraint) -> Option<Uuid> {
    matches!(
        constraint,
        SketchConstraint::Coincident { .. }
            | SketchConstraint::PointOnEntity { .. }
            | SketchConstraint::Midpoint { .. }
            | SketchConstraint::Tangent { .. }
    )
    .then(|| sketch.snapped(id))
    .flatten()
}

/// Groups joined by all but automatic attachments, with the group of `point` and the attachments between groups.
fn attachment_groups(sketch: &Sketch, point: Uuid) -> Option<(Groups, Uuid, Vec<Attachment>)> {
    let groups = Groups::new(sketch, |id, c| follower(sketch, id, c).is_none());
    let start = groups.root(point)?;
    let attachments = sketch
        .constraints
        .iter()
        .filter_map(|(id, c)| {
            let snapped = follower(sketch, *id, c)?;
            let follows = groups.root(snapped)?;
            let onto: Vec<Uuid> = c
                .refs()
                .into_iter()
                .filter_map(|r| groups.root(r))
                .filter(|r| *r != follows)
                .collect();
            Some(Attachment {
                id: *id,
                snapped,
                follows,
                onto,
            })
        })
        .collect();
    Some((groups, start, attachments))
}

/// The automatic rim attachments a drag of a circle's or arc's center or rim turns around, and the geometry they then carry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Turn {
    /// Each turned attachment with the point on the rim, which then follows.
    pub snapped: Vec<(Uuid, Uuid)>,
    pub carried: Vec<Uuid>,
}

/// What a drag of `point` turns around: the automatic Point on curve of free
/// points on the rim of a circle or arc centered at `point`, when they alone pin it.
#[must_use]
pub fn turned(sketch: &Sketch, point: Uuid) -> Turn {
    turned_on(
        sketch,
        point,
        |entity| sketch.entity(entity).and_then(|e| e.center()) == Some(point),
        None,
    )
}

/// What a rim drag of the circle or arc `curve` turns around.
///
/// The automatic Point on curve of free points on it that follow a change of
/// its radius, when they alone pin it, and while the constraints hold its radius what a drag of its center turns.
#[must_use]
pub fn rim_turned(sketch: &Sketch, curve: Uuid) -> Turn {
    let Some(center) = sketch.entity(curve).and_then(|e| e.center()) else {
        return Turn::default();
    };
    let Some((groups, start, attachments)) = attachment_groups(sketch, curve) else {
        return Turn::default();
    };
    let touching: Vec<Uuid> = attachments
        .iter()
        .filter(|a| a.follows == start || a.onto.contains(&start))
        .map(|a| a.id)
        .collect();
    if pinned_in(sketch, &groups, start, &touching, &[curve]) {
        turned(sketch, center)
    } else {
        turned_on(sketch, curve, |entity| entity == curve, Some(curve))
    }
}

/// The automatic Point on curve of free points on the curves `on` in the group
/// of `subject`, when they alone pin `subject`, and when given they follow a change of the radius of `resized`.
fn turned_on(
    sketch: &Sketch,
    subject: Uuid,
    on: impl Fn(Uuid) -> bool,
    resized: Option<Uuid>,
) -> Turn {
    let Some((groups, start, attachments)) = attachment_groups(sketch, subject) else {
        return Turn::default();
    };
    let rim: Vec<(&Attachment, Uuid)> = attachments
        .iter()
        .filter(|a| a.follows == start && a.onto.len() == 1 && on(a.snapped))
        .filter_map(|a| {
            let (_, constraint) = sketch.constraints.iter().find(|(id, _)| *id == a.id)?;
            match constraint {
                SketchConstraint::PointOnEntity { point, entity } if *entity == a.snapped => {
                    Some((a, *point))
                }
                _ => None,
            }
        })
        .collect();
    let rim_ids: Vec<Uuid> = rim.iter().map(|(a, _)| a.id).collect();
    let others: Vec<Uuid> = attachments
        .iter()
        .filter(|a| !rim_ids.contains(&a.id))
        .map(|a| a.id)
        .collect();
    let followers: Vec<Uuid> = attachments
        .iter()
        .filter(|a| a.follows != start && a.onto.contains(&start))
        .map(|a| a.id)
        .collect();
    let without_rim: Vec<Uuid> = followers.iter().chain(&rim_ids).copied().collect();
    if rim.is_empty()
        || !pinned_in(sketch, &groups, start, &others, &[subject])
        || pinned_in(sketch, &groups, start, &without_rim, &[subject])
    {
        return Turn::default();
    }
    let onto: HashSet<Uuid> = rim.iter().map(|(a, _)| a.onto[0]).collect();
    let held = onto.iter().any(|group| {
        let points: Vec<Uuid> = sketch
            .points
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| groups.root(*id) == Some(*group))
            .collect();
        let dropped: Vec<Uuid> = attachments
            .iter()
            .filter(|a| rim_ids.contains(&a.id) || a.onto.contains(group))
            .map(|a| a.id)
            .collect();
        pinned_in(sketch, &groups, *group, &dropped, &points)
    });
    let follows_radius = || {
        let dropped: Vec<Uuid> = attachments
            .iter()
            .filter(|a| !rim_ids.contains(&a.id) && a.onto.iter().any(|g| onto.contains(g)))
            .map(|a| a.id)
            .collect();
        resized.is_none_or(|curve| !radius_pinned(sketch, &groups, curve, &onto, &dropped))
    };
    if held || !follows_radius() {
        return Turn::default();
    }
    Turn {
        snapped: rim.iter().map(|(a, on)| (a.id, *on)).collect(),
        carried: groups
            .variable
            .iter()
            .copied()
            .filter(|id| groups.root(*id).is_some_and(|r| onto.contains(&r)))
            .collect(),
    }
}

/// Whether the radius of `curve` can't change while its center holds still and only the groups `moving` and its own rim points move, without the constraints `dropped`.
fn radius_pinned(
    sketch: &Sketch,
    groups: &Groups,
    curve: Uuid,
    moving: &HashSet<Uuid>,
    dropped: &[Uuid],
) -> bool {
    let rim: Vec<Uuid> = match sketch.entity(curve) {
        Some(SketchEntity::Arc { .. } | SketchEntity::EllipticalArc { .. }) => {
            sketch.end_points(curve).into_iter().flatten().collect()
        }
        _ => vec![],
    };
    let moves =
        |id: &Uuid| rim.contains(id) || groups.root(*id).is_some_and(|r| moving.contains(&r));
    let mut still = sketch.clone();
    still.constraints.retain(|(id, _)| !dropped.contains(id));
    for (id, p) in &mut still.points {
        p.fixed |= !moves(id);
    }
    let local = connected(&still, &[curve]);
    let fixed_radii = local
        .entities
        .iter()
        .filter(|(id, e)| e.saved_radius().is_some() && *id != curve && !moves(id))
        .map(|(id, _)| *id)
        .collect();
    let mut translated = translate(&local, &fixed_radii);
    translated.sys.solve().status != SolveStatus::Converged
        || translated
            .scalars
            .get(&curve)
            .is_none_or(|h| translated.sys.determined().scalar(*h))
}

/// Whether any of `points`, or the radius of a curve among them, can't move while only the group `moving` moves, without the constraints `dropped`.
fn pinned_in(
    sketch: &Sketch,
    groups: &Groups,
    moving: Uuid,
    dropped: &[Uuid],
    points: &[Uuid],
) -> bool {
    let moves = |id: &Uuid| groups.root(*id) == Some(moving);
    let mut still = sketch.clone();
    still.constraints.retain(|(id, _)| !dropped.contains(id));
    for (id, p) in &mut still.points {
        p.fixed |= !moves(id);
    }
    let local = connected(&still, points);
    let fixed_radii = local
        .entities
        .iter()
        .filter(|(id, e)| e.saved_radius().is_some() && !moves(id))
        .map(|(id, _)| *id)
        .collect();
    let mut translated = translate(&local, &fixed_radii);
    if translated.sys.solve().status != SolveStatus::Converged {
        return false;
    }
    let determined = translated.sys.determined();
    points.iter().any(|p| {
        translated
            .points
            .get(p)
            .is_some_and(|h| determined.point(*h))
            || translated
                .scalars
                .get(p)
                .is_some_and(|h| determined.scalar(*h))
    })
}

/// An automatic attachment: the reference that snapped, its group and the groups it snapped onto.
struct Attachment {
    id: Uuid,
    snapped: Uuid,
    follows: Uuid,
    onto: Vec<Uuid>,
}

/// How many automatic attachments down from `start` each group a drag carries follows.
fn depths(start: Uuid, attachments: &[Attachment]) -> HashMap<Uuid, usize> {
    let mut depth = HashMap::from([(start, 0)]);
    let mut queue = VecDeque::from([start]);
    while let Some(at) = queue.pop_front() {
        let next = depth[&at] + 1;
        for a in attachments.iter().filter(|a| a.onto.contains(&at)) {
            if let Entry::Vacant(entry) = depth.entry(a.follows) {
                entry.insert(next);
                queue.push_back(a.follows);
            }
        }
    }
    depth
}

/// What a drag of `point` holds still: the geometry its group follows through automatic attachments.
fn followed(sketch: &Sketch, point: Uuid) -> HashSet<Uuid> {
    let Some((groups, start, attachments)) = attachment_groups(sketch, point) else {
        return HashSet::new();
    };
    let moved = depths(start, &attachments);
    let mut seen = HashSet::from([start]);
    let mut queue = vec![start];
    while let Some(at) = queue.pop() {
        for a in &attachments {
            let next = if a.onto.contains(&at) {
                vec![a.follows]
            } else if a.follows == at {
                a.onto.clone()
            } else {
                vec![]
            };
            for group in next {
                if seen.insert(group) {
                    queue.push(group);
                }
            }
        }
    }
    groups
        .variable
        .iter()
        .copied()
        .filter(|id| {
            groups
                .root(*id)
                .is_some_and(|r| seen.contains(&r) && !moved.contains_key(&r))
        })
        .collect()
}

/// A group a drag carries and the automatic attachments it follows the groups above it by, with the reference of each that follows.
#[derive(Debug, Clone)]
struct Carried {
    geometry: HashSet<Uuid>,
    carriers: Vec<(Uuid, Uuid)>,
}

/// One level of what a drag carries and the attachments that carry what lies below it.
#[derive(Debug, Clone)]
struct Level {
    groups: Vec<Carried>,
    below: Vec<Uuid>,
}

/// What a drag of `point` carries, level by level down the automatic attachments from its own group.
fn carried(sketch: &Sketch, point: Uuid) -> Vec<Level> {
    let Some((groups, start, attachments)) = attachment_groups(sketch, point) else {
        return vec![];
    };
    let depth = depths(start, &attachments);
    let deepest = depth.values().copied().max().unwrap_or(0);
    (0..=deepest)
        .map(|level| Level {
            groups: depth
                .iter()
                .filter(|(_, d)| **d == level)
                .map(|(root, d)| Carried {
                    geometry: groups
                        .variable
                        .iter()
                        .copied()
                        .filter(|id| groups.root(*id) == Some(*root))
                        .collect(),
                    carriers: attachments
                        .iter()
                        .filter(|a| {
                            a.follows == *root
                                && a.onto.iter().any(|o| depth.get(o).is_some_and(|od| od < d))
                        })
                        .map(|a| (a.id, a.snapped))
                        .collect(),
                })
                .collect(),
            below: attachments
                .iter()
                .filter(|a| depth.get(&a.follows).is_some_and(|d| *d > level))
                .map(|a| a.id)
                .collect(),
        })
        .collect()
}

/// The automatic attachments a drag of `point` that carries nothing lets go of.
#[must_use]
pub fn detached(sketch: &Sketch, point: Uuid) -> Vec<Uuid> {
    let Some((_, start, attachments)) = attachment_groups(sketch, point) else {
        return vec![];
    };
    let through = |id: Uuid| {
        id == point
            || sketch
                .entity(id)
                .is_some_and(|e| e.points().contains(&point))
    };
    attachments
        .into_iter()
        .filter(|a| {
            (a.follows == start && through(a.snapped))
                || (a.follows != start && a.onto.contains(&start))
        })
        .map(|a| a.id)
        .collect()
}

/// Whether adding `change` takes freedom from `sketch`, judged on the
/// geometry it connects to. `None` when that geometry already contradicts itself or is too large to solve.
#[must_use]
pub fn takes_freedom(sketch: &Sketch, change: &SketchChange) -> Option<bool> {
    let local = match change {
        SketchChange::AddConstraint { constraint, .. } => connected(sketch, &constraint.refs()),
        _ => sketch.clone(),
    };
    match trial(&local, std::slice::from_ref(change), plain) {
        Trial::Constrains => Some(true),
        Trial::Implied | Trial::Conflicts => Some(false),
        Trial::Inconsistent | Trial::TooLarge => None,
    }
}

/// A live drag: the solved preview and how far the cursor is from the dragged point.
#[derive(Debug, Clone, PartialEq)]
pub struct DragSolve {
    pub positions: Vec<(Uuid, Point2D)>,
    pub radii: Vec<(Uuid, f64)>,
    /// Sketch units from the target to where the dragged point landed.
    pub gap: f64,
    /// The automatic attachments whose snapped geometry can't follow the drag, and directions on it.
    pub stuck: Vec<Uuid>,
}

/// Adds the stored point or entity `id` to `local` held still, with the points it uses.
fn hold_outside(sketch: &Sketch, local: &mut Sketch, fixed_radii: &mut HashSet<Uuid>, id: Uuid) {
    let add_point = |local: &mut Sketch, point: Uuid| {
        if local.points.iter().all(|(i, _)| *i != point) {
            if let Some((_, p)) = sketch.points.iter().find(|(i, _)| *i == point) {
                local.points.push((
                    point,
                    SketchPoint {
                        pos: p.pos,
                        fixed: true,
                    },
                ));
            }
        }
    };
    add_point(local, id);
    if local.entities.iter().any(|(i, _)| *i == id) {
        return;
    }
    if let Some((_, entity)) = sketch.entities.iter().find(|(i, _)| *i == id) {
        for point in entity.points() {
            add_point(local, point);
        }
        if entity.saved_radius().is_some() {
            fixed_radii.insert(id);
        }
        local.entities.push((id, entity.clone()));
    }
}

/// The geometry a drag of `point` solves, with the circles whose radius holds still.
fn drag_system(
    sketch: &Sketch,
    point: Uuid,
    held: &[(Uuid, SketchConstraint)],
    frozen: &[Uuid],
) -> (Sketch, HashSet<Uuid>) {
    let followed = followed(sketch, point);
    let still_by = |id: &Uuid| frozen.contains(id) || followed.contains(id);
    let mut still = sketch.clone();
    for (id, p) in &mut still.points {
        if *id != point && still_by(id) {
            p.fixed = true;
        }
    }
    let mut local = connected(&still, &[point]);
    let mut fixed_radii: HashSet<Uuid> = HashSet::new();
    for (_, constraint) in held {
        for id in constraint.refs() {
            hold_outside(sketch, &mut local, &mut fixed_radii, id);
        }
    }
    fixed_radii.extend(
        local
            .entities
            .iter()
            .filter_map(|(id, e)| (still_by(id) && e.saved_radius().is_some()).then_some(*id)),
    );
    local.constraints.extend(held.iter().cloned());
    (local, fixed_radii)
}

/// Whether `point` can't move at all in the drag [`solve_drag`] solves from `sketch`.
#[must_use]
pub fn drag_pinned(
    sketch: &Sketch,
    point: Uuid,
    held: &[(Uuid, SketchConstraint)],
    frozen: &[Uuid],
) -> bool {
    let upstream = upstream(sketch, &carried(sketch, point));
    let (local, fixed_radii) = drag_system(&upstream, point, held, frozen);
    let mut translated = translate(&local, &fixed_radii);
    translated.sys.solve().status == SolveStatus::Converged
        && translated
            .points
            .get(&point)
            .is_some_and(|h| translated.sys.determined().point(*h))
}

/// `sketch` without what a drag carries down its `levels` of automatic attachments.
fn upstream(sketch: &Sketch, levels: &[Level]) -> Sketch {
    let mut upstream = sketch.clone();
    if let Some(level) = levels.first() {
        upstream
            .constraints
            .retain(|(id, _)| !level.below.contains(id));
    }
    upstream
}

/// Solves a drag of `point` toward `target` with `held` added and `frozen` and what it follows held still.
#[must_use]
pub fn solve_drag(
    sketch: &Sketch,
    point: Uuid,
    target: Point2D,
    held: &[(Uuid, SketchConstraint)],
    frozen: &[Uuid],
) -> Option<DragSolve> {
    DragSolver::default().solve_drag(sketch, point, target, held, frozen)
}

/// Solves a drag of a whole curve, its `pulls` pulled toward their targets.
///
/// Each of `guides` is led toward its target where the pulls and constraints
/// leave it free, and `frozen` and what the curve follows hold still.
#[must_use]
pub fn solve_curve_drag(
    sketch: &Sketch,
    pulls: &[(Uuid, Point2D)],
    guides: &[(Uuid, Point2D)],
    frozen: &[Uuid],
) -> Option<DragSolve> {
    DragSolver::default().solve_curve_drag(sketch, pulls, guides, frozen)
}

/// Solves the moves of one drag, keeping what stays the same from move to move.
///
/// What it keeps never changes a result, so any two are equal, and clones share it.
#[derive(Debug, Clone, Default)]
pub struct DragSolver(Arc<Mutex<Vec<PreparedDrag>>>);

impl PartialEq for DragSolver {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The drags a [`DragSolver`] keeps: the judged and the shown one of a move, and two snaps or breaks tried.
const PREPARED: usize = 4;

/// Everything about a drag that its targets leave as it is.
#[derive(Debug)]
struct PreparedDrag {
    sketch: Sketch,
    held: Vec<(Uuid, SketchConstraint)>,
    frozen: Vec<Uuid>,
    /// The points pulled and then those guided, the first of them the one whose group is solved.
    points: Vec<Uuid>,
    levels: Vec<Level>,
    /// The geometry the drag solves, its circles whose radius holds still, and it as a system without pulls.
    local: Sketch,
    fixed_radii: HashSet<Uuid>,
    system: Translated,
    pull: Plan,
    exact: Plan,
}

impl DragSolver {
    /// [`solve_drag`] with what earlier solves prepared.
    #[must_use]
    pub fn solve_drag(
        &self,
        sketch: &Sketch,
        point: Uuid,
        target: Point2D,
        held: &[(Uuid, SketchConstraint)],
        frozen: &[Uuid],
    ) -> Option<DragSolve> {
        self.solve_pulls(sketch, &[(point, target)], &[], held, frozen)
    }

    /// [`solve_curve_drag`] with what earlier solves prepared.
    #[must_use]
    pub fn solve_curve_drag(
        &self,
        sketch: &Sketch,
        pulls: &[(Uuid, Point2D)],
        guides: &[(Uuid, Point2D)],
        frozen: &[Uuid],
    ) -> Option<DragSolve> {
        self.solve_pulls(sketch, pulls, guides, &[], frozen)
    }

    /// Solves the group of the first of `pulls`, each pulled point toward its target, and what it carries after it.
    fn solve_pulls(
        &self,
        sketch: &Sketch,
        pulls: &[(Uuid, Point2D)],
        guides: &[(Uuid, Point2D)],
        held: &[(Uuid, SketchConstraint)],
        frozen: &[Uuid],
    ) -> Option<DragSolve> {
        let (point, _) = *pulls.first()?;
        let points: Vec<Uuid> = pulls.iter().chain(guides).map(|(id, _)| *id).collect();
        let mut prepared = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let known = prepared.iter().position(|p| {
            p.points == points && p.held == held && p.frozen == frozen && p.sketch == *sketch
        });
        let mut drag = known.map_or_else(
            || PreparedDrag::new(sketch, point, points, held, frozen),
            |at| prepared.remove(at),
        );
        let solved = drag.solve(pulls, guides);
        prepared.insert(0, drag);
        prepared.truncate(PREPARED);
        solved
    }
}

impl PreparedDrag {
    fn new(
        sketch: &Sketch,
        point: Uuid,
        points: Vec<Uuid>,
        held: &[(Uuid, SketchConstraint)],
        frozen: &[Uuid],
    ) -> Self {
        let levels = carried(sketch, point);
        let (local, fixed_radii) = drag_system(&upstream(sketch, &levels), point, held, frozen);
        let system = translate(&local, &fixed_radii);
        Self {
            sketch: sketch.clone(),
            held: held.to_vec(),
            frozen: frozen.to_vec(),
            points,
            levels,
            local,
            fixed_radii,
            system,
            pull: Plan::default(),
            exact: Plan::default(),
        }
    }

    fn solve(
        &mut self,
        pulls: &[(Uuid, Point2D)],
        guides: &[(Uuid, Point2D)],
    ) -> Option<DragSolve> {
        let mut solved = self.solve_pulled(pulls, guides)?;
        let (sketch, frozen) = (&self.sketch, &self.frozen);
        let mut at = sketch.clone();
        for level in self.levels.iter().skip(1) {
            apply_solution(
                &mut at,
                &SolvedSketch {
                    status: SolveStatus::Converged,
                    state: None,
                    positions: solved.positions.clone(),
                    radii: solved.radii.clone(),
                },
            );
            for group in &level.groups {
                let directions = carried_directions(sketch, group);
                let followed = follow(sketch, &at, level, group, frozen, &[]).or_else(|| {
                    let followed = follow(sketch, &at, level, group, frozen, &directions)?;
                    solved.stuck.extend(&directions);
                    Some(followed)
                });
                match followed {
                    Some((positions, radii)) => {
                        for (id, pos) in positions {
                            match solved.positions.iter_mut().find(|(i, _)| *i == id) {
                                Some((_, at)) => *at = pos,
                                None => solved.positions.push((id, pos)),
                            }
                        }
                        for (id, radius) in radii {
                            match solved.radii.iter_mut().find(|(i, _)| *i == id) {
                                Some((_, at)) => *at = radius,
                                None => solved.radii.push((id, radius)),
                            }
                        }
                    }
                    None => solved
                        .stuck
                        .extend(group.carriers.iter().map(|(id, _)| *id)),
                }
            }
        }
        let pulled: Vec<Uuid> = pulls.iter().map(|(id, _)| *id).collect();
        carry(sketch, &pulled, &mut solved.positions, &mut solved.radii);
        Some(solved)
    }

    /// The solve without what the drag carries through automatic attachments.
    fn solve_pulled(
        &mut self,
        pulls: &[(Uuid, Point2D)],
        guides: &[(Uuid, Point2D)],
    ) -> Option<DragSolve> {
        let mut pulled = self.system.clone();
        for (point, target) in pulls {
            let handle = *pulled.points.get(point)?;
            pulled.sys.constrain(Constraint::Drag {
                p: handle,
                target: (target.x, target.y),
                weight: 0.05,
            });
        }
        // A pull this faint only decides what the pulls and constraints leave free.
        for (point, target) in guides {
            if let Some(&handle) = pulled.points.get(point) {
                pulled.sys.constrain(Constraint::Drag {
                    p: handle,
                    target: (target.x, target.y),
                    weight: 0.005,
                });
            }
        }
        // A soft pull first, then an exact solve from there, so the points stop where they get closest.
        let reached = self.pull.solve(&mut pulled.sys).status == SolveStatus::Converged;
        let (positions, radii) = read_solution(&self.local, &pulled);
        if reached {
            return Some(DragSolve {
                positions,
                radii,
                gap: pull_gap(&pulled, pulls)?,
                stuck: vec![],
            });
        }
        let mut local = self.local.clone();
        apply_solution_from(
            &mut local,
            &SolvedSketch {
                status: SolveStatus::Converged,
                state: None,
                positions,
                radii,
            },
            &self.sketch,
        );

        let mut exact = translate(&local, &self.fixed_radii);
        if self.exact.solve(&mut exact.sys).status != SolveStatus::Converged {
            return None;
        }
        let (positions, radii) = read_solution(&local, &exact);
        Some(DragSolve {
            positions,
            radii,
            gap: pull_gap(&exact, pulls)?,
            stuck: vec![],
        })
    }
}

/// The automatic directions on the lines of `group`.
fn carried_directions(sketch: &Sketch, group: &Carried) -> Vec<Uuid> {
    sketch
        .constraints
        .iter()
        .filter(|(id, c)| {
            sketch.is_automatic(*id)
                && matches!(
                    c,
                    SketchConstraint::Horizontal { .. }
                        | SketchConstraint::Vertical { .. }
                        | SketchConstraint::Parallel { .. }
                        | SketchConstraint::Perpendicular { .. }
                )
                && c.refs().iter().any(|r| group.geometry.contains(r))
        })
        .map(|(id, _)| *id)
        .collect()
}

/// Where `group` of `level` follows its carriers to in `at` without `dropped`, `None` when it can't.
fn follow(
    sketch: &Sketch,
    at: &Sketch,
    level: &Level,
    group: &Carried,
    frozen: &[Uuid],
    dropped: &[Uuid],
) -> Option<Solution> {
    let displacement = |p: Uuid| {
        let (to, from) = (at.point_position(p)?, sketch.point_position(p)?);
        Some((to.x - from.x, to.y - from.y))
    };
    let mut shifts: HashMap<Uuid, Vec<(f64, f64)>> = HashMap::new();
    for (id, c) in &sketch.constraints {
        let Some(&(_, snapped)) = group.carriers.iter().find(|(carrier, _)| carrier == id) else {
            continue;
        };
        let moves: Vec<(f64, f64)> = c
            .refs()
            .into_iter()
            .filter(|r| !group.geometry.contains(r))
            .flat_map(|r| match sketch.entity(r) {
                _ if sketch.arm_of(r).is_some() => vec![r],
                None => vec![r],
                Some(e) if matches!(c, SketchConstraint::Midpoint { .. }) => e.points(),
                Some(e) => e.center().into_iter().collect(),
            })
            .filter_map(displacement)
            .collect();
        if moves.is_empty() {
            continue;
        }
        let shift = mean(&moves);
        let points = sketch
            .entity(snapped)
            .map_or_else(|| vec![snapped], |e| e.points());
        for p in points {
            shifts.entry(p).or_default().push(shift);
        }
    }
    // Directions carry nothing, so the ends of directed lines that no attachment moves hold still.
    let directions = carried_directions(sketch, group);
    let directed: HashSet<Uuid> = sketch
        .constraints
        .iter()
        .filter(|(id, _)| directions.contains(id))
        .flat_map(|(_, c)| c.refs())
        .filter(|r| group.geometry.contains(r))
        .filter_map(|r| sketch.entity(r))
        .flat_map(|e| e.points())
        .filter(|p| !shifts.contains_key(p))
        .collect();
    let mut level_sketch = at.clone();
    level_sketch
        .constraints
        .retain(|(id, _)| !level.below.contains(id) && !dropped.contains(id));
    for (id, p) in &mut level_sketch.points {
        if !group.geometry.contains(id) || frozen.contains(id) || directed.contains(id) {
            p.fixed = true;
        } else if let Some(shift) = shifts.get(id) {
            let (dx, dy) = mean(shift);
            p.pos = Point2D::new(p.pos.x + dx, p.pos.y + dy);
        }
    }
    let seeds: Vec<Uuid> = group.geometry.iter().copied().collect();
    let local = connected(&level_sketch, &seeds);
    let through: HashSet<Uuid> = group
        .carriers
        .iter()
        .map(|(_, snapped)| *snapped)
        .filter(|id| !frozen.contains(id))
        .collect();
    let circles = local
        .entities
        .iter()
        .filter(|(id, e)| e.saved_radius().is_some() && !through.contains(id))
        .map(|(id, _)| *id)
        .collect();
    let mut translated = translate_from(&local, &circles, sketch, &[]);
    if translated.sys.solve().status != SolveStatus::Converged {
        return None;
    }
    let free: HashSet<Uuid> = local
        .points
        .iter()
        .filter(|(_, p)| !p.fixed)
        .map(|(id, _)| *id)
        .collect();
    let (positions, radii) = read_solution(&local, &translated);
    Some((
        positions
            .into_iter()
            .filter(|(id, _)| free.contains(id))
            .collect(),
        radii
            .into_iter()
            .filter(|(id, _)| through.contains(id))
            .collect(),
    ))
}

#[allow(clippy::cast_precision_loss)]
fn mean(moves: &[(f64, f64)]) -> (f64, f64) {
    let count = moves.len() as f64;
    moves.iter().fold((0.0, 0.0), |(x, y), (dx, dy)| {
        (x + dx / count, y + dy / count)
    })
}

/// The farthest any of `pulls` is from its target in `translated`.
fn pull_gap(translated: &Translated, pulls: &[(Uuid, Point2D)]) -> Option<f64> {
    pulls.iter().try_fold(0.0, |gap: f64, (point, target)| {
        let (x, y) = translated.sys.point(*translated.points.get(point)?);
        Some(gap.max(Point2D::new(x, y).distance(*target)))
    })
}

type Solution = (Vec<(Uuid, Point2D)>, Vec<(Uuid, f64)>);

/// Where the arm ends `tied` settle while every other point of `still` holds, `None` when their constraints have no place for them.
pub(super) fn arms_tied(still: &Sketch, tied: &HashSet<Uuid>) -> Option<HashMap<Uuid, Point2D>> {
    let seeds: Vec<Uuid> = tied.iter().copied().collect();
    let local = connected(still, &seeds);
    let circles = local.entities.iter().map(|(id, _)| *id).collect();
    let mut translated = translate(&local, &circles);
    if translated.sys.solve().status != SolveStatus::Converged {
        return None;
    }
    let (positions, _) = read_solution(&local, &translated);
    Some(
        positions
            .into_iter()
            .filter(|(id, _)| tied.contains(id))
            .collect(),
    )
}

/// The solved positions of every point of `sketch` and the radii of its circles.
fn read_solution(sketch: &Sketch, translated: &Translated) -> Solution {
    let positions = sketch
        .points
        .iter()
        .map(|(id, _)| {
            let held = translated.held.0.iter().find(|(p, _)| p == id);
            let at = held.map_or_else(
                || {
                    let (x, y) = translated.sys.point(translated.points[id]);
                    Point2D::new(x, y)
                },
                |(_, at)| *at,
            );
            (*id, at)
        })
        .collect();
    let radii = sketch
        .entities
        .iter()
        .filter(|(_, e)| e.saved_radius().is_some())
        .filter_map(|(id, entity)| {
            let held = translated.held.1.iter().find(|(c, _)| c == id);
            let solved = || {
                let radius = translated.sys.scalar(*translated.scalars.get(id)?);
                // The solver may reach the same ellipse from the other side of its axis.
                let mirrored = entity.oval().is_some();
                Some((*id, if mirrored { radius.abs() } else { radius }))
            };
            held.copied().or_else(solved)
        })
        .collect();
    (positions, radii)
}

/// How far a constraint may be from holding where nothing solved the sketch, in mm or radians.
const UNMET: f64 = 1e-7;

/// The driving constraints of `sketch` that do not hold where its geometry lies.
pub(crate) fn unmet(sketch: &Sketch) -> Vec<Uuid> {
    let translated = translate(sketch, &HashSet::new());
    translated
        .constraints
        .iter()
        .filter(|(_, index)| translated.sys.residual(*index) > UNMET)
        .map(|(id, _)| *id)
        .collect()
}

/// Where the `free` points of `sketch` settle with every other point and every circle held, `None` when they cannot.
pub(crate) fn settle(sketch: &Sketch, free: &HashSet<Uuid>) -> Option<Vec<(Uuid, Point2D)>> {
    let mut held = sketch.clone();
    for (id, point) in &mut held.points {
        point.fixed |= !free.contains(id);
    }
    let circles = held.entities.iter().map(|(id, _)| *id).collect();
    let mut translated = translate(&held, &circles);
    if translated.sys.solve().status != SolveStatus::Converged {
        return None;
    }
    let (positions, _) = read_solution(&held, &translated);
    Some(
        positions
            .into_iter()
            .filter(|(id, _)| free.contains(id))
            .collect(),
    )
}

/// The changes that make driven dimension `id` drive at `value`, `None` while
/// the other constraints define it or cannot reach `value`.
#[must_use]
pub fn driving_changes(sketch: &Sketch, id: Uuid, value: f64) -> Option<Vec<SketchChange>> {
    let set = SketchChange::SetConstraintValue { id, value };
    let drive = SketchChange::SetDriven { id, driven: false };
    let mut valued = sketch.clone();
    valued.apply_change(set.clone());
    constrains(&valued, std::slice::from_ref(&drive)).then(|| vec![set, drive])
}

/// The constraints that already define driven dimension `id`, which making it drive at `value` would contradict or repeat.
#[must_use]
pub fn defining_driven(sketch: &Sketch, id: Uuid, value: f64) -> Vec<Uuid> {
    let sketch = &*sketch.with_anchors_as_fixes();
    let mut driving = sketch.clone();
    driving.apply_change(SketchChange::SetConstraintValue { id, value });
    driving.apply_change(SketchChange::SetDriven { id, driven: false });
    conflicts(&driving, &[], |c| {
        c != id && sketch.constraints.iter().any(|(i, _)| *i == c) && !sketch.is_driven(c)
    })
}

/// Which curves and lone points the constraints hold in place or contradict.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SketchDefinition {
    /// Entities and lone points whose position and size can no longer move.
    pub defined: Vec<Uuid>,
    /// Entities and lone points constrained by constraints that contradict or repeat others.
    pub conflicting: Vec<Uuid>,
    /// The sketch's [`Sketch::lone_points`].
    pub lone: Vec<Uuid>,
    /// The constraints that over define the sketch, see [`System::conflicts`].
    pub conflicts: Vec<Uuid>,
    /// Every point that can still move, sorted, with the [`back_end`] of the arms whose other side no dimension holds.
    pub free_points: Vec<Uuid>,
}

/// Whether the sketch solves without contradicting or repeating constraints.
fn consistent(sketch: &Sketch) -> Option<Translated> {
    let mut translated = translate(sketch, &HashSet::new());
    let status = translated.sys.solve().status;
    (status == SolveStatus::Converged
        && translated.sys.analyze() != Some(ConstraintState::Redundant))
    .then_some(translated)
}

/// Where the free points of a consistent sketch slide and which of them only move together, empty for a sketch that does not solve.
#[must_use]
pub fn sketch_freedom(sketch: &Sketch) -> SketchFreedom {
    let sketch = &*sketch.with_anchors_as_fixes();
    let Some(Translated {
        sys,
        points,
        scalars,
        ..
    }) = consistent(sketch)
    else {
        return SketchFreedom::default();
    };
    let determined = sys.determined();
    let at: Vec<(Uuid, PointHandle, (f64, f64))> = sketch
        .points
        .iter()
        .filter_map(|(id, _)| {
            let h = *points.get(id)?;
            Some((*id, h, sys.point(h)))
        })
        .collect();
    let (low, high) = at.iter().fold(
        ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)),
        |(low, high), &(_, _, (x, y))| {
            ((low.0.min(x), low.1.min(y)), (high.0.max(x), high.1.max(y)))
        },
    );
    let extent = math::hypot(high.0 - low.0, high.1 - low.1);
    let mut free: Vec<(PointHandle, Moving)> = at
        .into_iter()
        .filter(|(_, h, _)| !determined.point(*h))
        .map(|(id, h, (x, y))| {
            let at = Point2D::new(x, y);
            let motions = determined.motions(h).to_vec();
            (
                h,
                Moving {
                    id,
                    at,
                    nudged: Vec::new(),
                    motions,
                },
            )
        })
        .collect();
    let slides = free
        .iter()
        .filter_map(|(_, m)| Some((m.id, slide(m.motions.iter().map(|&(_, v)| v))?)))
        .chain(sketch.used_arms().into_iter().filter_map(|(point, arm)| {
            if scalars.get(&arm).is_none_or(|h| determined.scalar(*h)) {
                return None;
            }
            let motions = |id: Uuid| Some(determined.motions(*points.get(&id)?));
            let moves = behind_motions(
                sketch.point_position(point)?,
                sketch.point_position(arm)?,
                sketch.other_side(arm)?.length,
                together(motions(point)?, motions(arm)?),
            )?;
            Some((back_end(arm), slide(moves)?))
        }))
        .collect();
    let mut solved = false;
    for turn in NUDGES {
        let mix = nudge(
            free.iter().map(|(_, m)| &m.motions[..]),
            determined.directions(),
            extent,
            turn,
        );
        let Some(nudged) = sys.nudged(&determined, &mix) else {
            continue;
        };
        solved = true;
        for (h, m) in &mut free {
            let (x, y) = nudged.point(*h);
            m.nudged.push(Point2D::new(x, y));
        }
    }
    if !solved {
        return SketchFreedom {
            slides,
            groups: Vec::new(),
        };
    }
    let moving: Vec<Moving> = free.into_iter().map(|(_, m)| m).collect();
    SketchFreedom {
        slides,
        groups: rigid_groups(&moving, extent.max(1.0)),
    }
}

/// Classifies every entity and lone point of the sketch as defined, conflicting, or free.
#[must_use]
pub fn sketch_definition(sketch: &Sketch) -> SketchDefinition {
    let sketch = &*sketch.with_anchors_as_fixes();
    let lone = sketch.lone_points();
    let Some(Translated {
        sys,
        points,
        scalars,
        ..
    }) = consistent(sketch)
    else {
        let conflicts = conflicts(sketch, &[], |_| true);
        let mut conflicting = vec![];
        for (_, constraint) in sketch
            .constraints
            .iter()
            .filter(|(id, _)| conflicts.contains(id))
        {
            for reference in constraint.refs() {
                conflicting.extend(
                    sketch
                        .entities
                        .iter()
                        .filter(|(e, entity)| {
                            *e == reference || entity.points().contains(&reference)
                        })
                        .map(|(e, _)| *e),
                );
                conflicting.extend(lone.iter().filter(|p| **p == reference));
            }
        }
        conflicting.sort();
        conflicting.dedup();
        return SketchDefinition {
            conflicting,
            lone,
            conflicts,
            ..SketchDefinition::default()
        };
    };
    let determined = sys.determined();
    let point = |id: &Uuid| points.get(id).is_some_and(|h| determined.point(*h));
    let radius = |id: &Uuid| scalars.get(id).is_some_and(|h| determined.scalar(*h));
    let loose = |arm: &Uuid| scalars.get(arm).is_some_and(|h| !determined.scalar(*h));
    let defined = sketch
        .entities
        .iter()
        .filter(|(id, entity)| match entity {
            SketchEntity::Line { start, end } => point(start) && point(end),
            SketchEntity::Circle { center, .. } => point(center) && radius(id),
            SketchEntity::Arc { center, start, end } => {
                point(center) && point(start) && point(end) && radius(id)
            }
            SketchEntity::Ellipse { .. } | SketchEntity::EllipticalArc { .. } => {
                entity.points().iter().all(point) && radius(id)
            }
            SketchEntity::Spline { through, .. } => {
                entity.points().iter().all(point)
                    && through
                        .iter()
                        .filter_map(|p| p.handle)
                        .all(|arm| !loose(&arm))
            }
            SketchEntity::Curve(_) => entity.points().iter().all(point),
            SketchEntity::Text(text) => sketch
                .entity(text.on)
                .is_some_and(|on| on.points().iter().all(point)),
            SketchEntity::Projected { .. } => true,
        })
        .map(|(id, _)| *id)
        .chain(lone.iter().copied().filter(point))
        .collect();
    let mut free_points: Vec<Uuid> = sketch
        .points
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| points.get(id).is_some_and(|h| !determined.point(*h)))
        .chain(
            sketch
                .other_sides()
                .into_iter()
                .filter(|(arm, _)| loose(arm))
                .map(|(arm, _)| back_end(arm)),
        )
        .collect();
    free_points.sort_unstable();
    SketchDefinition {
        defined,
        lone,
        free_points,
        ..SketchDefinition::default()
    }
}
