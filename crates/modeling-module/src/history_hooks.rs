//! What the history rules read of the transactions of a part: the fields they set, which two
//! writers who had not seen each other's edits can set to different values, and the objects
//! they edit, which a writer who had not seen the edit can remove
//! (`docs/specs/history-semantics.md` sections 6 and 16).

use crate::expression::{self, Expression, Parameter};
use crate::fields::{body_material_target, body_of_target};
use crate::number::Input;
use crate::operation::sketch::{
    projected_point_ids, Sketch, SketchChange, SketchConstraint, SketchEntity, ORIGIN, X_AXIS,
    Y_AXIS,
};
use crate::operation::sketch_fillet::{corner_center, corner_removal, FilletSide, SketchFillet};
use crate::operation::sketch_polygon::{polygon_part, PolygonPart};
use crate::operation::{ModelingChange, ModelingOperation, Operation};
use crate::persistent_data::{
    Create, Delete, ModelingTransaction, PersistentData, Rename, Reorder, SetBodyMaterial, Settled,
    SettledStep, Step,
};
use crate::ModelingModule;
use project::{
    Around, BuiltOn, EditsObjects, FieldWrite, FieldWrites, Followed, Naming, Put, SolvesParts,
    StandIn, StandIns, TakenObject, TextAt, Went, MAX_TEXT,
};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::HashSet;
use uuid::Uuid;

/// How far a point moves at least, as a solve that moves it less writes no move.
const MOVED: f64 = 1e-12;

/// The name of the field `change` sets, `None` for a change that sets no single field.
fn field_name(change: &ModelingChange) -> Option<String> {
    let Value::Object(kind) = serde_json::to_value(change).ok()? else {
        return None;
    };
    let (kind, inner) = kind.into_iter().next()?;
    let field = match inner {
        Value::Object(inner) => inner.into_iter().next()?.0,
        Value::String(field) => field,
        _ => return None,
    };
    Some(format!("{kind}.{field}"))
}

/// The change that sets `field` of `operation` to what it holds, told from `written`, a change
/// that sets it to any value.
fn setting(operation: &ModelingOperation, field: &str, written: &Value) -> Option<Value> {
    let kind = serde_json::to_value(operation).ok()?;
    let change: ModelingChange = read(written)?;
    if kind.as_object()?.keys().next()? != field.split('.').next()? {
        return None;
    }
    let mut changed = operation.clone();
    changed.apply_change(change);
    let back = changed
        .changes_to(operation)
        .into_iter()
        .find(|change| field_name(change).as_deref() == Some(field));
    back.map_or_else(
        || Some(written.clone()),
        |change| serde_json::to_value(change).ok(),
    )
}

/// The points, entities and constraints of a sketch `change` edits, which must exist for it
/// to take effect.
fn sketch_objects(change: &SketchChange) -> Vec<Uuid> {
    match change {
        SketchChange::MovePoint { id, .. }
        | SketchChange::SetPointFixed { id, .. }
        | SketchChange::SetCircleRadius { id, .. }
        | SketchChange::SetConstraintValue { id, .. }
        | SketchChange::SetConstruction { id, .. }
        | SketchChange::SetDriven { id, .. }
        | SketchChange::SetAutomatic { id, .. }
        | SketchChange::PlaceDimension { id, .. }
        | SketchChange::SetDistanceAxis { id, .. } => vec![*id],
        SketchChange::AddEntity { entity, .. } => entity.points(),
        SketchChange::SetEntity { id, entity } => {
            std::iter::once(*id).chain(entity.points()).collect()
        }
        SketchChange::AddSplinePoint { entity, point, .. } => vec![*entity, point.point],
        SketchChange::RemoveSplinePoint { entity, point }
        | SketchChange::SetSplineHandle { entity, point, .. } => vec![*entity, *point],
        SketchChange::SetSplineClosed { entity, .. } => vec![*entity],
        SketchChange::AddConstraint { constraint, .. } => constraint.refs(),
        SketchChange::SetConstraint { id, constraint } => {
            std::iter::once(*id).chain(constraint.refs()).collect()
        }
        _ => Vec::new(),
    }
}

/// Whether `change` can take along patterns, polygons or fillets of the sketch, as it deletes
/// one, what one is made of or what holds it.
const fn removes_in_sketch(change: &SketchChange) -> bool {
    !matches!(
        change,
        SketchChange::MovePoint { .. }
            | SketchChange::SetPointFixed { .. }
            | SketchChange::SetCircleRadius { .. }
            | SketchChange::SetConstraintValue { .. }
            | SketchChange::SetDriven { .. }
            | SketchChange::SetAutomatic { .. }
            | SketchChange::PlaceDimension { .. }
            | SketchChange::SetDistanceAxis { .. }
            | SketchChange::SetPlane(_)
            | SketchChange::AddPoint { .. }
            | SketchChange::AddConstraint { .. }
            | SketchChange::SetConstraint { .. }
    )
}

/// The patterns, polygons and fillets of a sketch, which a change adds when they are missing.
fn made_of_others(sketch: &Sketch) -> impl Iterator<Item = Uuid> + '_ {
    let patterns = sketch.patterns.iter().map(|(id, _)| *id);
    let polygons = sketch.polygons.iter().map(|(id, _)| *id);
    patterns
        .chain(polygons)
        .chain(sketch.fillets.iter().map(|(id, _)| *id))
}

const fn edit(step_id: Uuid, change: SketchChange) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id,
        change: ModelingChange::Sketch(change),
    }
}

/// The points `ids` of `sketch` as they are, with what makes them coincident.
fn points_again(sketch: &Sketch, ids: &[Uuid]) -> Vec<SketchChange> {
    let points = sketch.points.iter().filter(|(id, _)| ids.contains(id));
    let points = points.map(|(id, point)| SketchChange::AddPoint {
        id: *id,
        point: *point,
    });
    let joined = sketch.constraints.iter().filter(|(_, constraint)| {
        matches!(constraint, SketchConstraint::Coincident { a, b }
            if ids.contains(a) && ids.contains(b))
    });
    let joined = joined.map(|(id, constraint)| SketchChange::AddConstraint {
        id: *id,
        constraint: constraint.clone(),
    });
    points.chain(joined).collect()
}

/// The changes that put `fillet` back on the curves of `sketch`.
fn fillet_again(sketch: &Sketch, id: Uuid, fillet: SketchFillet) -> Vec<SketchChange> {
    let sides = fillet.corners.iter().flat_map(|corner| &corner.sides);
    let points = fillet.corners.iter().map(|corner| corner.sharp);
    let points: Vec<Uuid> = points.chain(sides.map(|side| side.was)).collect();
    let mut changes = points_again(sketch, &points);
    changes.push(SketchChange::SetFillet { id, fillet });
    changes
}

/// The changes that put back the polygon or fillet that `change` turns into plain geometry.
fn released(sketch: &Sketch, change: &SketchChange) -> Option<Vec<SketchChange>> {
    match change {
        SketchChange::BreakPolygon { id } => {
            let polygon = *sketch.polygon(*id)?;
            let corner = polygon_part(*id, PolygonPart::Corner(0));
            let mut changes = points_again(sketch, &[polygon.center, corner]);
            changes.push(SketchChange::SetPolygon { id: *id, polygon });
            Some(changes)
        }
        SketchChange::ReleaseFillet { id } => {
            let fillet = sketch.fillet(*id)?.clone();
            Some(fillet_again(sketch, *id, fillet))
        }
        _ => None,
    }
}

/// `sketch` once `changes` applied.
fn changed<'c>(sketch: &Sketch, changes: impl IntoIterator<Item = &'c SketchChange>) -> Sketch {
    let mut sketch = sketch.clone();
    for change in changes {
        sketch.apply_change(change.clone());
    }
    sketch
}

/// The changes that remove the corners `back` puts back from `sketch`, which lacks some of what
/// they were made of, as the deletion of their fillet does.
fn corners_removed(sketch: &Sketch, back: &[SketchChange]) -> Vec<SketchChange> {
    let mut work = sketch.clone();
    let mut changes = Vec::new();
    let fillets = back.iter().filter_map(|change| match change {
        SketchChange::SetFillet { fillet, .. } => Some(fillet),
        _ => None,
    });
    for corner in fillets.flat_map(|fillet| fillet.corners.iter().rev()) {
        let trimmed = |side: &&FilletSide| {
            let curve = work.entity(side.curve);
            curve.is_some_and(|curve| curve.points().contains(&side.end))
        };
        let sides = corner.sides.iter().filter(trimmed).map(|side| side.was);
        let mut points: Vec<Uuid> = sides.collect();
        if !points.is_empty() {
            points.push(corner.sharp);
        }
        let there = |id: &Uuid| points.contains(id) || work.has_point(*id);
        let again = back.iter().filter(|change| match change {
            SketchChange::AddPoint { id, .. } => points.contains(id),
            SketchChange::AddConstraint { constraint, .. } => constraint.refs().iter().all(there),
            _ => false,
        });
        let again: Vec<SketchChange> = again.cloned().collect();
        work = changed(&work, &again);
        let removal = corner_removal(&work, corner, &HashSet::new());
        work = changed(&work, &removal);
        changes.extend(again.into_iter().chain(removal));
    }
    changes
}

/// What applies before and after `edit`, a change of the polygon `id`, so that it changes the
/// polygon as `back` has it, and what was done to `sketch` since stays.
fn around_polygon(
    sketch: &Sketch,
    id: Uuid,
    edit: &SketchChange,
    back: &[SketchChange],
) -> (Vec<SketchChange>, Vec<SketchChange>) {
    let first = back.iter().flat_map(|change| {
        let place = match change {
            SketchChange::AddPoint { id, point } => Some(SketchChange::MovePoint {
                id: *id,
                pos: point.pos,
            }),
            _ => None,
        };
        std::iter::once(change.clone()).chain(place)
    });
    let first: Vec<SketchChange> = first.collect();
    let whole = changed(sketch, &first);
    let release = SketchChange::BreakPolygon { id };
    let edited = changed(&whole, [edit, &release]);
    let mut after = vec![release];
    after.extend(since(&whole, sketch, &edited));
    (first, after)
}

/// The changes that make of `edited`, which an edit made of `whole`, what was done to `whole`
/// to get `sketch`.
fn since(whole: &Sketch, sketch: &Sketch, edited: &Sketch) -> Vec<SketchChange> {
    fn new_in<'s, T: PartialEq>(
        now: &'s [(Uuid, T)],
        was: &'s [(Uuid, T)],
    ) -> impl Iterator<Item = &'s (Uuid, T)> {
        now.iter()
            .filter(|(id, _)| was.iter().all(|(i, _)| i != id))
    }
    let copies = sketch.pattern_copies();
    let is_copy = |id: &Uuid| copies.iter().any(|(copy, _)| copy == id);
    let mut changes = Vec::new();
    for (id, now) in &sketch.points {
        let (id, point) = (*id, *now);
        match whole.points.iter().find(|(i, _)| *i == id) {
            _ if is_copy(&id) => {}
            None => changes.push(SketchChange::AddPoint { id, point }),
            Some((_, was)) => {
                if was.pos.distance(point.pos) > MOVED {
                    let pos = point.pos;
                    changes.push(SketchChange::MovePoint { id, pos });
                }
                if was.fixed != point.fixed {
                    let fixed = point.fixed;
                    changes.push(SketchChange::SetPointFixed { id, fixed });
                }
            }
        }
    }
    for (id, now) in &sketch.entities {
        let was = whole.entities.iter().find(|(i, _)| i == id);
        if is_copy(id) {
            continue;
        }
        let (id, entity) = (*id, now.clone());
        match (was.map(|(_, was)| was), now) {
            (None, _) => changes.push(SketchChange::AddEntity { id, entity }),
            (Some(was), _) if was.points() != now.points() => {
                changes.push(SketchChange::SetEntity { id, entity });
            }
            (
                Some(SketchEntity::Circle { radius: was, .. }),
                SketchEntity::Circle { radius, .. },
            ) if (was - radius).abs() > MOVED => {
                let radius = *radius;
                changes.push(SketchChange::SetCircleRadius { id, radius });
            }
            _ => {}
        }
        let construction = sketch.construction.contains(&id);
        if construction != whole.construction.contains(&id) {
            changes.push(SketchChange::SetConstruction { id, construction });
        }
    }
    let curves = new_in(&whole.entities, &sketch.entities);
    changes.extend(curves.map(|(id, _)| SketchChange::DeleteEntity { id: *id }));
    let points = new_in(&whole.points, &sketch.points);
    changes.extend(points.map(|(id, _)| SketchChange::DeletePoint { id: *id }));
    let dropped = new_in(&sketch.patterns, &whole.patterns);
    changes.extend(dropped.map(|(id, pattern)| SketchChange::SetPattern {
        id: *id,
        pattern: pattern.clone(),
    }));
    // Putting the polygon back takes a fillet along, and hands what holds one corner to another.
    let there = changed(edited, &changes);
    for (id, constraint) in &sketch.constraints {
        let (id, constraint) = (*id, constraint.clone());
        match whole.constraints.iter().find(|(i, _)| *i == id) {
            Some((_, was)) if *was == constraint => {}
            Some(_) => changes.push(SketchChange::SetConstraint { id, constraint }),
            None if constraint
                .refs()
                .iter()
                .all(|on| there.point_position(*on).is_some() || there.entity(*on).is_some()) =>
            {
                changes.push(SketchChange::AddConstraint { id, constraint });
            }
            None => {}
        }
    }
    let fillets = sketch
        .fillets
        .iter()
        .filter(|now| !whole.fillets.contains(now));
    changes.extend(fillets.map(|(id, fillet)| SketchChange::SetFillet {
        id: *id,
        fillet: fillet.clone(),
    }));
    changes
}

fn read<T: serde::de::DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

fn uuid_at(object: &Value, key: &str) -> Option<Uuid> {
    read(object.get(key)?)
}

impl FieldWrites for ModelingModule {
    fn field_writes(args: &ModelingTransaction) -> Vec<FieldWrite> {
        let (target, value) = match args {
            ModelingTransaction::Edit {
                step_id,
                change: ModelingChange::Sketch(SketchChange::SetConstraintValue { id, value }),
            } => (json!({ "step": step_id, "dimension": id }), json!(value)),
            ModelingTransaction::Edit {
                change: ModelingChange::Sketch(_),
                ..
            } => return Vec::new(),
            ModelingTransaction::Edit { step_id, change } => {
                let (Some(field), Ok(value)) = (field_name(change), serde_json::to_value(change))
                else {
                    return Vec::new();
                };
                (json!({ "step": step_id, "field": field }), value)
            }
            ModelingTransaction::SetExpression {
                step_id,
                input,
                expression,
                ..
            } => (
                json!({ "step": step_id, "input": input }),
                json!(expression),
            ),
            ModelingTransaction::Rename(Rename { id, new_name }) => {
                (json!({ "step": id, "field": "name" }), json!(new_name))
            }
            ModelingTransaction::Suppress {
                step_id,
                suppressed,
            } => (
                json!({ "step": step_id, "field": "suppressed" }),
                json!(suppressed),
            ),
            ModelingTransaction::SetParameter(Parameter {
                name, expression, ..
            }) => (json!({ "parameter": name }), json!(expression)),
            ModelingTransaction::SetUnits(units) => (json!({ "field": "units" }), json!(units)),
            ModelingTransaction::SetBodyMaterial(SetBodyMaterial { id, material }) => {
                (body_material_target(id), json!(material))
            }
            _ => return Vec::new(),
        };
        vec![FieldWrite { target, value }]
    }

    fn write_field(
        _data: &PersistentData,
        target: &Value,
        value: &Value,
    ) -> Option<ModelingTransaction> {
        if let Some(id) = body_of_target(target) {
            return Some(ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
                id,
                material: read(value)?,
            }));
        }
        if let Some(name) = target.get("parameter") {
            return Some(ModelingTransaction::SetParameter(Parameter {
                id: Uuid::new_v4(),
                name: name.as_str()?.to_string(),
                expression: read(value)?,
            }));
        }
        let Some(step_id) = uuid_at(target, "step") else {
            return (target.get("field")? == "units")
                .then(|| read(value).map(ModelingTransaction::SetUnits))
                .flatten();
        };
        if let Some(id) = uuid_at(target, "dimension") {
            return Some(ModelingTransaction::Edit {
                step_id,
                change: ModelingChange::Sketch(SketchChange::SetConstraintValue {
                    id,
                    value: value.as_f64()?,
                }),
            });
        }
        if let Some(input) = target.get("input") {
            return Some(ModelingTransaction::SetExpression {
                step_id,
                input: read(input)?,
                expression: read(value)?,
                settled: None,
            });
        }
        match target.get("field")?.as_str()? {
            "name" => Some(ModelingTransaction::Rename(Rename {
                id: step_id,
                new_name: value.as_str()?.to_string(),
            })),
            "suppressed" => Some(ModelingTransaction::Suppress {
                step_id,
                suppressed: value.as_bool()?,
            }),
            field => {
                let change: ModelingChange = read(value)?;
                (field_name(&change)? == field)
                    .then_some(ModelingTransaction::Edit { step_id, change })
            }
        }
    }

    fn field_value(data: &PersistentData, target: &Value, written: &Value) -> Option<Value> {
        if let Some(id) = body_of_target(target) {
            return data.stored_material(&id).map(|material| json!(material));
        }
        if let Some(name) = target.get("parameter") {
            return data
                .parameters()
                .iter()
                .find(|p| json!(p.name) == *name)
                .map(|p| json!(p.expression));
        }
        let Some(step_id) = uuid_at(target, "step") else {
            return (target.get("field")? == "units").then(|| json!(data.units()));
        };
        let step = data.steps().iter().find(|s| s.id == step_id)?;
        if let Some(id) = uuid_at(target, "dimension") {
            let ModelingOperation::Sketch(sketch) = &step.operation else {
                return None;
            };
            return sketch.constraints.iter().find_map(|(i, c)| match c {
                SketchConstraint::Distance { value, .. }
                | SketchConstraint::PointLineDistance { value, .. }
                | SketchConstraint::Radius { value, .. }
                | SketchConstraint::Angle { radians: value, .. }
                    if *i == id =>
                {
                    Some(json!(value))
                }
                _ => None,
            });
        }
        if let Some(input) = target.get("input") {
            let expression = step
                .expressions
                .iter()
                .find(|(i, _)| json!(i) == *input)
                .map(|(_, e)| e);
            return Some(json!(expression));
        }
        match target.get("field")?.as_str()? {
            "name" => Some(json!(step.name)),
            "suppressed" => Some(json!(step.suppressed)),
            field => setting(&step.operation, field, written),
        }
    }
}

fn step(id: &Uuid) -> Value {
    json!({ "step": id })
}

/// The place in the tree before the step `id`, `None` for its end.
fn before(id: Option<Uuid>) -> Value {
    json!({ "before": id })
}

fn parameter(name: &str) -> Value {
    json!({ "parameter": name })
}

fn in_sketch(step_id: &Uuid, id: Uuid) -> Value {
    json!({ "step": step_id, "sketch": id })
}

/// The corner at `sharp` of the fillet `id`.
fn corner_in(step_id: &Uuid, id: Uuid, sharp: Uuid) -> Value {
    json!({ "step": step_id, "sketch": id, "corner": sharp })
}

/// `text` with the names in it as `now` has them. Where that makes it longer than a text of
/// another peer may be, it names them as gone, and where that does too, only as `?`.
fn follow_text(text: &str, now: &StandIns) -> String {
    // No expression evaluates with it, whatever gets the name later.
    let gone = |name: &str| Cow::Owned(format!("{name}?"));
    let followed = expression::replace_names(text, |name| match now.get(name)? {
        StandIn::Name(name) => Some(Cow::Borrowed(name.as_str())),
        StandIn::Left(left) | StandIn::Leaves(left) => {
            left.get("value")?.as_str().map(Cow::Borrowed)
        }
        StandIn::Nothing => Some(gone(name)),
    });
    let fits = |followed: &String| followed.len() <= MAX_TEXT.max(text.len());
    if fits(&followed) {
        return followed;
    }
    let marked = expression::replace_names(text, |name| now.get(name).map(|_| gone(name)));
    if fits(&marked) {
        return marked;
    }
    expression::replace_names(text, |name| now.get(name).map(|_| Cow::Borrowed("?")))
}

/// `expression` with the names in it as `now` has them.
fn follow_expression(expression: &Expression, now: &StandIns) -> Expression {
    Expression {
        text: follow_text(&expression.text, now),
        ..expression.clone()
    }
}

/// The name `name` as `now` has it, for the transaction that sets, renames or drops it.
fn follow_name(name: &str, now: &StandIns) -> String {
    match now.get(name) {
        Some(StandIn::Name(now)) => now.clone(),
        _ => name.to_string(),
    }
}

impl EditsObjects for ModelingModule {
    fn edits(args: &ModelingTransaction) -> Vec<Value> {
        match args {
            ModelingTransaction::Delete(_)
            | ModelingTransaction::RenameBody(_)
            | ModelingTransaction::SetBodyMaterial(_)
            | ModelingTransaction::SetParameter(_)
            | ModelingTransaction::RenameParameter { .. }
            | ModelingTransaction::DeleteParameter { .. }
            | ModelingTransaction::SetUnits(_)
            // The folder rules say what comes of one gone or changed
            // (`docs/specs/saved-format.md` section 18).
            | ModelingTransaction::Group { .. }
            | ModelingTransaction::RenameFolder { .. }
            | ModelingTransaction::Ungroup { .. } => Vec::new(),
            ModelingTransaction::Create(create) => vec![before(create.before)],
            ModelingTransaction::MoveFolder { before: at, .. } => vec![before(*at)],
            ModelingTransaction::Reorder(reorder) => {
                vec![step(&reorder.id), before(reorder.before)]
            }
            ModelingTransaction::Rename(Rename { id, .. }) => vec![step(id)],
            ModelingTransaction::Suppress { step_id, .. }
            | ModelingTransaction::SetExpression { step_id, .. }
            | ModelingTransaction::ReplaceReferences { step_id, .. }
            | ModelingTransaction::MarkPieces { step_id, .. } => vec![step(step_id)],
            ModelingTransaction::Edit { step_id, change } => {
                let mut objects = vec![step(step_id)];
                if let ModelingChange::Sketch(change) = change {
                    let ids = sketch_objects(change);
                    objects.extend(ids.into_iter().map(|id| in_sketch(step_id, id)));
                }
                objects
            }
        }
    }

    fn exists(data: &PersistentData, object: &Value) -> bool {
        if let Some(name) = object.get("parameter") {
            return data.parameters().iter().any(|p| json!(p.name) == *name);
        }
        let has = |id: Uuid| data.steps().iter().any(|s| s.id == id);
        if let Some(before) = object.get("before") {
            return read(before).is_none_or(|id: Option<Uuid>| id.is_none_or(has));
        }
        let Some(step_id) = uuid_at(object, "step") else {
            return true;
        };
        let Some(step) = data.steps().iter().find(|s| s.id == step_id) else {
            return false;
        };
        let Some(id) = uuid_at(object, "sketch").or_else(|| uuid_at(object, "dimension")) else {
            return true;
        };
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            return false;
        };
        if let Some(sharp) = uuid_at(object, "corner") {
            let fillet = sketch.fillet(id);
            return fillet.is_some_and(|f| f.corners.iter().any(|c| c.sharp == sharp));
        }
        [ORIGIN, X_AXIS, Y_AXIS].contains(&id)
            || sketch.points.iter().any(|(i, _)| *i == id)
            || sketch.constraints.iter().any(|(i, _)| *i == id)
            || sketch.entities.iter().any(|(i, entity)| {
                *i == id
                    || (matches!(entity, SketchEntity::Projected { .. })
                        && projected_point_ids(*i).contains(&id))
            })
            || made_of_others(sketch).any(|i| i == id)
    }

    fn sets(args: &ModelingTransaction) -> Vec<Value> {
        match args {
            ModelingTransaction::Edit {
                step_id,
                change:
                    ModelingChange::Sketch(
                        SketchChange::SetPattern { id, .. }
                        | SketchChange::SetPolygon { id, .. }
                        | SketchChange::SetFillet { id, .. },
                    ),
            } => vec![in_sketch(step_id, *id)],
            _ => Vec::new(),
        }
    }

    fn adds(args: &ModelingTransaction) -> Vec<Value> {
        match args {
            ModelingTransaction::Create(create) => {
                vec![step(&create.id), before(Some(create.id))]
            }
            ModelingTransaction::Edit {
                step_id,
                change: ModelingChange::Sketch(change),
            } => match change {
                SketchChange::AddPoint { id, .. } | SketchChange::AddConstraint { id, .. } => {
                    vec![in_sketch(step_id, *id)]
                }
                SketchChange::AddEntity { id, entity } => {
                    let mut ids = vec![*id];
                    if matches!(entity, SketchEntity::Projected { .. }) {
                        ids.extend(projected_point_ids(*id));
                    }
                    ids.into_iter().map(|id| in_sketch(step_id, id)).collect()
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    fn drops(args: &ModelingTransaction) -> Vec<Value> {
        match args {
            ModelingTransaction::Delete(delete) => {
                vec![step(&delete.id), before(Some(delete.id))]
            }
            ModelingTransaction::Edit {
                step_id,
                change: ModelingChange::Sketch(SketchChange::DeleteEntity { id }),
            } => {
                // A projected point goes with its projection.
                let ids = std::iter::once(*id).chain(projected_point_ids(*id));
                ids.map(|id| in_sketch(step_id, id)).collect()
            }
            ModelingTransaction::Edit {
                step_id,
                change:
                    ModelingChange::Sketch(
                        SketchChange::DeletePoint { id }
                        | SketchChange::DeleteConstraint { id }
                        | SketchChange::DeletePattern { id }
                        | SketchChange::DeletePolygon { id }
                        | SketchChange::BreakPolygon { id }
                        | SketchChange::DeleteFillet { id }
                        | SketchChange::ReleaseFillet { id },
                    ),
            } => vec![in_sketch(step_id, *id)],
            _ => Vec::new(),
        }
    }

    fn releases(args: &ModelingTransaction) -> Vec<Value> {
        match args {
            ModelingTransaction::Edit {
                step_id,
                change:
                    ModelingChange::Sketch(
                        SketchChange::BreakPolygon { id } | SketchChange::ReleaseFillet { id },
                    ),
            } => vec![in_sketch(step_id, *id)],
            _ => Vec::new(),
        }
    }

    fn moves(args: &ModelingTransaction) -> Vec<Value> {
        match args {
            ModelingTransaction::Reorder(reorder) => vec![before(Some(reorder.id))],
            _ => Vec::new(),
        }
    }

    fn takes(
        data: &PersistentData,
        args: &ModelingTransaction,
    ) -> Vec<TakenObject<ModelingTransaction>> {
        match args {
            ModelingTransaction::Delete(Delete { id, .. })
            | ModelingTransaction::Reorder(Reorder { id, .. }) => {
                let steps = data.steps();
                let Some(at) = steps.iter().position(|s| s.id == *id) else {
                    return Vec::new();
                };
                let next = steps.get(at + 1).map(|s| s.id);
                let stays = matches!(args, ModelingTransaction::Reorder(Reorder { before, .. })
                    if before.filter(|b| steps.iter().any(|s| s.id == *b)) == next);
                if stays {
                    return Vec::new();
                }
                vec![(before(Some(*id)), Went::To(before(next)))]
            }
            ModelingTransaction::Edit {
                step_id,
                change: ModelingChange::Sketch(change),
            } if removes_in_sketch(change) => {
                match data.steps().iter().find(|s| s.id == *step_id) {
                    Some(Step {
                        operation: ModelingOperation::Sketch(sketch),
                        ..
                    }) => {
                        let back = released(sketch, change);
                        let went = |id| match change {
                            SketchChange::BreakPolygon { id: by }
                            | SketchChange::ReleaseFillet { id: by }
                                if *by == id =>
                            {
                                let back = back.iter().flatten().cloned();
                                Went::Alone(back.map(|back| edit(*step_id, back)).collect())
                            }
                            SketchChange::DeleteFillet { id: by } if *by == id => Went::Whole,
                            // Its arc and constraints stay when a curve it trims goes.
                            _ if sketch.fillet(id).is_some() => Went::Alone(Vec::new()),
                            _ => Went::Whole,
                        };
                        let corners = sketch.fillets.iter().flat_map(|(id, fillet)| {
                            // The fillet as a whole tells how these went.
                            let whole = matches!(change, SketchChange::DeleteFillet { id: by }
                                | SketchChange::ReleaseFillet { id: by }
                                | SketchChange::SetFillet { id: by, .. } if by == id);
                            let corners = fillet.corners.iter().filter(move |_| !whole);
                            corners.map(|corner| {
                                let fillet = SketchFillet {
                                    corners: vec![corner.clone()],
                                    ..fillet.clone()
                                };
                                let back = fillet_again(sketch, *id, fillet);
                                let back = back.into_iter().map(|back| edit(*step_id, back));
                                let object = corner_in(step_id, *id, corner.sharp);
                                (object, Went::Alone(back.collect()))
                            })
                        });
                        made_of_others(sketch)
                            .map(|id| (in_sketch(step_id, id), went(id)))
                            .chain(corners)
                            .collect()
                    }
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    fn put_back(
        data: &PersistentData,
        args: &ModelingTransaction,
        back: &[ModelingTransaction],
    ) -> Option<Around<ModelingTransaction>> {
        let ModelingTransaction::Edit {
            step_id,
            change: ModelingChange::Sketch(change),
        } = args
        else {
            return None;
        };
        let step = data.steps().iter().find(|s| s.id == *step_id)?;
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            return None;
        };
        if back.is_empty() {
            return None;
        }
        let back = back.iter().filter_map(|args| match args {
            ModelingTransaction::Edit {
                change: ModelingChange::Sketch(change),
                ..
            } => Some(change.clone()),
            _ => None,
        });
        let back: Vec<SketchChange> = back.collect();
        let (first, after) = match change {
            SketchChange::DeletePolygon { .. } => (back, Vec::new()),
            SketchChange::DeleteFillet { .. } => (corners_removed(sketch, &back), Vec::new()),
            SketchChange::SetFillet { id, .. } => {
                (back, vec![SketchChange::ReleaseFillet { id: *id }])
            }
            SketchChange::SetPolygon { id, .. } => around_polygon(sketch, *id, change, &back),
            _ => return None,
        };
        let edits = |changes: Vec<SketchChange>| {
            let edits = changes.into_iter().map(|change| edit(*step_id, change));
            edits.collect()
        };
        Some((edits(first), edits(after)))
    }

    fn puts(data: &PersistentData, args: &ModelingTransaction) -> Option<Put> {
        let (id, at) = match args {
            ModelingTransaction::Create(Create { id, before, .. })
            | ModelingTransaction::Reorder(Reorder { id, before, .. }) => (*id, *before),
            _ => return None,
        };
        let steps = data.steps();
        let position = steps.iter().position(|s| s.id == id);
        let next = position.and_then(|i| steps.get(i + 1)).map(|s| s.id);
        Some(Put {
            at: before(at.filter(|at| steps.iter().any(|s| s.id == *at))),
            object: before(Some(id)),
            next: before(next),
        })
    }

    fn removal(args: &ModelingTransaction) -> Vec<ModelingTransaction> {
        let ModelingTransaction::Edit {
            step_id,
            change: ModelingChange::Sketch(change),
        } = args
        else {
            return Vec::new();
        };
        let changes = match change {
            SketchChange::SetPattern { id, .. } => vec![SketchChange::DeletePattern { id: *id }],
            SketchChange::SetPolygon { id, .. } => vec![SketchChange::DeletePolygon { id: *id }],
            SketchChange::SetFillet { id, fillet } => {
                // A fillet set without its curve is dropped at once and leaves its constraints
                // and the center a chamfer got as it became a fillet.
                let corners = &fillet.corners;
                let constraints = corners.iter().flat_map(|c| &c.constraints);
                let centers = corners.iter().map(|c| corner_center(*id, c.sharp));
                std::iter::once(SketchChange::DeleteFillet { id: *id })
                    .chain(constraints.map(|id| SketchChange::DeleteConstraint { id: *id }))
                    .chain(centers.map(|id| SketchChange::DeletePoint { id }))
                    .collect()
            }
            _ => Vec::new(),
        };
        let changes = changes.into_iter();
        changes.map(|change| edit(*step_id, change)).collect()
    }

    fn builds_on(args: &ModelingTransaction) -> Vec<BuiltOn<ModelingTransaction>> {
        let ModelingTransaction::Edit {
            step_id,
            change: ModelingChange::Sketch(change),
        } = args
        else {
            return Vec::new();
        };
        let on = match change {
            SketchChange::AddEntity { entity, .. } | SketchChange::SetEntity { entity, .. } => {
                entity.points()
            }
            SketchChange::AddConstraint { constraint, .. }
            | SketchChange::SetConstraint { constraint, .. } => constraint.refs(),
            _ => return Vec::new(),
        };
        let edit = |change| edit(*step_id, change);
        // A constraint can hold a point or a curve, and each deletion passes over the other.
        let removal = |id| {
            vec![
                edit(SketchChange::DeletePoint { id }),
                edit(SketchChange::DeleteEntity { id }),
            ]
        };
        on.into_iter()
            .map(|id| (in_sketch(step_id, id), removal(id)))
            .collect()
    }

    fn naming(args: &ModelingTransaction) -> Option<Naming> {
        Some(match args {
            ModelingTransaction::SetParameter(set) => Naming::Sets(set.name.clone()),
            ModelingTransaction::RenameParameter { from, to } if expression::valid_name(to) => {
                Naming::Renames {
                    from: from.clone(),
                    to: to.clone(),
                }
            }
            ModelingTransaction::DeleteParameter {
                name,
                value,
                settled,
            } => Naming::Drops {
                name: name.clone(),
                left: value
                    .as_ref()
                    .map(|value| json!({ "value": value, "settled": settled })),
            },
            _ => return None,
        })
    }

    fn names(args: &ModelingTransaction) -> Vec<String> {
        let (name, text) = match args {
            ModelingTransaction::SetParameter(set) => (Some(&set.name), Some(&set.expression.text)),
            ModelingTransaction::RenameParameter { from, .. } => (Some(from), None),
            ModelingTransaction::DeleteParameter { name, value, .. } => {
                (Some(name), value.as_ref())
            }
            ModelingTransaction::SetExpression {
                expression: Some(expression),
                ..
            } => (None, Some(&expression.text)),
            _ => return Vec::new(),
        };
        let mut names = text.map_or_else(Vec::new, |text| expression::names(text));
        names.extend(name.cloned());
        names
    }

    fn named(data: &PersistentData) -> Vec<String> {
        data.parameters().iter().map(|p| p.name.clone()).collect()
    }

    fn object_named(name: &str) -> Value {
        parameter(name)
    }

    fn next_name(name: &str) -> String {
        expression::next_name(name)
    }

    fn unname(name: &str) -> Option<ModelingTransaction> {
        Some(ModelingTransaction::DeleteParameter {
            name: name.to_string(),
            value: None,
            settled: None,
        })
    }

    fn text(args: &ModelingTransaction) -> Option<TextAt> {
        match args {
            ModelingTransaction::SetParameter(set) => {
                Some((parameter(&set.name), json!(set.expression)))
            }
            ModelingTransaction::SetExpression {
                step_id,
                input,
                expression,
                ..
            } => Some((
                json!({ "step": step_id, "input": input }),
                json!(expression),
            )),
            _ => None,
        }
    }

    fn texts(data: &PersistentData) -> Vec<ModelingTransaction> {
        let parameters = data.parameters().iter().cloned();
        let steps = data.steps().iter();
        let inputs = steps.flat_map(|step| {
            let inputs = step.expressions.iter();
            inputs.map(|(input, expression)| ModelingTransaction::SetExpression {
                step_id: step.id,
                input: *input,
                expression: Some(expression.clone()),
                settled: None,
            })
        });
        parameters
            .map(ModelingTransaction::SetParameter)
            .chain(inputs)
            .collect()
    }

    fn follow_names(args: &ModelingTransaction, now: &StandIns) -> ModelingTransaction {
        match args {
            ModelingTransaction::SetParameter(set) => {
                ModelingTransaction::SetParameter(Parameter {
                    id: set.id,
                    name: follow_name(&set.name, now),
                    expression: follow_expression(&set.expression, now),
                })
            }
            ModelingTransaction::RenameParameter { from, to } => {
                ModelingTransaction::RenameParameter {
                    from: follow_name(from, now),
                    to: to.clone(),
                }
            }
            ModelingTransaction::DeleteParameter {
                name,
                value,
                settled,
            } => ModelingTransaction::DeleteParameter {
                name: follow_name(name, now),
                value: value.as_ref().map(|value| follow_text(value, now)),
                settled: settled.clone(),
            },
            ModelingTransaction::SetExpression {
                step_id,
                input,
                expression: Some(expression),
                settled,
            } => {
                // A sketch the deletion settled moves as it recorded, not by another solve.
                let recorded = |name: &String| match now.get(name)? {
                    StandIn::Left(left) if !left["settled"].is_null() => Some(Settled::default()),
                    StandIn::Leaves(left) => {
                        let steps: Vec<SettledStep> = read(&left["settled"])?;
                        let step = steps.iter().find(|s| s.step == *step_id);
                        Some(step.map_or_else(Settled::default, SettledStep::settled))
                    }
                    _ => None,
                };
                let names = expression::names(&expression.text);
                ModelingTransaction::SetExpression {
                    step_id: *step_id,
                    input: *input,
                    expression: Some(follow_expression(expression, now)),
                    settled: settled.clone().or_else(|| names.iter().find_map(recorded)),
                }
            }
            _ => args.clone(),
        }
    }

    fn follow_left(left: &Value, now: &StandIns) -> Value {
        let mut left = left.clone();
        if let Some(Value::String(text)) = left.get_mut("value") {
            *text = follow_text(text, now);
        }
        left
    }

    fn follow(
        args: &ModelingTransaction,
        from: &Value,
        to: &Value,
    ) -> Followed<ModelingTransaction> {
        let (ModelingTransaction::Create(Create { before, .. })
        | ModelingTransaction::Reorder(Reorder { before, .. })
        | ModelingTransaction::MoveFolder { before, .. }) = args
        else {
            return Followed::Same;
        };
        let place = |object: &Value| read::<Option<Uuid>>(object.get("before")?);
        let (Some(from), Some(to)) = (place(from), place(to)) else {
            return Followed::Same;
        };
        if *before != from {
            return Followed::Same;
        }
        match args {
            ModelingTransaction::Create(create) => {
                Followed::As(ModelingTransaction::Create(Create {
                    before: to,
                    ..create.clone()
                }))
            }
            ModelingTransaction::MoveFolder { id, steps, .. } => {
                Followed::As(ModelingTransaction::MoveFolder {
                    id: *id,
                    before: to,
                    steps: steps.clone(),
                })
            }
            ModelingTransaction::Reorder(Reorder { id, folder, .. }) => {
                let moved = ModelingTransaction::Reorder(Reorder {
                    id: *id,
                    before: to,
                    folder: *folder,
                });
                if to == Some(*id) {
                    Followed::Stays(moved)
                } else {
                    Followed::As(moved)
                }
            }
            _ => Followed::Same,
        }
    }
}

/// The sketch `args` changes a solve of, or where it only sits, looks or shows its dimensions
/// `None`.
const fn solved_step(args: &ModelingTransaction) -> Option<&Uuid> {
    match args {
        ModelingTransaction::Edit {
            step_id,
            change: ModelingChange::Sketch(change),
        } if !matches!(
            change,
            SketchChange::SetPlane(_)
                | SketchChange::PlaceDimension { .. }
                | SketchChange::SetConstruction { .. }
        ) =>
        {
            Some(step_id)
        }
        ModelingTransaction::SetExpression {
            step_id,
            input: Input::Dimension(_) | Input::SketchPattern { .. },
            ..
        } => Some(step_id),
        _ => None,
    }
}

/// What every deletion of a parameter changes: it puts a value into the sketches that use it.
fn deletions() -> Value {
    json!("deleted parameters")
}

impl SolvesParts for ModelingModule {
    fn changes(args: &ModelingTransaction) -> Vec<Value> {
        if let ModelingTransaction::DeleteParameter { settled, .. } = args {
            let settled = settled.iter().flatten().map(|settled| step(&settled.step));
            return std::iter::once(deletions()).chain(settled).collect();
        }
        solved_step(args).map(step).into_iter().collect()
    }

    fn solved(
        data: &PersistentData,
        args: &ModelingTransaction,
        rewritten: bool,
    ) -> Vec<(Value, Vec<Value>)> {
        let sketches = data.steps().iter();
        let mut sketches =
            sketches.filter(|step| matches!(step.operation, ModelingOperation::Sketch(_)));
        if let ModelingTransaction::DeleteParameter { name, settled, .. } = args {
            let solves = |sketch: &&Step| {
                let listed = settled.iter().flatten().any(|s| s.step == sketch.id);
                listed
                    || (sketch.solves_expressions()
                        && sketch
                            .live_expressions()
                            .any(|(_, e)| expression::names(&e.text).contains(name)))
            };
            return sketches
                .filter(solves)
                .map(|sketch| (step(&sketch.id), vec![step(&sketch.id), deletions()]))
                .collect();
        }
        let Some(sketch) =
            solved_step(args).and_then(|id| sketches.find(|sketch| sketch.id == *id))
        else {
            return Vec::new();
        };
        let mut read = vec![step(&sketch.id)];
        // A deletion put its value into the text, which nobody solved for.
        if rewritten
            && matches!(args, ModelingTransaction::SetExpression { expression: Some(e), .. }
                if e.is_plain())
        {
            read.push(deletions());
        }
        vec![(step(&sketch.id), read)]
    }

    fn solve_again(data: &mut PersistentData, part: &Value) {
        let id = uuid_at(part, "step");
        if let Some(step) = data.steps.iter_mut().find(|step| Some(step.id) == id) {
            step.merged = true;
        }
    }

    fn solves_again(data: &PersistentData, part: &Value) -> bool {
        let id = uuid_at(part, "step");
        let mut steps = data.steps().iter();
        steps.any(|step| step.merged && Some(step.id) == id)
    }
}
