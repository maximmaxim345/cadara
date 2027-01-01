//! Trim and extend: sketch cleanup expressed as plain [`SketchChange`]s.
//!
//! Trim removes the clicked piece of a curve split by intersections and keeps
//! the entity's id on what is left. Extend takes the end of a line, arc or
//! spline forward to the first entity it would hit.

use super::sketch::{Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint};
use super::sketch_solve::{solve_sketch, taking_freedom, touch_point};
use super::sketch_spline::{freed_arms, freed_sides, part_of, run_on_changes, CutEnd};
use crate::free_curve::Chain;
use crate::operation::Operation;
use crate::oval::OvalPart;
use crate::profile::{
    circle_crossings, oval_crossings, pieces, segment_crossings, FragmentCurve, Piece,
};
use sketch_solver::{math, SolveStatus};
use std::f64::consts::TAU;
use uuid::Uuid;

fn cross(a: Point2D, b: Point2D) -> f64 {
    math::mul_add(a.x, b.y, -(a.y * b.x))
}

/// Reuses an existing sketch point at the position for an end of `entity`, or mints one via
/// `next_id`. A point that moves with copies placed from `entity` would place them from themselves.
fn point_at(
    sketch: &Sketch,
    entity: Uuid,
    added: &mut Vec<(Uuid, Point2D)>,
    changes: &mut Vec<SketchChange>,
    pos: Point2D,
    next_id: &mut impl FnMut() -> Uuid,
) -> Uuid {
    if let Some((id, _)) = sketch
        .points
        .iter()
        .find(|(id, p)| p.pos.distance(pos) < 1e-7 && !sketch.follows_from(*id, entity))
    {
        return *id;
    }
    if let Some((id, _)) = added.iter().find(|(_, p)| p.distance(pos) < 1e-7) {
        return *id;
    }
    let id = next_id();
    added.push((id, pos));
    changes.push(SketchChange::AddPoint {
        id,
        point: SketchPoint { pos, fixed: false },
    });
    id
}

/// Changes removing the piece of `entity` nearest to `at`, the rest keeping
/// the entity's id and running where it ran.
///
/// A circle becomes an arc, an ellipse an elliptical arc and a closed spline
/// an open one. The new ends are held on the curves that cut them.
#[must_use]
pub fn trim_changes(
    sketch: &Sketch,
    entity: Uuid,
    at: Point2D,
    next_id: impl FnMut() -> Uuid,
) -> Option<Vec<SketchChange>> {
    let mut changes = trim_steps(sketch, entity, at, next_id)?;
    let orphans = orphaned(sketch, &changes);
    changes.extend(
        orphans
            .into_iter()
            .map(|id| SketchChange::DeleteConstraint { id }),
    );
    Some(changes)
}

impl Sketch {
    /// The circle arc `id` was trimmed from.
    fn circle_of(&self, id: Uuid) -> Option<Uuid> {
        let (_, circle) = self.from_circles.iter().find(|(arc, _)| *arc == id)?;
        Some(*circle)
    }

    /// The curve that met arc `id` at its start before a fillet or a chamfer took that corner.
    pub(crate) fn rounded_with(&self, id: Uuid) -> Option<Uuid> {
        let Some(SketchEntity::Arc { start, .. }) = self.entity(id) else {
            return None;
        };
        let mut corners = self.fillets.iter().flat_map(|(_, fillet)| &fillet.corners);
        corners.find_map(|corner| {
            let at =
                (corner.sides.iter()).position(|side| side.curve == id && side.end == start)?;
            Some(corner.sides[1 - at].curve)
        })
    }

    /// The changes making `entity` the definition of entity `id`. They record its circle again, as
    /// an undo below them can take back the trim that did.
    pub(super) fn redefined(&self, id: Uuid, entity: SketchEntity) -> Vec<SketchChange> {
        let circle = self.circle_of(id);
        let recorded = circle.map(|circle| SketchChange::SetFromCircle { id, circle });
        let mut changes = vec![SketchChange::SetEntity { id, entity }];
        changes.extend(recorded);
        changes
    }
}

/// The constraints left after `changes` that refer to geometry they delete.
fn orphaned(sketch: &Sketch, changes: &[SketchChange]) -> Vec<Uuid> {
    let mut after = sketch.clone();
    for change in changes {
        after.apply_change(change.clone());
    }
    let exists = |s: &Sketch, id: Uuid| s.point_position(id).is_some() || s.entity(id).is_some();
    after
        .constraints
        .iter()
        .filter(|(_, c)| {
            c.refs()
                .into_iter()
                .any(|r| exists(sketch, r) && !exists(&after, r))
        })
        .map(|(id, _)| *id)
        .collect()
}

#[allow(clippy::too_many_lines, reason = "one arm per entity kind")]
fn trim_steps(
    sketch: &Sketch,
    entity: Uuid,
    at: Point2D,
    mut next_id: impl FnMut() -> Uuid,
) -> Option<Vec<SketchChange>> {
    let (definition, pieces, clicked) = trimmed(sketch, entity, at)?;
    // Nothing to split at: trimming deletes the whole entity.
    if pieces.len() < 2 {
        return Some(whole_deletion(sketch, entity, &definition));
    }
    let definition = &definition;
    if let SketchEntity::Spline { closed, .. } = definition {
        return trim_spline(sketch, entity, *closed, &pieces, clicked, next_id);
    }
    let circle = matches!(
        definition,
        SketchEntity::Circle { .. } | SketchEntity::Ellipse { .. }
    );
    let (cut_pos, resume_pos) = pieces[clicked].curve.ends();
    let [cut_by, resume_by] = &pieces[clicked].cutters;
    let mut added: Vec<(Uuid, Point2D)> = Vec::new();
    let mut changes = Vec::new();
    let mut end_at = |pos, by: &[Uuid], changes: &mut Vec<SketchChange>| {
        cut_end(sketch, entity, &mut added, changes, pos, by, &mut next_id)
    };
    let cut = (circle || clicked > 0).then(|| end_at(cut_pos, cut_by, &mut changes));
    let resume =
        (circle || clicked + 1 < pieces.len()).then(|| end_at(resume_pos, resume_by, &mut changes));
    let piece = |start: Uuid, end: Uuid| match *definition {
        SketchEntity::Line { .. } => SketchEntity::Line { start, end },
        SketchEntity::Arc { center, .. } | SketchEntity::Circle { center, .. } => {
            SketchEntity::Arc { center, start, end }
        }
        SketchEntity::Ellipse {
            center,
            major,
            minor,
        }
        | SketchEntity::EllipticalArc {
            center,
            major,
            minor,
            ..
        } => SketchEntity::EllipticalArc {
            center,
            major,
            minor,
            start,
            end,
        },
        SketchEntity::Spline { .. }
        | SketchEntity::Curve(_)
        | SketchEntity::Text(_)
        | SketchEntity::Projected { .. } => {
            unreachable!("splines are cut above, texts and projected edges are refused")
        }
    };
    if matches!(
        definition,
        SketchEntity::Line { .. } | SketchEntity::Arc { .. }
    ) {
        changes.extend(
            length_constraints(sketch, entity).map(|id| SketchChange::DeleteConstraint { id }),
        );
    }
    let (mut left_behind, mut removed) = (None, None);
    let ends = match (definition, cut, resume) {
        (SketchEntity::Circle { .. } | SketchEntity::Ellipse { .. }, Some(end), Some(start)) => {
            changes.push(SketchChange::SetEntity {
                id: entity,
                entity: piece(start, end),
            });
            changes.push(SketchChange::SetFromCircle {
                id: entity,
                circle: entity,
            });
            vec![start, end]
        }
        (
            SketchEntity::Line { start, end }
            | SketchEntity::Arc { start, end, .. }
            | SketchEntity::EllipticalArc { start, end, .. },
            Some(cut),
            resume,
        ) => {
            changes.extend(sketch.redefined(entity, piece(*start, cut)));
            let mut ends = vec![cut];
            if let Some(resume) = resume {
                let id = next_id();
                changes.push(SketchChange::AddEntity {
                    id,
                    entity: piece(resume, *end),
                });
                changes.extend(split_marks(sketch, entity, id, &mut next_id));
                changes.extend(
                    (sketch.circle_of(entity))
                        .map(|circle| SketchChange::SetFromCircle { id, circle }),
                );
                if !matches!(definition, SketchEntity::Line { .. }) {
                    changes.push(SketchChange::AddConstraint {
                        id: next_id(),
                        constraint: SketchConstraint::EqualRadius { a: entity, b: id },
                    });
                    // The new arc lies on the old circle or ellipse, so it holds its start there too.
                    ends.push(resume);
                }
            } else if used_elsewhere(sketch, entity, *end) {
                left_behind = Some(*end);
            } else {
                removed = Some(*end);
                changes.extend(removed_point(sketch, &definition.points(), *end));
            }
            ends
        }
        (
            SketchEntity::Line { start, end }
            | SketchEntity::Arc { start, end, .. }
            | SketchEntity::EllipticalArc { start, end, .. },
            None,
            Some(resume),
        ) => {
            changes.extend(sketch.redefined(entity, piece(resume, *end)));
            if used_elsewhere(sketch, entity, *start) {
                left_behind = Some(*start);
            } else {
                removed = Some(*start);
                changes.extend(removed_point(sketch, &definition.points(), *start));
            }
            vec![resume]
        }
        _ => unreachable!("a curve split in two keeps a piece beside the clicked one"),
    };
    changes.extend(held_ends(sketch, entity, &ends));
    let holds = trim_holds(sketch, entity, &changes, left_behind, removed, &mut next_id);
    changes.extend(holds);
    Some(changes)
}

/// Changes taking piece `clicked` out of spline `entity`, whose first part keeps the id.
fn trim_spline(
    sketch: &Sketch,
    entity: Uuid,
    closed: bool,
    pieces: &[Piece],
    clicked: usize,
    mut next_id: impl FnMut() -> Uuid,
) -> Option<Vec<SketchChange>> {
    let piece = &pieces[clicked];
    let (cut_pos, resume_pos) = piece.curve.ends();
    let (mut added, mut changes) = (Vec::new(), Vec::new());
    let mut end_at = |param, pos, cutters: &[Uuid], changes: &mut Vec<SketchChange>| CutEnd {
        param,
        point: cut_end(
            sketch,
            entity,
            &mut added,
            changes,
            pos,
            cutters,
            &mut next_id,
        ),
    };
    let [cut_by, resume_by] = &piece.cutters;
    let cut = (closed || clicked > 0).then(|| end_at(piece.span.0, cut_pos, cut_by, &mut changes));
    let resume = (closed || clicked + 1 < pieces.len())
        .then(|| end_at(piece.span.1, resume_pos, resume_by, &mut changes));
    let kept = match (cut, resume) {
        (Some(_), Some(_)) if closed => vec![(resume, cut)],
        (Some(_), Some(_)) => vec![(None, cut), (resume, None)],
        (Some(_), None) => vec![(None, cut)],
        _ => vec![(resume, None)],
    };
    let mut parts = Vec::new();
    for (from, to) in &kept {
        let (through, arms) = part_of(sketch, entity, *from, *to, &mut next_id)?;
        changes.extend(arms);
        changes.extend(freed_sides(sketch, &through));
        parts.push(through);
    }
    let left: Vec<Uuid> = parts.iter().flatten().map(|p| p.point).collect();
    let open = |through: Vec<_>| SketchEntity::Spline {
        through,
        closed: false,
    };
    let mut parts = parts.into_iter();
    let first = parts.next()?;
    // The second part comes first, so the arms it takes over stay in use.
    let second = parts.next().map(|through| (next_id(), through));
    let second_id = second.as_ref().map(|(id, _)| *id);
    if let Some((id, through)) = second {
        changes.push(SketchChange::AddEntity {
            id,
            entity: open(through),
        });
        changes.extend(split_marks(sketch, entity, id, &mut next_id));
    }
    changes.push(SketchChange::SetEntity {
        id: entity,
        entity: open(first),
    });
    let ends: Vec<Uuid> = [cut, resume]
        .into_iter()
        .flatten()
        .map(|c| c.point)
        .collect();
    changes.extend(held_ends(sketch, entity, &ends));
    changes.extend(held_along(
        sketch, entity, piece.span, closed, second_id, &ends,
    ));
    let own: Vec<Uuid> = sketch
        .spline_points(entity)?
        .iter()
        .map(|p| p.point)
        .collect();
    for point in own.iter().filter(|p| !left.contains(p)) {
        if !used_elsewhere(sketch, entity, *point) {
            changes.extend(removed_point(sketch, &own, *point));
        }
    }
    changes.extend(freed_arms(sketch, &changes));
    Some(changes)
}

/// Where on `chain`, the curve of spline `entity`, it runs along `partner`, the other curve of a Tangent.
#[allow(clippy::cast_precision_loss, reason = "a small count")]
fn runs_along_at(sketch: &Sketch, entity: Uuid, chain: &Chain, partner: Uuid) -> Option<f64> {
    const STEPS: usize = 32;
    if let Some(touch) = touch_point(sketch, entity, partner) {
        return Some(chain.nearest(sketch.point_position(touch)?).0);
    }
    let curve = sketch.entity(partner)?;
    let oval = OvalPart::of(sketch, &curve).map(|part| part.oval);
    let other = Chain::of(sketch, &curve);
    // How far `at` lies off the partner, and which way that runs there.
    let beside = |at: Point2D| -> Option<(f64, Point2D)> {
        if let Some(oval) = oval {
            let param = oval.nearest(at);
            return Some((oval.at(param).distance(at), oval.direction(param)));
        }
        if let Some(other) = &other {
            let (param, away) = other.nearest(at);
            return Some((away, other.direction(param)));
        }
        let (from, radius) = match curve {
            SketchEntity::Line { start, end } => {
                let (a, b) = (sketch.point_position(start)?, sketch.point_position(end)?);
                let along = Point2D::new(b.x - a.x, b.y - a.y);
                let across = cross(along, Point2D::new(at.x - a.x, at.y - a.y));
                return Some((across.abs() / a.distance(b), along));
            }
            SketchEntity::Circle { center, radius } => (sketch.point_position(center)?, radius),
            SketchEntity::Arc { center, start, .. } => {
                let center = sketch.point_position(center)?;
                (center, center.distance(sketch.point_position(start)?))
            }
            _ => return None,
        };
        let out = Point2D::new(at.x - from.x, at.y - from.y);
        Some((
            (from.distance(at) - radius).abs(),
            Point2D::new(-out.y, out.x),
        ))
    };
    let size = chain.pieces().iter().map(|p| p.at(0.0).distance(p.at(1.0)));
    let size = size.fold(0.0, f64::max).max(1e-9);
    // A curve can also cross the partner elsewhere, so the direction counts as much as the distance.
    let miss = |param: f64| -> Option<f64> {
        let (away, along) = beside(chain.at(param))?;
        let own = chain.direction(param);
        let long = own.distance(Point2D::default()) * along.distance(Point2D::default());
        let turn = cross(own, along).abs() / long.max(1e-12);
        Some(away / size + turn)
    };
    (0..=chain.pieces().len() * STEPS)
        .map(|step| (step as f64 / STEPS as f64).min(chain.end()))
        .filter_map(|param| Some((param, miss(param)?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(param, _)| param)
}

/// Changes for the points and Tangents held along spline `entity` between its ends: those on the removed `span` come off, those past it go to its second part.
fn held_along(
    sketch: &Sketch,
    entity: Uuid,
    span: (f64, f64),
    closed: bool,
    second: Option<Uuid>,
    ends: &[Uuid],
) -> Vec<SketchChange> {
    let Some(chain) = Chain::of_spline(sketch, entity) else {
        return vec![];
    };
    let removed = |param: f64| {
        let within = |param: f64| (span.0..=span.1).contains(&param);
        within(param) || (closed && within(param + chain.end()))
    };
    sketch
        .constraints
        .iter()
        .filter_map(|(id, constraint)| {
            let param = match *constraint {
                SketchConstraint::PointOnEntity { point, entity: e }
                    if e == entity && !ends.contains(&point) =>
                {
                    chain.nearest(sketch.point_position(point)?).0
                }
                SketchConstraint::Tangent { a, b, .. } if a == entity || b == entity => {
                    let partner = if a == entity { b } else { a };
                    runs_along_at(sketch, entity, &chain, partner)?
                }
                _ => return None,
            };
            if removed(param) {
                return Some(SketchChange::DeleteConstraint { id: *id });
            }
            let second = second.filter(|_| param > span.1)?;
            Some(SketchChange::SetConstraint {
                id: *id,
                constraint: constraint.with_ref(entity, second),
            })
        })
        .collect()
}

/// A new piece inherits Construction and Fix from the curve it came from.
fn split_marks(
    sketch: &Sketch,
    entity: Uuid,
    piece: Uuid,
    mut next_id: impl FnMut() -> Uuid,
) -> impl Iterator<Item = SketchChange> {
    let construction =
        sketch
            .construction
            .contains(&entity)
            .then_some(SketchChange::SetConstruction {
                id: piece,
                construction: true,
            });
    let fix = |geometry| SketchConstraint::Fix { geometry };
    let fixed = sketch
        .has_equivalent(&fix(entity))
        .then(|| SketchChange::AddConstraint {
            id: next_id(),
            constraint: fix(piece),
        });
    construction.into_iter().chain(fixed)
}

/// The constraints that keep the trimmed `entity` where it was and take freedom.
fn trim_holds(
    sketch: &Sketch,
    entity: Uuid,
    changes: &[SketchChange],
    left_behind: Option<Uuid>,
    removed: Option<Uuid>,
    mut next_id: impl FnMut() -> Uuid,
) -> Vec<SketchChange> {
    let holds: Vec<SketchConstraint> = left_behind
        .map(|point| SketchConstraint::PointOnEntity { point, entity })
        .into_iter()
        .chain(
            removed
                .filter(|point| constrained(sketch, entity, *point))
                .and_then(|_| axis_direction(sketch, entity)),
        )
        .collect();
    if holds.is_empty() {
        return vec![];
    }
    let mut trimmed = sketch.clone();
    for change in changes {
        trimmed.apply_change(change.clone());
    }
    let holds = holds
        .into_iter()
        .map(|constraint| SketchChange::AddConstraint {
            id: next_id(),
            constraint,
        })
        .collect();
    taking_freedom(&trimmed, holds).0
}

/// Whether a constraint ties `point` to geometry other than `entity`.
fn constrained(sketch: &Sketch, entity: Uuid, point: Uuid) -> bool {
    sketch.constraints.iter().any(|(_, c)| {
        let refs = c.refs();
        refs.contains(&point) && !refs.contains(&entity)
    })
}

/// Horizontal or Vertical for line `entity` when it runs along that axis.
fn axis_direction(sketch: &Sketch, entity: Uuid) -> Option<SketchConstraint> {
    let SketchEntity::Line { start, end } = sketch.entity(entity)? else {
        return None;
    };
    let (a, b) = (sketch.point_position(start)?, sketch.point_position(end)?);
    let tolerance = 1e-9 * a.distance(b).max(1.0);
    if (a.y - b.y).abs() <= tolerance {
        Some(SketchConstraint::Horizontal { line: entity })
    } else if (a.x - b.x).abs() <= tolerance {
        Some(SketchConstraint::Vertical { line: entity })
    } else {
        None
    }
}

/// The trimmable `entity`, its pieces and the index of the one nearest `at`.
fn trimmed(
    sketch: &Sketch,
    entity: Uuid,
    at: Point2D,
) -> Option<(SketchEntity, Vec<Piece>, usize)> {
    let definition = sketch.entity(entity)?;
    if sketch.pattern_copy(entity).is_some()
        || sketch.polygon_of(entity).is_some()
        || matches!(
            definition,
            SketchEntity::Curve(_) | SketchEntity::Text(_) | SketchEntity::Projected { .. }
        )
    {
        return None;
    }
    let pieces = pieces(sketch, entity);
    let clicked = pieces
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.curve.distance(at).total_cmp(&b.curve.distance(at)))
        .map_or(0, |(index, _)| index);
    Some((definition, pieces, clicked))
}

/// The piece of `entity` a trim at `at` removes, the whole curve when nothing cuts it.
#[must_use]
pub fn trimmed_piece(sketch: &Sketch, entity: Uuid, at: Point2D) -> Option<FragmentCurve> {
    let (_, pieces, clicked) = trimmed(sketch, entity, at)?;
    Some(pieces.into_iter().nth(clicked)?.curve)
}

/// Changes deleting `entity` with its points no other entity uses.
fn whole_deletion(sketch: &Sketch, entity: Uuid, definition: &SketchEntity) -> Vec<SketchChange> {
    let own = definition.points();
    let mut changes = sketch.before_trimming_arc(entity);
    changes.push(SketchChange::DeleteEntity { id: entity });
    let mut after = sketch.clone();
    for change in &changes {
        after.apply_change(change.clone());
    }
    for point in own.iter().filter(|p| !used_elsewhere(sketch, entity, **p)) {
        let more = removed_point(&after, &own, *point);
        for change in &more {
            after.apply_change(change.clone());
        }
        changes.extend(more);
    }
    changes
}

fn used_elsewhere(sketch: &Sketch, entity: Uuid, point: Uuid) -> bool {
    sketch
        .entities
        .iter()
        .any(|(id, e)| *id != entity && e.points().contains(&point))
}

/// The point for a new end of `entity` at `pos`, held on the first of `cutters` unless one of them holds it already.
fn cut_end(
    sketch: &Sketch,
    entity: Uuid,
    added: &mut Vec<(Uuid, Point2D)>,
    changes: &mut Vec<SketchChange>,
    pos: Point2D,
    cutters: &[Uuid],
    next_id: &mut impl FnMut() -> Uuid,
) -> Uuid {
    let point = point_at(sketch, entity, added, changes, pos, next_id);
    let held = cutters.iter().any(|cutter| holds(sketch, *cutter, point));
    // Nothing holds a point on a letter, so an end cut by one alone stays free.
    let mut can_hold = cutters
        .iter()
        .filter(|cutter| sketch.text(**cutter).is_none());
    if let (false, Some(cutter)) = (held, can_hold.next()) {
        changes.push(SketchChange::AddConstraint {
            id: next_id(),
            constraint: SketchConstraint::PointOnEntity {
                point,
                entity: *cutter,
            },
        });
    }
    point
}

/// Whether `point` ends `entity` or a constraint puts it on `entity`.
fn holds(sketch: &Sketch, entity: Uuid, point: Uuid) -> bool {
    let ends = sketch
        .end_points(entity)
        .is_some_and(|ends| ends.contains(&point));
    ends || sketch.constraints.iter().any(|(_, c)| match *c {
        SketchConstraint::PointOnEntity {
            point: p,
            entity: e,
        }
        | SketchConstraint::Midpoint { point: p, line: e } => p == point && e == entity,
        _ => false,
    })
}

/// Deletes the constraints putting `ends` on `entity`, which its pieces now hold as their own ends.
fn held_ends<'a>(
    sketch: &'a Sketch,
    entity: Uuid,
    ends: &'a [Uuid],
) -> impl Iterator<Item = SketchChange> + 'a {
    sketch
        .constraints
        .iter()
        .filter(move |(_, c)| {
            matches!(*c, SketchConstraint::PointOnEntity { point, entity: e }
                if e == entity && ends.contains(&point))
        })
        .map(|(id, _)| SketchChange::DeleteConstraint { id: *id })
}

/// Changes deleting `point`, one of `own`, its constraints moved onto a point coincident with it.
fn removed_point(sketch: &Sketch, own: &[Uuid], point: Uuid) -> Vec<SketchChange> {
    let partner = sketch.constraints.iter().find_map(|(_, c)| match *c {
        SketchConstraint::Coincident { a, b } if a == point && !own.contains(&b) => Some(b),
        SketchConstraint::Coincident { a, b } if b == point && !own.contains(&a) => Some(a),
        _ => None,
    });
    let mut changes = vec![];
    if let Some(partner) = partner {
        for (id, constraint) in &sketch.constraints {
            let refs = constraint.refs();
            if !refs.contains(&point) || refs.contains(&partner) {
                continue;
            }
            changes.push(SketchChange::SetConstraint {
                id: *id,
                constraint: constraint.with_ref(point, partner),
            });
            if sketch.snapped(*id) == Some(point) {
                changes.push(SketchChange::SetAutomatic {
                    id: *id,
                    snapped: Some(partner),
                });
            }
        }
    }
    changes.push(SketchChange::DeletePoint { id: point });
    changes
}

/// Changes putting `constraint` in place of constraint `id`, keeping its id, label, driven state and its snap mapped by `snap`.
pub(crate) fn replaced(
    sketch: &Sketch,
    id: Uuid,
    constraint: SketchConstraint,
    snap: impl Fn(Uuid) -> Uuid,
) -> Vec<SketchChange> {
    let mut changes = vec![
        SketchChange::DeleteConstraint { id },
        SketchChange::AddConstraint { id, constraint },
    ];
    if let Some(at) = sketch.dimension_label(id) {
        changes.push(SketchChange::PlaceDimension { id, at });
    }
    if sketch.is_driven(id) {
        changes.push(SketchChange::SetDriven { id, driven: true });
    }
    if let Some(snapped) = sketch.snapped(id) {
        changes.push(SketchChange::SetAutomatic {
            id,
            snapped: Some(snap(snapped)),
        });
    }
    changes
}

/// Constraints on the length or midpoint of `entity`, which a trim changes.
fn length_constraints(sketch: &Sketch, entity: Uuid) -> impl Iterator<Item = Uuid> + '_ {
    sketch
        .constraints
        .iter()
        .filter(move |(_, c)| match *c {
            SketchConstraint::Midpoint { line, .. } => line == entity,
            SketchConstraint::EqualLength { a, b } => a == entity || b == entity,
            _ => false,
        })
        .map(|(id, _)| *id)
}

/// Why Extend cannot reach the first hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.reason())]
pub enum ExtendError {
    Blocked,
    TooLarge,
}

/// The first hit of Extend, before solving the sketch.
#[derive(Debug)]
pub struct Extension {
    changes: Vec<SketchChange>,
    tip: Uuid,
    pub target: Point2D,
}

impl Extension {
    /// The edit only if the solve lets the end stay at the hit. An end held on a curve, as Trim leaves it on the one
    /// that cut it, lets go of that curve when nothing else holds it back.
    ///
    /// # Errors
    /// An [`ExtendError`] if the sketch does not solve at the hit.
    pub fn changes(mut self, sketch: &Sketch) -> Result<Vec<SketchChange>, ExtendError> {
        let Err(blocked) = self.reaches(sketch) else {
            return Ok(self.changes);
        };
        let held = sketch.constraints.iter().filter(
            |(_, c)| matches!(c, SketchConstraint::PointOnEntity { point, .. } if *point == self.tip),
        );
        let held: Vec<_> = held
            .map(|(id, _)| SketchChange::DeleteConstraint { id: *id })
            .collect();
        if held.is_empty() {
            return Err(blocked);
        }
        self.changes.extend(held);
        self.reaches(sketch)?;
        Ok(self.changes)
    }

    /// Whether the end stays at the hit. A fixed curve takes its new position as fixed, so the end alone cannot tell
    /// whether the sketch solved. One that did not solve before keeps its error, and no solve moves the end.
    fn reaches(&self, sketch: &Sketch) -> Result<(), ExtendError> {
        let mut after = sketch.clone();
        for change in &self.changes {
            after.apply_change(change.clone());
        }
        let solved = solve_sketch(&after, None);
        let hit = solved
            .positions
            .iter()
            .any(|(id, pos)| *id == self.tip && pos.distance(self.target) <= super::JOIN_DISTANCE);
        let solved_before = || solve_sketch(sketch, None).status == SolveStatus::Converged;
        match solved.status {
            SolveStatus::Converged if hit => Ok(()),
            SolveStatus::Inconsistent | SolveStatus::TooLarge if !solved_before() => Ok(()),
            SolveStatus::TooLarge => Err(ExtendError::TooLarge),
            _ => Err(ExtendError::Blocked),
        }
    }
}

/// The changes for Extend, when the curve hits another and the sketch can reach it.
#[must_use]
pub fn extend_changes(
    sketch: &Sketch,
    entity: Uuid,
    endpoint: Uuid,
    next_id: impl FnMut() -> Uuid,
) -> Option<Vec<SketchChange>> {
    extension(sketch, entity, endpoint, next_id)?
        .changes(sketch)
        .ok()
}

/// Changes moving the given endpoint of line or arc `entity` forward along
/// its line, circle or ellipse to the first other entity it hits.
///
/// A spline goes straight on to it through a new point, so the rest of it
/// stays. `None` for a copy or when nothing is hit.
#[must_use]
#[allow(clippy::too_many_lines, reason = "one arm per entity kind")]
pub fn extension(
    sketch: &Sketch,
    entity: Uuid,
    endpoint: Uuid,
    next_id: impl FnMut() -> Uuid,
) -> Option<Extension> {
    if sketch.pattern_copy(entity).is_some()
        || sketch.pattern_copy(endpoint).is_some()
        || sketch.polygon_of(entity).is_some()
    {
        return None;
    }
    let pos = |id: Uuid| sketch.point_position(id);
    let (_, definition) = sketch.entities.iter().find(|(i, _)| *i == entity)?;
    let others = || {
        sketch
            .entities
            .iter()
            .filter(|(id, _)| *id != entity)
            .map(|(_, e)| e)
    };
    let ray_hit = |tip: Point2D, direction: Point2D| -> Option<Point2D> {
        let length = math::hypot(direction.x, direction.y);
        if length <= 1e-12 {
            return None;
        }
        let far = reach(sketch, tip) / length;
        let far = Point2D::new(
            math::mul_add(direction.x, far, tip.x),
            math::mul_add(direction.y, far, tip.y),
        );
        others()
            .flat_map(|other| segment_crossings(sketch, tip, far, other))
            .filter(|p| p.distance(tip) > 1e-7)
            .min_by(|a, b| a.distance(tip).total_cmp(&b.distance(tip)))
    };
    let target = match *definition {
        SketchEntity::Spline {
            ref through,
            closed,
        } => {
            let chain = Chain::of(sketch, definition).filter(|_| !closed)?;
            let end = through.last()?.point == endpoint;
            if !end && through.first()?.point != endpoint {
                return None;
            }
            let param = if end { chain.end() } else { 0.0 };
            let (tip, speed) = (chain.at(param), chain.direction(param));
            let sign = if end { 1.0 } else { -1.0 };
            let hit = ray_hit(tip, Point2D::new(speed.x * sign, speed.y * sign))?;
            let (point, changes) = run_on_changes(sketch, entity, endpoint, hit, next_id)?;
            return Some(Extension {
                changes,
                tip: point,
                target: hit,
            });
        }
        SketchEntity::EllipticalArc { start, end, .. } => {
            let part = OvalPart::of(sketch, definition)?;
            let all = OvalPart {
                start: 0.0,
                sweep: TAU,
                ..part
            };
            let turn = if endpoint == end {
                1.0
            } else if endpoint == start {
                -1.0
            } else {
                return None;
            };
            let gap = TAU - part.sweep;
            let from = part.oval.toward(pos(endpoint)?);
            let swing = others()
                .flat_map(|other| oval_crossings(sketch, all, other))
                .map(|p| ((part.oval.toward(p) - from) * turn).rem_euclid(TAU))
                .filter(|a| *a > 1e-9 && *a < gap - 1e-9)
                .min_by(f64::total_cmp)?;
            part.oval.at(math::mul_add(turn, swing, from))
        }
        SketchEntity::Line { start, end } => {
            let anchor = if start == endpoint {
                end
            } else if end == endpoint {
                start
            } else {
                return None;
            };
            let (base, tip) = (pos(anchor)?, pos(endpoint)?);
            let dir = Point2D::new(tip.x - base.x, tip.y - base.y);
            let length = math::hypot(dir.x, dir.y);
            if length <= 1e-12 {
                return None;
            }
            let scale = reach(sketch, tip) / length;
            let far = Point2D::new(
                math::mul_add(dir.x, scale, tip.x),
                math::mul_add(dir.y, scale, tip.y),
            );
            // Ray parameter of a hit, 1 at the tip.
            let t = others()
                .flat_map(|other| segment_crossings(sketch, tip, far, other))
                .map(|p| {
                    math::mul_add(p.x - base.x, dir.x, (p.y - base.y) * dir.y) / (length * length)
                })
                .filter(|t| *t > 1.0 + 1e-9)
                .min_by(f64::total_cmp)?;
            Point2D::new(
                math::mul_add(dir.x, t, base.x),
                math::mul_add(dir.y, t, base.y),
            )
        }
        SketchEntity::Arc { center, start, end } => {
            let (c, s, e) = (pos(center)?, pos(start)?, pos(end)?);
            let radius = c.distance(s);
            let angle = |p: Point2D| math::atan2(p.y - c.y, p.x - c.x);
            let gap = TAU - (angle(e) - angle(s)).rem_euclid(TAU);
            // Counterclockwise past the end, clockwise past the start.
            let turn = if endpoint == end {
                1.0
            } else if endpoint == start {
                -1.0
            } else {
                return None;
            };
            let from = angle(pos(endpoint)?);
            let swing = others()
                .flat_map(|other| circle_crossings(sketch, c, radius, other))
                .map(|p| ((angle(p) - from) * turn).rem_euclid(TAU))
                .filter(|a| *a > 1e-9 && *a < gap - 1e-9)
                .min_by(f64::total_cmp)?;
            let to = math::mul_add(turn, swing, from);
            Point2D::new(
                math::mul_add(radius, math::cos(to), c.x),
                math::mul_add(radius, math::sin(to), c.y),
            )
        }
        SketchEntity::Circle { .. }
        | SketchEntity::Curve(_)
        | SketchEntity::Text(_)
        | SketchEntity::Ellipse { .. }
        | SketchEntity::Projected { .. } => return None,
    };
    Some(Extension {
        changes: vec![SketchChange::MovePoint {
            id: endpoint,
            pos: target,
        }],
        tip: endpoint,
        target,
    })
}

/// A distance from `from` past which no sketch geometry lies.
fn reach(sketch: &Sketch, from: Point2D) -> f64 {
    let radii = sketch.entities.iter().filter_map(|(_, e)| match e {
        SketchEntity::Arc { center, start, .. } => Some(
            sketch
                .point_position(*center)?
                .distance(sketch.point_position(*start)?),
        ),
        // It may reach past its points, but not past the box around it.
        SketchEntity::Spline { .. } => {
            let [x0, y0, x1, y1] = Chain::of(sketch, e)?.bounds();
            Some(math::hypot(x1 - x0, y1 - y0))
        }
        other => other.saved_radius(),
    });
    let points = sketch.points.iter().map(|(_, p)| p.pos.distance(from));
    1.0 + points.fold(0.0, f64::max) + radii.fold(0.0, f64::max)
}

/// The user constraints and dimensions of `sketch` that `changes` delete, in sketch order,
/// leaving out a Coincident, which goes only with the end it joined.
#[must_use]
pub fn dropped(sketch: &Sketch, changes: &[SketchChange]) -> Vec<Uuid> {
    let mut after = sketch.clone();
    for change in changes {
        after.apply_change(change.clone());
    }
    sketch
        .constraints
        .iter()
        .filter(|(id, constraint)| {
            !sketch.is_automatic(*id)
                && !matches!(constraint, SketchConstraint::Coincident { .. })
                && after.constraints.iter().all(|(i, _)| i != id)
        })
        .map(|(id, _)| *id)
        .collect()
}
