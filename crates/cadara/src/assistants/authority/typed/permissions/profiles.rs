//! History has no command or alias table. Read the dimensions of each new
//! profile at its position in the batch and reproduce the authored geometry
//! without building the Part. The live check compares the entire solved plan.
use super::{receipts::Scoped, Change, ModelingModule, Part};
use design_tools::sketch_edit::{curve_count, without_copies, MOST_CURVES};
use desktop_mcp::policy::sketch_edit::{
    self as wire, Coordinate::Millimeters as Position, Edit as SketchEdit,
    Length::Millimeters as Size, Target,
};
use modeling_module::{
    expression::Parameter,
    free_curve::SAME_POINT,
    number::{Input, Unit},
    operation::{
        extrude::RegionSelection,
        sketch::{
            axis_ends, DistanceAxis, Sketch, SketchChange as S, SketchConstraint as C,
            SketchEntity as Entity, ORIGIN, X_AXIS, Y_AXIS,
        },
        sketch_pattern::{PatternKind, PatternValue, SketchPattern},
        sketch_polygon::{PolygonFit, PolygonPart, SketchPolygon},
        sketch_spline::SplinePoint,
        ModelingChange, ModelingOperation as Feature,
    },
    persistent_data::{PersistentData, Step},
    tool::sketch_pattern::type_of,
};
use project::DataId;
use std::collections::BTreeSet;
use uuid::Uuid;

fn sketch(part: &PersistentData, id: Uuid) -> Option<(&Step, &Sketch)> {
    let mut matching = part.steps().iter().filter(|s| s.id == id);
    let (Some(step), None) = (matching.next(), matching.next()) else {
        return None;
    };
    let Feature::Sketch(s) = &step.operation else {
        return None;
    };
    (!step.suppressed && !id.is_nil()).then_some((step, s))
}

fn edit(change: &Change) -> Option<&S> {
    let (
        _,
        Part::Edit {
            change: ModelingChange::Sketch(change),
            ..
        },
    ) = change.transaction::<ModelingModule>()?
    else {
        return None;
    };
    Some(change)
}

// Look for either cap's derived IDs so changing a single ID (even the
// first center itself) cannot turn a malformed slot into plain point edits.
fn slot(first: Uuid, group: &[Change]) -> bool {
    let Some(S::AddPoint { id: second, .. }) = group.get(1).and_then(edit) else {
        return false;
    };
    *second == Uuid::new_v5(&first, &1_u32.to_be_bytes())
        || matches!(group.get(5).and_then(edit), Some(S::AddPoint { id: last, .. })
            if *last == Uuid::new_v5(&first, &5_u32.to_be_bytes()))
        || matches!(group.get(8).and_then(edit), Some(S::AddEntity { id, entity: Entity::Arc { center, .. } })
            if *id == Uuid::new_v5(center, &8_u32.to_be_bytes()))
}

// Zeroing a coordinate replaces its origin distance with the perpendicular
// alignment, retaining the constraint ID. Only this edit can clear a formula
// after its input has stopped being a dimension.
const fn axis_snap(change: &S) -> Option<(Uuid, Uuid, DistanceAxis)> {
    let S::SetConstraint { id, constraint } = change else {
        return None;
    };
    match constraint {
        C::VerticalPoints { a, b: ORIGIN } => Some((*id, *a, DistanceAxis::Horizontal)),
        C::HorizontalPoints { a, b: ORIGIN } => Some((*id, *a, DistanceAxis::Vertical)),
        _ => None,
    }
}

const fn profile_input(feature: &Feature) -> Option<(Uuid, &RegionSelection)> {
    match feature {
        Feature::Extrude(e) => Some((e.sketch_id, &e.regions)),
        Feature::Revolve(r) => Some((r.sketch_id, &r.regions)),
        _ => None,
    }
}

// Two added points precede the polygon record. A slot has no record of
// its own. Its two centers and four ends come before any constraints,
// unlike the rectangle that locates its anchor before adding a corner.
pub(super) fn checks(tx: &Part, group: &[Change]) -> bool {
    match tx {
        Part::Create(c) => {
            matches!(c.operation, Feature::Sweep(_)) || profile_input(&c.operation).is_some()
        }
        Part::Edit {
            change: ModelingChange::Sketch(change),
            ..
        } => match change {
            S::SetPolygon { .. }
            | S::AddSplinePoint { .. }
            | S::SetSplineHandle { .. }
            | S::AddEntity {
                entity: Entity::Spline { .. },
                ..
            } => true,
            S::AddPoint { id, .. } => {
                matches!(group.get(1).and_then(edit), Some(S::AddSplinePoint { .. }))
                    || matches!(group.get(2).and_then(edit), Some(S::SetPolygon { .. }))
                    || slot(*id, group)
            }
            _ => axis_snap(change).is_some(),
        },
        _ => false,
    }
}

// A sketch operation may have several of these corrections. They do
// not each consume a separate operation or form a valid intermediate build.
pub(super) const fn correction(tx: &Part) -> bool {
    matches!(
        tx,
        Part::Edit {
            change: ModelingChange::Sketch(
                S::SetPattern { .. }
                    | S::DeletePolygon { .. }
                    | S::SetEntity {
                        entity: Entity::Spline { .. },
                        ..
                    }
            ),
            ..
        }
    )
}

// The pattern that following the walk restores, as the original expressions
// evaluate it. The sources and the way copies get their IDs stay.
fn settles((part, outer): Scoped<'_>, step: Uuid, id: Uuid, pattern: &SketchPattern) -> bool {
    let Some((step, stored)) = sketch(part, step) else {
        return false;
    };
    stored.pattern(id).is_some_and(|old| {
        old != pattern
            && old.sources == pattern.sources
            && old.mixed_ids == pattern.mixed_ids
            && pattern.kind.fits()
            && part.resolve(step, outer).is_ok_and(|resolved| {
                matches!(&resolved.operation, Feature::Sketch(s) if s.pattern(id) == Some(pattern))
            })
    })
}

// A pattern made or edited on its own, or a polygon deleted with its center
// in place, as opposed to what the walk and a trim write along with others.
pub(super) fn reshapes((part, outer): Scoped<'_>, tx: &Part) -> bool {
    let Part::Edit {
        step_id,
        change: ModelingChange::Sketch(change),
    } = tx
    else {
        return false;
    };
    match change {
        S::SetPattern { id, pattern } => !settles((part, outer), *step_id, *id, pattern),
        S::DeletePolygon { id } => sketch(part, *step_id).is_some_and(|(_, stored)| {
            stored
                .polygon(*id)
                .is_some_and(|p| stored.point_position(p.center).is_some())
        }),
        _ => false,
    }
}

// A line a pattern can run along or mirror about: an axis, a line of the
// sketch, a side of a polygon or a projected edge. A stored sketch holds the
// copies its patterns made as well, and the tool takes none of them.
fn is_line(sketch: &Sketch, id: Uuid) -> bool {
    let drawn = matches!(
        sketch.entity(id),
        Some(Entity::Line { .. } | Entity::Projected { .. })
    ) || matches!(sketch.polygon_of(id), Some((_, PolygonPart::Side(_))));
    matches!(id, X_AXIS | Y_AXIS) || drawn && sketch.pattern_copy(id).is_none()
}

// A point of the sketch, of a projected edge or of a polygon, or a copy of
// one. A copy can stand on copies of another pattern.
fn is_point(sketch: &Sketch, mut id: Uuid) -> bool {
    let mut seen = BTreeSet::new();
    while seen.insert(id) {
        if sketch.point_position(id).is_some()
            || sketch.is_projected_point(id)
            || matches!(
                sketch.polygon_of(id),
                Some((_, PolygonPart::Corner(_) | PolygonPart::Center))
            )
        {
            return true;
        }
        let Some(copy) = sketch.pattern_copy(id) else {
            return false;
        };
        id = copy.source;
    }
    false
}

// A pattern says all it makes, so its own fields prove it: a new ID or a
// pattern of the same kind, curves and references its tool takes in this
// sketch, and numbers its dialog takes. A line, center or curve the pattern
// had already is not judged again. A number with a formula
// keeps what that gives, as no command changes it here.
fn pattern_fits(
    (part, outer): Scoped<'_>,
    (step, stored): (&Step, &Sketch),
    id: Uuid,
    pattern: &SketchPattern,
) -> bool {
    let old = stored.pattern(id);
    let kept = old.map_or_else(
        || pattern.mixed_ids && fresh(step, stored, id),
        |old| {
            old != pattern
                && old.mixed_ids == pattern.mixed_ids
                && type_of(&old.kind) == type_of(&pattern.kind)
        },
    );
    let references = pattern.kind.references();
    let had = old.map_or_default(|old| old.kind.references());
    // An offset of a curve that stands on its copies would move with itself.
    let circular = |source: &Uuid| {
        matches!(pattern.kind, PatternKind::Offset { .. })
            && !old.is_some_and(|old| old.sources.contains(source))
            && stored.follows_copies_of(*source, id)
    };
    let mut seen = BTreeSet::new();
    let sources = pattern.sources.iter().all(|source| {
        let curve = match stored.entity(*source) {
            Some(Entity::Projected { .. }) => stored.pattern_copy(*source).is_none(),
            Some(_) => pattern.can_copy(stored, *source),
            None => matches!(
                stored.polygon_of(*source),
                Some((_, PolygonPart::Side(_) | PolygonPart::Circle))
            ),
        };
        curve && !references.contains(source) && !circular(source) && seen.insert(*source)
    });
    let placed = match &pattern.kind {
        PatternKind::Circular { center, .. } => {
            had.contains(center)
                || is_point(stored, *center)
                    && pattern.center_pick(stored, id, *center) == Some(*center)
        }
        PatternKind::Offset { right, .. } => right.iter().all(|id| pattern.sources.contains(id)),
        PatternKind::Mirror { .. } | PatternKind::Linear { .. } => references.iter().all(|line| {
            had.contains(line) || is_line(stored, *line) && !stored.follows_copies_of(*line, id)
        }),
    };
    let numbers = PatternValue::of(&pattern.kind).iter().all(|value| {
        let number = value.get(&pattern.kind);
        number.is_some_and(|n| value.accepts(n) && wire::coordinate(n))
    });
    let written = PatternValue::of(&pattern.kind).iter().filter(|value| {
        let input = Input::SketchPattern {
            pattern: id,
            value: **value,
        };
        step.formula(&input).is_some()
    });
    let written: Vec<_> = written.collect();
    let evaluated = written.is_empty()
        || part.resolve(step, outer).is_ok_and(|resolved| {
            let Feature::Sketch(now) = &resolved.operation else {
                return false;
            };
            now.pattern(id).is_some_and(|now| {
                let kept = |v: &&PatternValue| v.get(&now.kind) == v.get(&pattern.kind);
                written.iter().all(kept)
            })
        });
    kept && !pattern.sources.is_empty()
        && sources
        && placed
        && numbers
        && evaluated
        && pattern.kind.fits()
}

// Deleting a selection takes its polygons first. A polygon goes with the
// center it stands on, so once that point is gone there is no polygon left
// to delete, and its corners and sides would stay behind. The deletion may
// take along only what stands on the polygon in this sketch.
fn deletes_alone(part: &PersistentData, step_id: Uuid, id: Uuid, tx: &Part) -> bool {
    use module::DataSection;

    let mut after = part.clone();
    after.apply(tx.clone());
    let (Some((_, old)), Some((_, new))) = (sketch(part, step_id), sketch(&after, step_id)) else {
        return false;
    };
    let gone = |point: &Uuid| matches!(old.polygon_of(*point), Some((polygon, _)) if polygon == id);
    old.polygon(id).is_some()
        && part.steps().len() == after.steps().len()
        && part
            .steps()
            .iter()
            .zip(after.steps())
            .all(|(a, b)| a.id == b.id && (a.id == step_id || a == b))
        && part.parameters() == after.parameters()
        && old
            .polygons
            .iter()
            .filter(|(i, _)| *i != id)
            .eq(&new.polygons)
        && old
            .points
            .iter()
            .filter(|(i, _)| !gone(i))
            .all(|point| new.points.contains(point))
}

// History cannot tell which polygon a copy was made of. It has to be one of
// this sketch from before the batch, so that a batch cannot vouch for a
// polygon it made up.
fn had_polygon(initial: &PersistentData, step: Uuid, polygon: &SketchPolygon) -> bool {
    sketch(initial, step).is_some_and(|(_, before)| {
        let mut had = before.polygons.iter();
        had.any(|(_, p)| p.sides == polygon.sides && p.fit == polygon.fit)
    })
}

// The planner refuses to copy beyond this limit before any work. Judge the
// writes the same way, by what they make instead of by making it.
fn grows_within(stored: &Sketch, change: &S) -> bool {
    let mut after = without_copies(stored);
    match change {
        S::SetPattern { id, pattern } => {
            after.patterns.retain(|(i, _)| i != id);
            after.patterns.push((*id, pattern.clone()));
        }
        S::SetPolygon { id, polygon } => {
            after.polygons.retain(|(i, _)| i != id);
            after.polygons.push((*id, *polygon));
        }
        _ => return true,
    }
    let curves = curve_count(&after);
    curves <= MOST_CURVES || curves <= curve_count(stored)
}

// The first corner and the own center of a copied polygon come right before
// it. Everything else it makes has to be new.
fn copies_polygon(
    initial: &PersistentData,
    (step, stored): (&Step, &Sketch),
    id: Uuid,
    polygon: &SketchPolygon,
) -> bool {
    let Some((_, before)) = sketch(initial, step.id) else {
        return false;
    };
    let added = |point: Uuid| {
        stored.points.iter().filter(|(i, _)| *i == point).count() == 1
            && before.point_position(point).is_none()
            && !stored
                .entities
                .iter()
                .any(|(_, e)| e.points().contains(&point))
    };
    had_polygon(initial, step.id, polygon)
        && fresh(step, stored, id)
        && is_point(stored, polygon.center)
        && polygon.parts(id).into_iter().all(|(i, part)| match part {
            PolygonPart::Corner(0) | PolygonPart::Center => added(i),
            _ => fresh(step, stored, i),
        })
}

// A trim retains a run of the original fit points in order, and gives
// each cut end a tangent arm. It cannot replace an arbitrary spline.
fn trimmed(sketch: &Sketch, id: Uuid, points: &[SplinePoint]) -> bool {
    let Some(Entity::Spline { through, closed }) = sketch.entity(id) else {
        return false;
    };
    let [first, middle @ .., last] = points else {
        return false;
    };
    if middle.len() > through.len()
        || points.iter().any(|p| {
            sketch.point_position(p.point).is_none()
                || p.handle.is_some_and(|h| sketch.point_position(h).is_none())
                || p.back.is_some_and(|b| !b.is_finite() || b <= 0.)
        })
    {
        return false;
    }
    let cut = |p: &SplinePoint| p.handle.is_some() && p.back.is_some();
    let point = |p: &SplinePoint| p.point;
    if closed {
        let start = middle
            .first()
            .and_then(|p| through.iter().position(|q| p.point == q.point));
        return cut(first)
            && cut(last)
            && through
                .iter()
                .cycle()
                .skip(start.unwrap_or(0))
                .take(middle.len())
                .map(point)
                .eq(middle.iter().map(point));
    }
    let kept = middle.len() + 1;
    (cut(last)
        && through
            .iter()
            .take(kept)
            .map(point)
            .eq(points[..kept].iter().map(point)))
        || (cut(first)
            && through
                .iter()
                .rev()
                .take(kept)
                .map(point)
                .eq(points[1..].iter().rev().map(point)))
}

// A grouped write has already proved its expression target, including an
// axis snap's removal. A standalone expression still needs a live dimension.
pub(super) fn apply_single(
    (part, outer): (&mut PersistentData, &[Parameter]),
    tx: &Part,
) -> Option<()> {
    if let Part::SetExpression {
        step_id,
        input: input @ Input::Dimension(_),
        ..
    } = tx
    {
        let (step, _) = sketch(part, *step_id)?;
        if !input.is_in(&step.operation) {
            return None;
        }
    }
    apply((part, outer), tx)
}

pub(super) fn apply((part, outer): (&mut PersistentData, &[Parameter]), tx: &Part) -> Option<()> {
    use module::DataSection;

    if let Part::Edit {
        step_id,
        change: ModelingChange::Sketch(change),
    } = tx
    {
        let target = || sketch(part, *step_id);
        let valid = match change {
            // Following the walk may only restore the pattern evaluated by the
            // original expressions. Any other change has to prove itself. It
            // never stands on the authority of a profile in the same batch.
            S::SetPattern { id, pattern } => {
                settles((part, outer), *step_id, *id, pattern) || {
                    let (step, stored) = target()?;
                    pattern_fits((part, outer), (step, stored), *id, pattern)
                }
            }
            // Trimming can remove a center or leave an open piece of a spline.
            S::DeletePolygon { id } => {
                let (_, stored) = target()?;
                stored.point_position(stored.polygon(*id)?.center).is_none()
                    || deletes_alone(part, *step_id, *id, tx)
            }
            S::SetEntity {
                id,
                entity: Entity::Spline { through, closed },
            } => !closed && trimmed(target()?.1, *id, through),
            S::MovePoint { id, pos } => {
                wire::coordinate(pos.x)
                    && wire::coordinate(pos.y)
                    && target()?.1.points.iter().any(|(i, _)| i == id)
            }
            S::SetCircleRadius { id, radius } => {
                wire::coordinate(*radius)
                    && *radius > 0.
                    && target()?.1.entity(*id)?.saved_radius().is_some()
            }
            _ => true,
        };
        if !valid {
            return None;
        }
    }
    part.apply(tx.clone());
    Some(())
}

struct Writes<'a> {
    data: DataId,
    step: Uuid,
    group: &'a [Change],
}

impl Writes<'_> {
    fn tx(&self, index: usize) -> Option<&Part> {
        let (data, tx) = self.group.get(index)?.transaction::<ModelingModule>()?;
        (self.data == data).then_some(tx)
    }

    fn change(&self, index: usize) -> Option<&S> {
        match self.tx(index)? {
            Part::Edit {
                step_id,
                change: ModelingChange::Sketch(s),
            } if *step_id == self.step => Some(s),
            _ => None,
        }
    }

    fn snap(
        &self,
        step: &Step,
        stored: &Sketch,
        (id, point, axis): (Uuid, Uuid, DistanceAxis),
    ) -> Option<usize> {
        let mut constraints = stored.constraints.iter().filter(|(i, _)| *i == id);
        let C::Distance {
            a, b, axis: old, ..
        } = &constraints.next()?.1
        else {
            return None;
        };
        if *old != axis
            || ![(*a, *b), (*b, *a)].contains(&(ORIGIN, point))
            || constraints.next().is_some()
            || stored.points.iter().filter(|(i, _)| *i == point).count() != 1
            || stored.holds_still(point)
            || stored.is_projected_point(point)
            || stored.fillet_owning(id).is_some()
            || stored.is_driven(id)
            || self.change(1)
                != Some(&S::SetAutomatic {
                    id,
                    snapped: Some(point),
                })
        {
            return None;
        }
        let input = Input::Dimension(id);
        if step.formula(&input).is_none() {
            return Some(2);
        }
        let end = self.after_moves(2);
        (self.tx(end)?
            == &Part::SetExpression {
                step_id: self.step,
                input,
                expression: None,
                settled: None,
            })
            .then_some(end + 1)
    }

    fn profile(&self) -> Option<(Uuid, SketchEdit)> {
        let S::AddPoint { id: first, point } = self.change(0)? else {
            return None;
        };
        let sketch = Target::Id(self.step);
        let (x_mm, y_mm) = (Position(point.pos.x), Position(point.pos.y));
        // At most 22 changes for the two caps, walls and all their constraints,
        // including both optional axis snaps.
        let mut constraints = (0..22)
            .map_while(|i| self.change(i))
            .filter_map(|s| match s {
                S::AddConstraint { constraint, .. } => Some(constraint),
                _ => None,
            });
        if let S::SetPolygon { id, polygon } = self.change(2)? {
            let radius = constraints.find_map(|c| match c {
                C::Radius { value, .. } => Some(*value),
                _ => None,
            })?;
            let fit = match polygon.fit {
                PolygonFit::Inscribed => wire::PolygonFit::Inscribed,
                PolygonFit::Circumscribed => wire::PolygonFit::Circumscribed,
            };
            return Some((
                *id,
                SketchEdit::RegularPolygon {
                    sketch,
                    x_mm,
                    y_mm,
                    radius_mm: Size(radius),
                    sides: polygon.sides,
                    fit,
                },
            ));
        }
        let mut sizes = constraints.filter_map(|c| match c {
            C::Distance { a, axis, value, .. } if *a != ORIGIN => Some((*axis, Size(*value))),
            _ => None,
        });
        let (axis, spacing_mm) = sizes.next()?;
        let (_, width_mm) = sizes.next()?;
        Some((
            *first,
            SketchEdit::Slot {
                sketch,
                x_mm,
                y_mm,
                spacing_mm,
                width_mm,
                vertical: axis == DistanceAxis::Vertical,
            },
        ))
    }

    // Trim can split an existing spline into two open pieces with arms.
    // It writes the new piece first, then an optional Fix, then the original.
    fn trim(&self, sketch: &Sketch, id: Uuid, second: &[SplinePoint]) -> bool {
        let index = if matches!(self.change(1), Some(S::AddConstraint { constraint: C::Fix { geometry }, .. }) if *geometry == id)
        {
            2
        } else {
            1
        };
        let Some(S::SetEntity {
            id: original,
            entity:
                Entity::Spline {
                    closed: false,
                    through: first,
                },
        }) = self.change(index)
        else {
            return false;
        };
        let Some(Entity::Spline {
            closed: false,
            through,
        }) = sketch.entity(*original)
        else {
            return false;
        };
        *original != id
            && first.len() >= 2
            && second.len() >= 2
            && first.len() + second.len() <= through.len() + 2
            && first[0].point == through[0].point
            && second.last().map(|p| p.point) == through.last().map(|p| p.point)
            && trimmed(sketch, *original, second)
    }

    fn spline(
        &self,
        sketch: &Sketch,
        id: Uuid,
        through: &[SplinePoint],
        closed: bool,
    ) -> Option<()> {
        if !closed && self.trim(sketch, id, through) {
            return Some(());
        }
        if !(3..=16).contains(&through.len()) {
            return None;
        }
        let mut ids = BTreeSet::from([id, Uuid::nil(), ORIGIN, X_AXIS, Y_AXIS]);
        ids.extend(axis_ends().iter().map(|(id, _)| *id));
        let mut positions = Vec::new();
        for p in through {
            let pos = sketch.point_position(p.point)?;
            if *p != SplinePoint::new(p.point)
                || !ids.insert(p.point)
                || sketch.is_projected_point(p.point)
                || sketch.points.iter().filter(|(i, _)| *i == p.point).count() != 1
                || !wire::coordinate(pos.x)
                || !wire::coordinate(pos.y)
                || positions
                    .iter()
                    .any(|other| pos.distance(*other) <= SAME_POINT)
            {
                return None;
            }
            positions.push(pos);
        }
        Some(())
    }

    // Extend is the only assistant command that adds a point to a stored
    // spline. Its handle belongs to the old end, never an interior point.
    fn extension(&self, sketch: &Sketch, added: Uuid) -> Option<usize> {
        let S::AddSplinePoint {
            entity,
            between,
            point,
        } = self.change(1)?
        else {
            return None;
        };
        let Entity::Spline {
            through,
            closed: false,
        } = sketch.entity(*entity)?
        else {
            return None;
        };
        let end = match between {
            [None, Some(_)] => through.first()?,
            [Some(_), None] => through.last()?,
            _ => return None,
        };
        if *point != SplinePoint::new(added) || !between.contains(&Some(end.point)) {
            return None;
        }
        let (handle, index) = match (end.handle, self.change(2)?) {
            (None, S::AddPoint { id, point })
                if !point.fixed && *id != added && sketch.point_position(*id).is_none() =>
            {
                (*id, 3)
            }
            (Some(old), S::MovePoint { id, .. }) if old == *id => (old, 3),
            (Some(old), S::SetSplineHandle { .. }) => (old, 2),
            _ => return None,
        };
        matches!(self.change(index)?, S::SetSplineHandle {
            entity: curve, point: old, handle: Some(arm), back: Some(length),
        } if curve == entity && *old == end.point && *arm == handle && length.is_finite() && *length > 0.)
            .then_some(index + 1)
    }

    fn after_moves(&self, mut end: usize) -> usize {
        while matches!(
            self.change(end),
            Some(S::MovePoint { .. } | S::SetCircleRadius { .. })
        ) {
            end += 1;
        }
        end
    }

    // The expression suffix follows the solver moves. Its numbers are the
    // displayed dimensions, so a circle's diameter is twice its radius.
    fn with_formulas(&self, (part, outer): Scoped<'_>, expected: &[S]) -> Option<usize> {
        let mut inputs = expected.iter().filter_map(|s| match s {
            S::AddConstraint {
                id,
                constraint: C::Radius { value, .. },
            } => Some((*id, 2. * value)),
            S::AddConstraint {
                id,
                constraint: C::Distance { value, .. },
            } => Some((*id, *value)),
            _ => None,
        });
        let scope = part.parameters().scoped(outer);
        let mut end = self.after_moves(expected.len());
        while let Some(Part::SetExpression {
            step_id,
            input: Input::Dimension(id),
            expression,
            settled,
        }) = self.tx(end)
        {
            if *step_id != self.step {
                break;
            }
            let (_, want) = inputs.find(|(i, _)| i == id)?;
            let formula = expression.as_ref()?;
            if !super::receipts::valid_formula(formula) || formula.is_plain() || settled.is_some() {
                return None;
            }
            let value = formula.evaluate(Unit::Millimeter, &scope).ok()?;
            if !value.is_finite() || (value - want).abs() > 1e-9 * want.abs().max(1.) {
                return None;
            }
            end += 1;
        }
        Some(end)
    }
}

// Implicit polygon geometry can replace an existing entity even when all
// explicit additions are fresh. Check every ID against the prior sketch.
fn fresh(step: &Step, sketch: &Sketch, id: Uuid) -> bool {
    !id.is_nil()
        && !matches!(id, ORIGIN | X_AXIS | Y_AXIS)
        && !axis_ends().iter().any(|(i, _)| *i == id)
        && sketch.point_position(id).is_none()
        && sketch.entity(id).is_none()
        && sketch.polygon(id).is_none()
        && !sketch
            .patterns
            .iter()
            .any(|(i, p)| *i == id || p.sources.contains(&id))
        && !sketch.fillets.iter().any(|(i, _)| *i == id)
        && !sketch.constraints.iter().any(|(i, _)| *i == id)
        && !step
            .expressions
            .iter()
            .any(|(input, _)| *input == Input::Dimension(id))
}

pub(super) fn check(
    initial: &PersistentData,
    (part, outer): Scoped<'_>,
    data: DataId,
    tx: &Part,
    group: &[Change],
) -> Option<usize> {
    if let Part::Create(c) = tx {
        if let Some((id, regions)) = profile_input(&c.operation) {
            // Whole-sketch commands predate selection handles and can use
            // sketches outside the bounded solver for individual picks.
            match regions {
                RegionSelection::All => {
                    sketch(part, id)?;
                }
                RegionSelection::Regions(picks) => {
                    design_tools::part_edit::check_region_picks((part, outer), id, picks).ok()?;
                }
            }
        }
        // For a Sweep, placed_budget checks the ordered path, regions and
        // tube dimensions, including overrides in each placement.
        let last = part
            .steps()
            .iter()
            .filter_map(|s| s.part_number)
            .max()
            .unwrap_or(0);
        return (c.part_number == Some(last.checked_add(1)?)
            && !part.steps().iter().any(|s| s.id == c.id))
        .then_some(1);
    }
    let Part::Edit {
        step_id,
        change: ModelingChange::Sketch(change),
    } = tx
    else {
        return None;
    };
    let writes = Writes {
        data,
        step: *step_id,
        group,
    };
    let (step, stored) = sketch(part, *step_id)?;
    if let Some(snap) = axis_snap(change) {
        return writes.snap(step, stored, snap);
    }
    // `apply` checks the write itself. Bound here what it grows the sketch to.
    if matches!(change, S::SetPattern { .. } | S::DeletePolygon { .. }) {
        return grows_within(stored, change).then_some(1);
    }
    let copied = |id, polygon| {
        copies_polygon(initial, (step, stored), id, polygon) && grows_within(stored, change)
    };
    if let S::SetPolygon { id, polygon } = change {
        return copied(*id, polygon).then_some(1);
    }
    let free = |id| fresh(step, stored, id);
    if let S::AddEntity {
        id,
        entity: Entity::Spline { through, closed },
    } = change
    {
        if !free(*id) {
            return None;
        }
        writes.spline(stored, *id, through, *closed)?;
        return Some(1);
    }
    if let S::AddPoint { id, point } = change {
        if matches!(writes.change(1), Some(S::AddSplinePoint { .. })) && free(*id) && !point.fixed {
            return writes.extension(stored, *id);
        }
    } else {
        // Only the grouped cases above may emit SetPolygon or spline arms.
        return None;
    }
    new_profile((part, outer), (step, stored), &writes).or_else(|| {
        // The center and first corner of a copied polygon look like a new
        // profile up to here. The polygon itself is checked in its turn.
        let Some(S::SetPolygon { id: copy, polygon }) = writes.change(2) else {
            return None;
        };
        let S::AddPoint { id, .. } = change else {
            return None;
        };
        (free(*id) && free(*copy) && had_polygon(initial, *step_id, polygon)).then_some(1)
    })
}

fn new_profile(
    scoped: Scoped<'_>,
    (step, stored): (&Step, &Sketch),
    writes: &Writes<'_>,
) -> Option<usize> {
    let free = |id| fresh(step, stored, id);
    let (seed, edit) = writes.profile()?;
    let expected = design_tools::sketch_edit::profile_changes(&edit, seed).ok()?;
    for (i, change) in expected.iter().enumerate() {
        if writes.change(i)? != change {
            return None;
        }
        let valid = match change {
            S::AddPoint { id, .. } | S::AddEntity { id, .. } | S::AddConstraint { id, .. } => {
                free(*id)
            }
            S::SetPolygon { id, polygon } => {
                free(*id) && polygon.parts(*id).into_iter().all(|(i, _)| free(i))
            }
            S::SetAutomatic { .. } => true,
            _ => false,
        };
        if !valid {
            return None;
        }
    }
    writes.with_formulas(scoped, &expected)
}
