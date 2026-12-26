//! The Ellipse and Elliptical arc tools: the center, the end of an axis, how wide, then the ends of an arc.

use std::f64::consts::{FRAC_PI_2, TAU};

use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, X_AXIS, Y_AXIS,
};
use modeling_module::oval::{Oval, OvalPart};
use modeling_module::profile::oval_crossings;
use modeling_module::session_data::SketchTool;
use uuid::Uuid;

use super::variants::{along, committed, dot, left, line, push_point};
use super::{
    add_inferred, add_point, dist2d, infer_drawn, materialize, placed_changes, Classified, Cursor,
    Ids, Placed, Proposal, ToolState,
};
use crate::viewport::inference::{unit, ENTITY_SNAP_PX};

/// Points along the outline that follows the cursor.
const OUTLINE: usize = 64;

pub(super) const fn draws(tool: SketchTool) -> bool {
    matches!(tool, SketchTool::Ellipse | SketchTool::EllipticalArc)
}

/// What a shown size is to the radius behind it: an ellipse shows how long and wide it is, an arc its radii, like their dimensions.
pub(super) const fn shown_per_radius(tool: SketchTool) -> f64 {
    if matches!(tool, SketchTool::Ellipse) {
        2.0
    } else {
        1.0
    }
}

/// The radii of the ellipse with the cursor landing at `at`, half as wide as long until a click or a typed size says how wide.
pub(super) fn radii(tool: SketchTool, state: &ToolState, at: Point2D) -> Option<[f64; 2]> {
    let [first, second] = state
        .typed
        .map(|typed| typed.map(|size| size / shown_per_radius(tool)));
    match state.pending.as_slice() {
        [center] => {
            let reach = dist2d(center.pos, at);
            Some([reach, second.unwrap_or(reach / 2.0)])
        }
        [center, major] => {
            let reach = first.unwrap_or_else(|| dist2d(center.pos, major.pos));
            let across = unit(center.pos, major.pos)
                .map_or(0.0, |axis| dot(left(axis), at, center.pos).abs());
            Some([reach, second.unwrap_or(across)])
        }
        _ => None,
    }
}

const fn whole(oval: Oval) -> OvalPart {
    OvalPart {
        oval,
        start: 0.0,
        sweep: TAU,
    }
}

pub(super) fn draw(
    tool: SketchTool,
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    match state.pending.as_slice() {
        [] => push_point(state, None, ids, classified, cursor, sketch, proposal),
        [center] => {
            let (major, hints) = axis_end(state, center, ids, classified, cursor, sketch);
            proposal.pos = major.pos;
            let radii = radii(tool, state, major.pos).unwrap_or_default();
            let Some(oval) = Oval::new(center.pos, major.pos, radii[1]) else {
                proposal.guide = vec![center.pos];
                return;
            };
            proposal.hints = hints;
            if state.typed[1].is_some() {
                complete(tool, [center, &major], oval, ids, proposal);
            } else {
                proposal.pending.push(major);
                follow(tool, oval, ids, proposal);
            }
        }
        [center, major] => {
            let [first, second] = radii(tool, state, cursor.pos).unwrap_or_default();
            let major = resized(center, major, first, ids);
            let Some(oval) =
                major.and_then(|major| Some((Oval::new(center.pos, major.pos, second)?, major)))
            else {
                proposal.guide = vec![center.pos, state.pending[1].pos];
                return;
            };
            let (oval, major) = oval;
            let side = dot((oval.second.x, oval.second.y), cursor.pos, center.pos);
            proposal.pos = oval.at(FRAC_PI_2.copysign(side));
            complete(tool, [center, &major], oval, ids, proposal);
        }
        [center, major, width] => {
            let Some((at, on)) = placed_oval(center, major, width)
                .map(|oval| landing(sketch, state, oval, cursor, proposal))
            else {
                return;
            };
            let point = ids.take();
            let mut start = Placed {
                point,
                pos: at,
                changes: vec![add_point(point, at)],
                inferred: vec![],
            };
            if let Some(entity) = on {
                let id = ids.take();
                let constraint = SketchConstraint::PointOnEntity { point, entity };
                proposal.hints = vec![constraint.clone()];
                start
                    .changes
                    .push(SketchChange::AddConstraint { id, constraint });
                start.inferred.push((id, point));
            }
            proposal.pending.push(start);
        }
        [center, major, width, start] => {
            let Some(oval) = placed_oval(center, major, width) else {
                return;
            };
            let (at, on) = landing(sketch, state, oval, cursor, proposal);
            let radii = oval.radii();
            if dist2d(at, start.pos) >= 1e-9 * radii[0].max(radii[1]) {
                arc(
                    state,
                    [center, major, start],
                    radii[1],
                    (at, on),
                    ids,
                    classified,
                    sketch,
                    proposal,
                );
            }
        }
        _ => {}
    }
}

/// The ellipse the first three clicks placed.
fn placed_oval(center: &Placed, major: &Placed, width: &Placed) -> Option<Oval> {
    Oval::new(center.pos, major.pos, dist2d(center.pos, width.pos))
}

/// The end of the first axis, level or upright where the line to it nearly is.
fn axis_end(
    state: &ToolState,
    center: &Placed,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
) -> (Placed, Vec<SketchConstraint>) {
    let (subject, axis) = (ids.take(), ids.take());
    let mut shape = placed_changes([center]).0;
    shape.push(add_point(subject, cursor.pos));
    shape.push(line(axis, center.point, subject));
    let inference = infer_drawn(sketch, &shape, subject, cursor, classified, state, None);
    let mut placed = materialize(sketch, subject, &inference, ids);
    let mut hints = vec![];
    for constraint in inference.constraints {
        let (a, b) = (center.point, placed.point);
        let level = match constraint {
            SketchConstraint::Horizontal { line } if line == axis => {
                SketchConstraint::HorizontalPoints { a, b }
            }
            SketchConstraint::Vertical { line } if line == axis => {
                SketchConstraint::VerticalPoints { a, b }
            }
            // Only the axis itself is a line, which goes with the click.
            held if held.refs().contains(&axis) => continue,
            held => {
                hints.push(held);
                continue;
            }
        };
        let id = ids.take();
        placed.changes.push(SketchChange::AddConstraint {
            id,
            constraint: level.clone(),
        });
        placed.inferred.push((id, placed.point));
        hints.push(level);
    }
    (placed, hints)
}

/// The end of the first axis moved along it to `radius`, off what it landed on when that puts it elsewhere.
fn resized(center: &Placed, major: &Placed, radius: f64, ids: &mut Ids) -> Option<Placed> {
    let direction = unit(center.pos, major.pos)?;
    if (dist2d(center.pos, major.pos) - radius).abs() <= 1e-9 * radius {
        return Some(major.clone());
    }
    let point = ids.take();
    let pos = along(center.pos, direction, radius);
    let mut placed = Placed {
        point,
        pos,
        changes: vec![add_point(point, pos)],
        inferred: vec![],
    };
    for change in &major.changes {
        let SketchChange::AddConstraint { id, constraint } = change else {
            continue;
        };
        let (a, b) = (center.point, point);
        let constraint = match constraint {
            SketchConstraint::HorizontalPoints { .. } => {
                SketchConstraint::HorizontalPoints { a, b }
            }
            SketchConstraint::VerticalPoints { .. } => SketchConstraint::VerticalPoints { a, b },
            _ => continue,
        };
        placed.changes.push(SketchChange::AddConstraint {
            id: *id,
            constraint,
        });
        placed.inferred.push((*id, point));
    }
    Some(placed)
}

/// Draws the ellipse the clicks so far give, with what its sizes measure.
fn follow(tool: SketchTool, oval: Oval, ids: &mut Ids, proposal: &mut Proposal) {
    let [first, second] = oval.radii();
    let [center, major, minor, entity] = [(); 4].map(|()| ids.take());
    proposal.guide = whole(oval).points(OUTLINE);
    proposal.trial = vec![
        add_point(center, oval.center),
        add_point(major, oval.at(0.0)),
        add_point(minor, oval.at(FRAC_PI_2)),
    ];
    let reach = |b: Uuid, value: f64| SketchConstraint::Distance {
        a: center,
        b,
        value,
        axis: DistanceAxis::Aligned,
    };
    proposal.sizes = if tool == SketchTool::Ellipse {
        proposal.trial.push(SketchChange::AddEntity {
            id: entity,
            entity: SketchEntity::Ellipse {
                center,
                major,
                minor: second,
            },
        });
        vec![
            reach(major, first),
            SketchConstraint::Radius {
                entity,
                value: second,
            },
        ]
    } else {
        vec![reach(major, first), reach(minor, second)]
    };
}

/// Adds the ellipse, or goes on to the ends of an arc on it.
fn complete(
    tool: SketchTool,
    [center, major]: [&Placed; 2],
    oval: Oval,
    ids: &mut Ids,
    proposal: &mut Proposal,
) {
    if tool == SketchTool::EllipticalArc {
        // Only a place, the arc keeps it as a radius.
        let width = Placed {
            point: ids.take(),
            pos: oval.at(FRAC_PI_2),
            changes: vec![],
            inferred: vec![],
        };
        proposal.pending = vec![center.clone(), major.clone(), width];
        follow(tool, oval, ids, proposal);
        return;
    }
    let [first, second] = oval.radii();
    let entity = ids.take();
    let (mut changes, inferred) = placed_changes([center, major]);
    changes.push(SketchChange::AddEntity {
        id: entity,
        entity: SketchEntity::Ellipse {
            center: center.point,
            major: major.point,
            minor: second,
        },
    });
    proposal.pending = vec![];
    proposal.sizes = sizes(center.point, major.point, entity, [first, second]);
    proposal.output = committed(changes, inferred);
}

fn sizes(
    center: Uuid,
    major: Uuid,
    entity: Uuid,
    [first, second]: [f64; 2],
) -> Vec<SketchConstraint> {
    vec![
        SketchConstraint::Distance {
            a: center,
            b: major,
            value: first,
            axis: DistanceAxis::Aligned,
        },
        SketchConstraint::Radius {
            entity,
            value: second,
        },
    ]
}

/// Where a click for an end of the arc lands on `oval`, and the curve or axis that crosses it there.
fn landing(
    sketch: &Sketch,
    state: &ToolState,
    oval: Oval,
    cursor: Cursor,
    proposal: &mut Proposal,
) -> (Point2D, Option<Uuid>) {
    let crossing = (!state.free)
        .then(|| crossing(sketch, oval, cursor))
        .flatten();
    let (at, on) = crossing.map_or_else(
        || (oval.at(oval.toward(cursor.pos)), None),
        |(id, at)| (at, Some(id)),
    );
    proposal.pos = at;
    proposal.guide = whole(oval).points(OUTLINE);
    (at, on)
}

/// The curve or axis whose crossing with `oval` lies nearest the cursor, within its snap zone, and that crossing.
fn crossing(sketch: &Sketch, oval: Oval, cursor: Cursor) -> Option<(Uuid, Point2D)> {
    let reach = ENTITY_SNAP_PX / cursor.px_per_world.max(1e-9);
    let on_axis = |axis: Uuid| {
        let (c, first, second) = if axis == X_AXIS {
            (oval.center.y, oval.first.y, oval.second.y)
        } else {
            (oval.center.x, oval.first.x, oval.second.x)
        };
        let turn = second.atan2(first);
        let half = (-c / first.hypot(second)).acos();
        [turn - half, turn + half]
            .into_iter()
            .filter(|angle| angle.is_finite())
            .map(move |angle| (axis, oval.at(angle)))
    };
    sketch
        .entities
        .iter()
        .filter(|(id, _)| sketch.text(*id).is_none())
        .flat_map(|(id, entity)| {
            oval_crossings(sketch, whole(oval), entity)
                .into_iter()
                .map(move |at| (*id, at))
        })
        .chain(on_axis(X_AXIS))
        .chain(on_axis(Y_AXIS))
        .filter(|(_, at)| dist2d(*at, cursor.pos) <= reach)
        .min_by(|a, b| dist2d(a.1, cursor.pos).total_cmp(&dist2d(b.1, cursor.pos)))
}

/// Adds the arc from `start` to the end at `at`, held on the curve `on`, the way the cursor turned.
#[allow(clippy::too_many_arguments)]
fn arc(
    state: &ToolState,
    [center, major, start]: [&Placed; 3],
    minor: f64,
    (at, on): (Point2D, Option<Uuid>),
    ids: &mut Ids,
    classified: &mut Classified,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let (point, entity) = (ids.take(), ids.take());
    let (mut changes, mut inferred) = placed_changes([center, major, start]);
    changes.push(add_point(point, at));
    let (from, to) = if state.sweep < 0.0 {
        (point, start.point)
    } else {
        (start.point, point)
    };
    changes.push(SketchChange::AddEntity {
        id: entity,
        entity: SketchEntity::EllipticalArc {
            center: center.point,
            major: major.point,
            minor,
            start: from,
            end: to,
        },
    });
    proposal.hints = add_inferred(
        sketch,
        on.map(|entity| SketchConstraint::PointOnEntity { point, entity })
            .into_iter()
            .collect(),
        point,
        (&mut changes, &mut inferred),
        ids,
        classified,
    );
    proposal.pending = vec![];
    proposal.guide = vec![];
    let radii = [dist2d(center.pos, major.pos), minor];
    proposal.sizes = sizes(center.point, major.point, entity, radii);
    proposal.output = committed(changes, inferred);
}
