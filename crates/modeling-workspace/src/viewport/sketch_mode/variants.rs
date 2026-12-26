//! The drawing tool variants beside the plain tools, and the slot.

use std::f64::consts::{PI, TAU};

use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_polygon::{
    polygon_part, polygon_with_center, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::profile::circle_crossings;
use modeling_module::session_data::SketchTool;
use uuid::Uuid;

use super::{
    add_inferred, add_point, arc_polyline, circumcenter, dist2d, end_tangent, holds_point,
    infer_drawn, is_fixed, materialize, placed_changes, point_pos, rectangle, rim_tangent,
    Classified, Cursor, Ids, Placed, Proposal, ToolOutput, ToolState,
};
use crate::viewport::inference::ENTITY_SNAP_PX;

/// Unit vector from `a` to `b`, `None` for coincident points.
pub(super) fn unit(a: Point2D, b: Point2D) -> Option<(f64, f64)> {
    let length = dist2d(a, b);
    (length > 1e-12).then_some(((b.x - a.x) / length, (b.y - a.y) / length))
}

pub(super) const fn along(from: Point2D, (dx, dy): (f64, f64), t: f64) -> Point2D {
    Point2D::new(dx.mul_add(t, from.x), dy.mul_add(t, from.y))
}

/// The left normal of the unit direction `d`.
pub(super) const fn left((dx, dy): (f64, f64)) -> (f64, f64) {
    (-dy, dx)
}

pub(super) fn dot((ax, ay): (f64, f64), b: Point2D, from: Point2D) -> f64 {
    ax.mul_add(b.x - from.x, ay * (b.y - from.y))
}

pub(super) const fn line(id: Uuid, start: Uuid, end: Uuid) -> SketchChange {
    SketchChange::AddEntity {
        id,
        entity: SketchEntity::Line { start, end },
    }
}

fn constrain(ids: &mut Ids, constraint: SketchConstraint) -> SketchChange {
    SketchChange::AddConstraint {
        id: ids.take(),
        constraint,
    }
}

pub(super) const fn committed(
    changes: Vec<SketchChange>,
    inferred: Vec<(Uuid, Uuid)>,
) -> ToolOutput {
    ToolOutput {
        changes,
        inferred,
        committed: true,
        finished: false,
        formulas: Vec::new(),
    }
}

/// Places a clicked point where inference puts it, with a line from `from` to it when given.
fn place(
    sketch: &Sketch,
    state: &ToolState,
    from: Option<&Placed>,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
) -> (Placed, Vec<SketchConstraint>) {
    let subject = ids.take();
    let line_id = from.map(|_| ids.take());
    let mut shape = placed_changes(&state.pending).0;
    shape.push(add_point(subject, cursor.pos));
    if let (Some(id), Some(from)) = (line_id, from) {
        shape.push(line(id, from.point, subject));
    }
    let inference = infer_drawn(sketch, &shape, subject, cursor, classified, state, None);
    let mut placed = materialize(sketch, subject, &inference, ids);
    if let (Some(line_id), Some(from)) = (line_id, from) {
        placed.changes.push(line(line_id, from.point, placed.point));
        for constraint in inference
            .constraints
            .iter()
            .filter(|c| !holds_point(c, subject))
        {
            let id = ids.take();
            placed.changes.push(SketchChange::AddConstraint {
                id,
                constraint: constraint.clone(),
            });
            placed.inferred.push((id, line_id));
        }
    }
    (placed, inference.constraints)
}

/// The first entity a placed point's changes add, its line from the point before.
fn added_line(placed: &Placed) -> Option<Uuid> {
    placed.changes.iter().find_map(|change| match change {
        SketchChange::AddEntity { id, .. } => Some(*id),
        _ => None,
    })
}

/// A click that only gives a position on a rim: the stored point or origin it landed on, else a point never added, and what held it.
fn rim_click(
    sketch: &Sketch,
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
) -> (Placed, Vec<SketchConstraint>, Option<SketchConstraint>) {
    let subject = ids.take();
    let inference = infer_drawn(
        sketch,
        &[add_point(subject, cursor.pos)],
        subject,
        cursor,
        classified,
        state,
        None,
    );
    let landing = inference.constraints.first().cloned();
    let on = match landing {
        Some(SketchConstraint::Coincident { a, b }) if a == subject => Some(b),
        _ => None,
    };
    let placed = Placed {
        point: on.unwrap_or(subject),
        pos: inference.pos,
        changes: vec![],
        inferred: vec![],
    };
    (
        placed,
        on.into_iter()
            .map(|point| SketchConstraint::PointOnEntity {
                point,
                entity: subject,
            })
            .collect(),
        landing,
    )
}

/// Whether a rim click landed on a point that the circle should pass through.
fn landed(sketch: &Sketch, click: &Placed) -> bool {
    click.point == ORIGIN || sketch.points.iter().any(|(id, _)| *id == click.point)
}

/// The proposal of a variant's click.
pub(super) fn draw(
    tool: SketchTool,
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    match tool {
        SketchTool::CenterRectangle => {
            center_rectangle(state, ids, classified, cursor, sketch, proposal);
        }
        SketchTool::ThreePointRectangle => {
            three_point_rectangle(state, ids, classified, cursor, sketch, proposal);
        }
        SketchTool::TwoPointCircle | SketchTool::ThreePointCircle => {
            rim_circle(tool, state, ids, classified, cursor, sketch, proposal);
        }
        SketchTool::CenterArc => center_arc(state, ids, classified, cursor, sketch, proposal),
        SketchTool::TangentArc => tangent_arc(state, ids, classified, cursor, sketch, proposal),
        SketchTool::Slot => slot(state, ids, classified, cursor, sketch, proposal),
        SketchTool::Polygon | SketchTool::CircumscribedPolygon => {
            polygon(tool, state, ids, classified, cursor, sketch, proposal);
        }
        _ => {}
    }
}

/// Places the next point of a shape that needs more clicks.
pub(super) fn push_point(
    state: &ToolState,
    from: Option<&Placed>,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let (placed, hints) = place(sketch, state, from, ids, classified, cursor);
    if state
        .pending
        .iter()
        .any(|before| dist2d(before.pos, placed.pos) < 1e-12)
    {
        return;
    }
    proposal.pos = placed.pos;
    proposal.hints = hints;
    proposal.pending.push(placed);
}

fn center_rectangle(
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let Some(center) = state.pending.first() else {
        push_point(state, None, ids, classified, cursor, sketch, proposal);
        return;
    };
    let (corner, hints) = place(sketch, state, None, ids, classified, cursor);
    proposal.pos = corner.pos;
    proposal.hints = hints;
    let (c, p) = (center.pos, corner.pos);
    let opposite_pos = Point2D::new(2.0f64.mul_add(c.x, -p.x), 2.0f64.mul_add(c.y, -p.y));
    let opposite_id = ids.take();
    let opposite = Placed {
        point: opposite_id,
        pos: opposite_pos,
        changes: vec![add_point(opposite_id, opposite_pos)],
        inferred: vec![],
    };
    let Some((mut output, [p0, p1, p2, p3])) = rectangle(&corner, &opposite, ids) else {
        proposal.guide = vec![
            p,
            Point2D::new(opposite_pos.x, p.y),
            opposite_pos,
            Point2D::new(p.x, opposite_pos.y),
            p,
        ];
        return;
    };
    proposal.pending = vec![];
    // The sides away from the cursor hold the sizes, so their values stay reachable.
    proposal.sizes = super::sizes::rectangle_sizes((p2, p3), (p1, p2), p, opposite_pos);
    let (center_changes, center_inferred) = placed_changes([center]);
    output.changes.extend(center_changes);
    output.inferred.extend(center_inferred);
    let (d1, d2) = (ids.take(), ids.take());
    output.changes.extend([
        line(d1, p0, p2),
        line(d2, p1, p3),
        SketchChange::SetConstruction {
            id: d1,
            construction: true,
        },
        SketchChange::SetConstruction {
            id: d2,
            construction: true,
        },
    ]);
    output.changes.push(constrain(
        ids,
        SketchConstraint::Midpoint {
            point: center.point,
            line: d1,
        },
    ));
    proposal.output = output;
}

fn three_point_rectangle(
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let [first, second] = state.pending.as_slice() else {
        let from = state.pending.first();
        push_point(state, from, ids, classified, cursor, sketch, proposal);
        return;
    };
    let (a, b) = (first.pos, second.pos);
    let Some(side) = unit(a, b) else { return };
    let normal = left(side);
    let depth = dot(normal, cursor.pos, a);
    let (c, d) = (along(b, normal, depth), along(a, normal, depth));
    if depth.abs() < 1e-12 {
        proposal.guide = vec![a, b];
        return;
    }
    proposal.pending = vec![];
    let Some(l0) = added_line(second) else { return };
    let (mut changes, inferred) = placed_changes([first, second]);
    let (p2, p3) = (ids.take(), ids.take());
    let (l1, l2, l3) = (ids.take(), ids.take(), ids.take());
    changes.extend([
        add_point(p2, c),
        add_point(p3, d),
        line(l1, second.point, p2),
        line(l2, p2, p3),
        line(l3, p3, first.point),
    ]);
    for constraint in [
        SketchConstraint::Perpendicular { a: l0, b: l1 },
        SketchConstraint::Parallel { a: l0, b: l2 },
        SketchConstraint::Parallel { a: l1, b: l3 },
    ] {
        changes.push(constrain(ids, constraint));
    }
    proposal.output = committed(changes, inferred);
}

fn rim_circle(
    tool: SketchTool,
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let (click, hints, landing) = rim_click(sketch, state, ids, classified, cursor);
    proposal.pos = click.pos;
    let clicks: Vec<&Placed> = state.pending.iter().chain([&click]).collect();
    let needed = if tool == SketchTool::TwoPointCircle {
        2
    } else {
        3
    };
    if clicks.len() < needed {
        if state
            .pending
            .iter()
            .any(|before| dist2d(before.pos, click.pos) < 1e-12)
        {
            return;
        }
        proposal.hints = hints;
        proposal.pending = clicks.into_iter().cloned().collect();
        return;
    }
    let circle = match clicks.as_slice() {
        [a, b] => Some((
            Point2D::new(
                f64::midpoint(a.pos.x, b.pos.x),
                f64::midpoint(a.pos.y, b.pos.y),
            ),
            dist2d(a.pos, b.pos) / 2.0,
        )),
        [a, b, c] => {
            circumcenter(a.pos, b.pos, c.pos).map(|center| (center, dist2d(center, a.pos)))
        }
        _ => None,
    };
    let Some((center, radius)) = circle.filter(|(_, r)| *r > 1e-12) else {
        proposal.guide = clicks.iter().map(|c| c.pos).collect();
        return;
    };
    proposal.pending = vec![];
    let (center_id, circle_id) = (ids.take(), ids.take());
    let mut changes = vec![
        add_point(center_id, center),
        SketchChange::AddEntity {
            id: circle_id,
            entity: SketchEntity::Circle {
                center: center_id,
                radius,
            },
        },
    ];
    let mut through: Vec<SketchConstraint> = vec![];
    for click in clicks.iter().filter(|c| landed(sketch, c)) {
        let on = SketchConstraint::PointOnEntity {
            point: click.point,
            entity: circle_id,
        };
        if !through.contains(&on) {
            through.push(on);
        }
    }
    through.extend(rim_tangent(
        sketch,
        landing.as_ref(),
        circle_id,
        center,
        click.pos,
        cursor.px_per_world,
    ));
    let mut inferred = vec![];
    proposal.hints = add_inferred(
        sketch,
        through,
        circle_id,
        (&mut changes, &mut inferred),
        ids,
        classified,
    );
    proposal.output = committed(changes, inferred);
}

/// Follows the cursor around the center of an arc drawn from it, so the arc runs the way it turned.
pub(super) fn track_sweep(state: &mut ToolState, cursor: Point2D) {
    let ([center, start] | [center, _, _, start]) = state.pending.as_slice() else {
        state.sweep = 0.0;
        return;
    };
    let (c, s) = (center.pos, start.pos);
    if dist2d(c, cursor) < 1e-12 {
        return;
    }
    let angle = (cursor.y - c.y).atan2(cursor.x - c.x) - (s.y - c.y).atan2(s.x - c.x);
    let turn = (angle - state.sweep + PI).rem_euclid(TAU) - PI;
    state.sweep += turn;
}

fn center_arc(
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let [center, start] = state.pending.as_slice() else {
        push_point(state, None, ids, classified, cursor, sketch, proposal);
        if let [center, start] = proposal.pending.as_slice() {
            proposal.guide = arc_polyline(center.pos, dist2d(center.pos, start.pos), 0.0, TAU);
        }
        return;
    };
    let (c, s) = (center.pos, start.pos);
    let radius = dist2d(c, s);
    let Some(direction) = unit(c, cursor.pos) else {
        return;
    };
    let landing = (!state.free)
        .then(|| end_on_curve(sketch, c, radius, cursor))
        .flatten();
    let end = landing.map_or_else(|| along(c, direction, radius), |(_, at)| at);
    proposal.pos = end;
    if dist2d(end, s) < 1e-9 * radius.max(1.0) {
        proposal.guide = arc_polyline(c, radius, 0.0, TAU);
        return;
    }
    proposal.pending = vec![];
    let (end_id, arc) = (ids.take(), ids.take());
    let (mut changes, mut inferred) = placed_changes([center, start]);
    changes.push(add_point(end_id, end));
    let on_curve = landing.map(|(entity, _)| SketchConstraint::PointOnEntity {
        point: end_id,
        entity,
    });
    let (from, to) = if state.sweep < 0.0 {
        (end_id, start.point)
    } else {
        (start.point, end_id)
    };
    changes.push(SketchChange::AddEntity {
        id: arc,
        entity: SketchEntity::Arc {
            center: center.point,
            start: from,
            end: to,
        },
    });
    let hints = end_tangent(sketch, start.point, s, c, arc)
        .filter(|_| !state.free)
        .into_iter()
        .collect();
    proposal.hints = add_inferred(
        sketch,
        hints,
        arc,
        (&mut changes, &mut inferred),
        ids,
        classified,
    );
    proposal.hints.extend(add_inferred(
        sketch,
        on_curve.into_iter().collect(),
        end_id,
        (&mut changes, &mut inferred),
        ids,
        classified,
    ));
    proposal.output = committed(changes, inferred);
}

/// The curve or axis whose crossing with the circle around `c` lies nearest the cursor, within its snap zone, and that crossing.
fn end_on_curve(
    sketch: &Sketch,
    c: Point2D,
    radius: f64,
    cursor: Cursor,
) -> Option<(Uuid, Point2D)> {
    let reach = ENTITY_SNAP_PX / cursor.px_per_world.max(1e-9);
    let on_axis = |axis: Uuid, off: f64| {
        let half = radius.mul_add(radius, -off * off);
        (half >= 0.0)
            .then(|| [-half.sqrt(), half.sqrt()])
            .into_iter()
            .flatten()
            .map(move |along| {
                let at = if axis == X_AXIS {
                    Point2D::new(c.x + along, 0.0)
                } else {
                    Point2D::new(0.0, c.y + along)
                };
                (axis, at)
            })
    };
    sketch
        .entities
        .iter()
        .flat_map(|(id, entity)| {
            circle_crossings(sketch, c, radius, entity)
                .into_iter()
                .map(move |at| (*id, at))
        })
        .chain(on_axis(X_AXIS, c.y))
        .chain(on_axis(Y_AXIS, c.x))
        .filter(|(_, at)| dist2d(*at, cursor.pos) <= reach)
        .min_by(|a, b| dist2d(a.1, cursor.pos).total_cmp(&dist2d(b.1, cursor.pos)))
}

/// The last drawn line or arc ending at `point`, the direction it leaves it in and an arc's center.
fn leaving(sketch: &Sketch, point: Uuid) -> Option<(Uuid, (f64, f64), Option<Point2D>)> {
    let pos = |id| point_pos(sketch, id, &[]);
    sketch
        .entities
        .iter()
        .rev()
        .find_map(|(id, entity)| match *entity {
            SketchEntity::Line { start, end } if end == point => {
                Some((*id, unit(pos(start)?, pos(end)?)?, None))
            }
            SketchEntity::Line { start, end } if start == point => {
                Some((*id, unit(pos(end)?, pos(start)?)?, None))
            }
            SketchEntity::Arc { center, start, end } if end == point || start == point => {
                let c = pos(center)?;
                let radial = unit(c, pos(point)?)?;
                let ccw = left(radial);
                let direction = if end == point { ccw } else { (-ccw.0, -ccw.1) };
                Some((*id, direction, Some(c)))
            }
            _ => None,
        })
}

fn tangent_arc(
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let Some(start) = state.pending.first() else {
        let (click, ..) = rim_click(sketch, state, ids, classified, cursor);
        proposal.pos = click.pos;
        let curve = leaving(sketch, click.point).map(|(curve, ..)| curve);
        if let Some(curve) = curve.filter(|_| {
            click.point != ORIGIN && landed(sketch, &click) && !is_fixed(sketch, click.point)
        }) {
            proposal.hints = vec![SketchConstraint::Tangent {
                a: curve,
                b: ids.take(),
                internal: false,
            }];
            proposal.pending = vec![click];
        }
        return;
    };
    let Some((curve, direction, old_center)) = leaving(sketch, start.point) else {
        return;
    };
    let (end, hints) = place(sketch, state, None, ids, classified, cursor);
    proposal.pos = end.pos;
    let (p, e) = (start.pos, end.pos);
    let normal = left(direction);
    let chord = dist2d(p, e);
    let across = dot(normal, e, p);
    if chord < 1e-12 || across.abs() < 1e-9 * chord {
        proposal.hints = hints;
        proposal.guide = vec![p, e];
        return;
    }
    let center = along(p, normal, chord * chord / (2.0 * across));
    proposal.pending = vec![];
    proposal.hints = hints;
    let (center_id, arc) = (ids.take(), ids.take());
    let (mut changes, inferred) = placed_changes([&end]);
    changes.push(add_point(center_id, center));
    let (from, to) = if across > 0.0 {
        (start.point, end.point)
    } else {
        (end.point, start.point)
    };
    changes.push(SketchChange::AddEntity {
        id: arc,
        entity: SketchEntity::Arc {
            center: center_id,
            start: from,
            end: to,
        },
    });
    let internal = old_center.is_some_and(|old| {
        (old.x - p.x).mul_add(center.x - p.x, (old.y - p.y) * (center.y - p.y)) > 0.0
    });
    changes.push(constrain(
        ids,
        SketchConstraint::Tangent {
            a: curve,
            b: arc,
            internal,
        },
    ));
    proposal.output = committed(changes, inferred);
}

fn slot(
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let [first, second] = state.pending.as_slice() else {
        push_point(
            state,
            state.pending.first(),
            ids,
            classified,
            cursor,
            sketch,
            proposal,
        );
        if let [_, second] = proposal.pending.as_mut_slice() {
            if let Some(centerline) = added_line(second) {
                second.changes.push(SketchChange::SetConstruction {
                    id: centerline,
                    construction: true,
                });
            }
        }
        return;
    };
    let (c1, c2) = (first.pos, second.pos);
    let Some(axis) = unit(c1, c2) else { return };
    let normal = left(axis);
    let radius = dot(normal, cursor.pos, c1).abs();
    if radius < 1e-12 {
        proposal.guide = vec![c1, c2];
        return;
    }
    proposal.pending = vec![];
    let (mut changes, inferred) = placed_changes([first, second]);
    let corners = [
        along(c1, normal, radius),
        along(c2, normal, radius),
        along(c2, normal, -radius),
        along(c1, normal, -radius),
    ];
    let [a, b, c, d] = corners.map(|pos| {
        let id = ids.take();
        changes.push(add_point(id, pos));
        id
    });
    let (top, bottom, arc1, arc2) = (ids.take(), ids.take(), ids.take(), ids.take());
    changes.extend([
        line(top, a, b),
        line(bottom, c, d),
        SketchChange::AddEntity {
            id: arc1,
            entity: SketchEntity::Arc {
                center: first.point,
                start: a,
                end: d,
            },
        },
        SketchChange::AddEntity {
            id: arc2,
            entity: SketchEntity::Arc {
                center: second.point,
                start: c,
                end: b,
            },
        },
    ]);
    for constraint in [
        SketchConstraint::Tangent {
            a: top,
            b: arc1,
            internal: false,
        },
        SketchConstraint::Tangent {
            a: top,
            b: arc2,
            internal: false,
        },
        SketchConstraint::Tangent {
            a: bottom,
            b: arc1,
            internal: false,
        },
        SketchConstraint::Tangent {
            a: bottom,
            b: arc2,
            internal: false,
        },
        SketchConstraint::EqualRadius { a: arc1, b: arc2 },
    ] {
        changes.push(constrain(ids, constraint));
    }
    proposal.output = committed(changes, inferred);
}

/// A regular polygon around its center click, through the corner or the side middle of the second click.
fn polygon(
    tool: SketchTool,
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let Some(center) = state.pending.first() else {
        push_point(state, None, ids, classified, cursor, sketch, proposal);
        return;
    };
    let fit = if tool == SketchTool::Polygon {
        PolygonFit::Inscribed
    } else {
        PolygonFit::Circumscribed
    };
    let own_center = center
        .changes
        .first()
        .is_some_and(|c| matches!(c, SketchChange::AddPoint { id, .. } if *id == center.point));
    let id = if own_center {
        polygon_with_center(center.point)
    } else {
        ids.take()
    };
    let first = polygon_part(id, PolygonPart::Corner(0));
    let (mut changes, mut inferred) = placed_changes([center]);
    let inference = infer_drawn(
        sketch,
        &[changes.clone(), vec![add_point(first, cursor.pos)]].concat(),
        first,
        cursor,
        classified,
        state,
        Some(center.pos),
    );
    let at = inference.pos;
    proposal.pos = at;
    let sides = state.sides();
    if !SketchPolygon::accepts_sides(f64::from(sides)) {
        proposal.guide = vec![center.pos];
        return;
    }
    if dist2d(center.pos, at) < 1e-12 {
        proposal.guide = vec![center.pos];
        return;
    }
    proposal.pending = vec![];
    let shape = SketchPolygon {
        center: center.point,
        sides,
        fit,
    };
    proposal.sizes = vec![SketchConstraint::Radius {
        entity: polygon_part(id, PolygonPart::Circle),
        value: dist2d(center.pos, at),
    }];
    changes.push(add_point(first, shape.first_corner(center.pos, at)));
    changes.push(SketchChange::SetPolygon { id, polygon: shape });
    if fit == PolygonFit::Inscribed {
        let held: Vec<SketchConstraint> = inference
            .constraints
            .iter()
            .filter(|c| holds_point(c, first))
            .take(1)
            .cloned()
            .collect();
        proposal.hints = add_inferred(
            sketch,
            held,
            first,
            (&mut changes, &mut inferred),
            ids,
            classified,
        );
    }
    proposal.output = committed(changes, inferred);
}
