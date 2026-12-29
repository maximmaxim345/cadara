//! Plan persistent sketch changes using only the committed Part and its matching build.
use super::wire::sketch_edit::{self as wire, Edit, Target};
use desktop_mcp::policy::Error;
use modeling_module::{
    expression::{Expression, Units},
    number::Input,
    operation::{
        sketch::{
            DimensionPlacement, Plane, Point2D, Sketch, SketchChange as Change,
            SketchConstraint as Constraint, SketchEntity as Entity, SketchPlane, SketchPoint,
        },
        sketch_commit::{
            constraint_value, drive_dimension, set_dimension_value, solve_edit, DriveError,
            ValueError,
        },
        sketch_edit::{extend_changes, trim_changes},
        sketch_solve::{defining_driven, solve_sketch},
        ModelingChange, ModelingOperation,
    },
    persistent_data::{BuiltModel, ModelingTransaction as Tx, PersistentData, Step},
};
use module::DataSection;
use serde_json::{json, Value};
use sketch_solver::{ConstraintState, SolveStatus};
use texts::untranslated;
use uuid::Uuid;

mod constrain;
mod read;
pub use read::inspect;

fn problem(message: &'static str) -> Error {
    Error::Design(message.into())
}

fn conflicts(ids: &[Uuid]) -> Error {
    let message = untranslated(
        "The other constraints cannot reach this value. Inspect these constraints or fixed points.",
    );
    Error::Design(format!("{message} {:?}", &ids[..ids.len().min(12)]))
}

fn id(target: &Target) -> Result<Uuid, Error> {
    target.id().ok_or(Error::Invalid)
}

fn unique<T>(items: &[(Uuid, T)], wanted: Uuid) -> Result<&T, Error> {
    let mut matches = items.iter().filter(|(i, _)| *i == wanted);
    let (_, value) = matches.next().ok_or(Error::Stale)?;
    if matches.next().is_some() {
        return Err(Error::Invalid);
    }
    Ok(value)
}

const fn sketch(step: &Step) -> Result<&Sketch, Error> {
    if let ModelingOperation::Sketch(s) = &step.operation {
        Ok(s)
    } else {
        Err(Error::Invalid)
    }
}

pub(super) const fn base(plane: wire::Plane) -> SketchPlane {
    SketchPlane::World(match plane {
        wire::Plane::Xy => Plane::XY,
        wire::Plane::Xz => Plane::XZ,
        wire::Plane::Yz => Plane::YZ,
    })
}

fn solver(sketch: &Sketch) -> (SolveStatus, Value) {
    let solved = solve_sketch(sketch, None);
    let (state, dof) = match solved.state {
        Some(ConstraintState::FullyConstrained) => ("fully_constrained", Some(0)),
        Some(ConstraintState::UnderConstrained { dof }) => ("under_constrained", Some(dof)),
        Some(ConstraintState::Redundant) => ("redundant", None),
        None => ("unknown", None),
    };
    let status = match solved.status {
        SolveStatus::Converged => "converged",
        SolveStatus::Inconsistent => "inconsistent",
        SolveStatus::TooLarge => "too_large",
    };
    (
        solved.status,
        json!({"status":status,"state":state,"dof":dof}),
    )
}

struct Editor<'a> {
    step: &'a Step,
    stored: &'a Sketch,
    shown: &'a Sketch,
    seed: Uuid,
}

impl Editor<'_> {
    fn point(&self, target: &Target) -> Result<Uuid, Error> {
        let id = id(target)?;
        unique(&self.stored.points, id)?;
        Ok(id)
    }

    fn entity(&self, target: &Target) -> Result<Uuid, Error> {
        let id = id(target)?;
        unique(&self.stored.entities, id)?;
        Ok(id)
    }

    #[allow(clippy::too_many_lines, reason = "one arm per sketch operation")]
    fn change(&self, edit: &Edit) -> Result<(Uuid, Vec<Change>), Error> {
        let added = |entity: Entity| {
            let ids = entity.points();
            if ids.iter().enumerate().any(|(i, id)| ids[..i].contains(id)) {
                return Err(Error::Invalid);
            }
            Ok((
                self.seed,
                vec![Change::AddEntity {
                    id: self.seed,
                    entity,
                }],
            ))
        };
        let stored = self.stored;
        let mut sequence = 0_u32;
        let next = || {
            sequence += 1;
            Uuid::new_v5(&self.seed, &sequence.to_be_bytes())
        };
        match edit {
            Edit::Point {
                xy_mm: [x, y],
                fixed,
                ..
            } => Ok((
                self.seed,
                vec![Change::AddPoint {
                    id: self.seed,
                    point: SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: *fixed,
                    },
                }],
            )),
            Edit::Line { start, end, .. } => added(Entity::Line {
                start: self.point(start)?,
                end: self.point(end)?,
            }),
            Edit::Circle {
                center, radius_mm, ..
            } => added(Entity::Circle {
                center: self.point(center)?,
                radius: *radius_mm,
            }),
            Edit::Arc {
                center, start, end, ..
            } => added(Entity::Arc {
                center: self.point(center)?,
                start: self.point(start)?,
                end: self.point(end)?,
            }),
            Edit::Ellipse {
                center,
                major,
                minor_mm,
                ..
            } => added(Entity::Ellipse {
                center: self.point(center)?,
                major: self.point(major)?,
                minor: *minor_mm,
            }),
            Edit::Construction {
                entity,
                construction,
                ..
            } => {
                let id = self.entity(entity)?;
                if stored.construction.contains(&id) == *construction
                    || stored.shape_owning(id).is_some()
                    || stored.is_projected(id)
                {
                    return Err(Error::Invalid);
                }
                Ok((
                    id,
                    vec![Change::SetConstruction {
                        id,
                        construction: *construction,
                    }],
                ))
            }
            Edit::Keep { constraint, .. } => {
                let id = id(constraint)?;
                unique(&stored.constraints, id)?;
                if !stored.is_automatic(id) {
                    return Err(Error::Invalid);
                }
                Ok((id, vec![Change::SetAutomatic { id, snapped: None }]))
            }
            Edit::RemoveConstraint { constraint, .. } => {
                let id = id(constraint)?;
                if stored.fillet_owning(id).is_some() {
                    return Err(Error::Invalid);
                }
                if !stored.is_anchored(id) {
                    unique(&stored.constraints, id)?;
                }
                Ok((id, vec![stored.constraint_removal(id)]))
            }
            Edit::Constrain { relation, .. } => Ok((self.seed, self.constrain(relation)?)),
            Edit::PlaceDimension {
                constraint,
                along_mm,
                across_mm,
                ..
            } => {
                let id = id(constraint)?;
                constraint_value(unique(&stored.constraints, id)?).ok_or(Error::Invalid)?;
                Ok((
                    id,
                    vec![Change::PlaceDimension {
                        id,
                        at: DimensionPlacement {
                            along: Some(*along_mm),
                            across: *across_mm,
                        },
                    }],
                ))
            }
            Edit::Plane { plane, .. } => Ok((self.step.id, vec![Change::SetBase(base(*plane))])),
            Edit::Offset { offset_mm, .. } => {
                if self.step.formula(&Input::SketchOffset).is_some() {
                    return Err(Error::Invalid);
                }
                Ok((self.step.id, vec![Change::SetOffset(*offset_mm)]))
            }
            Edit::Trim {
                entity,
                at_mm: [x, y],
                ..
            } => {
                let id = self.entity(entity)?;
                if stored.is_projected(id) {
                    return Err(Error::Invalid);
                }
                let changes = trim_changes(self.shown, id, Point2D::new(*x, *y), next)
                    .ok_or(Error::Invalid)?;
                Ok((id, changes))
            }
            Edit::Extend {
                entity, endpoint, ..
            } => {
                let id = self.entity(entity)?;
                let changes = extend_changes(self.shown, id, self.point(endpoint)?, next)
                    .ok_or(Error::Invalid)?;
                Ok((id, changes))
            }
            _ => Err(Error::Invalid),
        }
    }

    fn dimension(
        &self,
        target: &Target,
        unit: wire::Unit,
        value: f64,
    ) -> Result<(Uuid, Vec<Change>), Error> {
        let id = id(target)?;
        let c = unique(&self.shown.constraints, id)?;
        let angle = matches!(c, Constraint::Angle { .. });
        if angle != (unit == wire::Unit::Deg) || !wire::length(value) || (angle && value > 180.) {
            return Err(Error::Invalid);
        }
        let mut typed = self.shown.clone();
        typed.set_dimension(id, value);
        let value = constraint_value(unique(&typed.constraints, id)?).ok_or(Error::Invalid)?;
        let changes = if self.shown.is_driven(id) {
            drive_dimension(self.shown, id, value)
                .map_err(|DriveError::Defined(ids)| conflicts(&ids))?
        } else {
            set_dimension_value(self.shown, id, value).map_err(|e| match e {
                ValueError::TooLarge => Error::TooLarge,
                ValueError::Unreachable => conflicts(&defining_driven(self.shown, id, value)),
            })?
        };
        Ok((id, changes))
    }

    fn writes(&self, part: &PersistentData, edit: &Edit) -> Result<(Uuid, Vec<Tx>), Error> {
        let mut expressions = Vec::new();
        let (target, changes) = match edit {
            Edit::Dimension {
                constraint,
                value,
                unit,
                replace_expression,
                ..
            } => {
                let input = Input::Dimension(id(constraint)?);
                if self.step.formula(&input).is_some() {
                    if !replace_expression {
                        return Err(problem(texts::untranslated("This dimension has a formula. Set replace_expression or edit its expression.")));
                    }
                    expressions.push((input, None));
                }
                self.dimension(constraint, *unit, *value)?
            }
            Edit::Expression {
                constraint,
                expression,
                unit,
                ..
            } => {
                let input = Input::Dimension(id(constraint)?);
                let formula = Expression::new(expression.clone(), Units::default());
                let value = formula
                    .evaluate(input.unit(&self.step.operation), part.parameters())
                    .map_err(|_| {
                        problem(texts::untranslated(
                            "Check the expression, parameter names and units.",
                        ))
                    })?;
                expressions.push((input, Some(formula)));
                self.dimension(constraint, *unit, value)?
            }
            _ => self.change(edit)?,
        };
        let changes = solve_edit(self.stored, Some((self.stored, self.shown)), changes, true)
            .map_err(|_| {
                problem(texts::untranslated(
                    "A curve would collapse or lose an endpoint.",
                ))
            })?;
        expressions.extend(
            self.step
                .halved_by(&changes)
                .into_iter()
                .map(|(i, e)| (i, Some(e))),
        );
        let step_id = self.step.id;
        let tx = changes.into_iter().map(|c| Tx::Edit {
            step_id,
            change: ModelingChange::Sketch(c),
        });
        let formulas = expressions
            .into_iter()
            .map(|(input, expression)| Tx::SetExpression {
                step_id,
                input,
                expression,
                settled: None,
            });
        Ok((target, part.settled(tx.chain(formulas).collect())))
    }
}

/// Derive the writes again on the host from the same committed build and operation seed.
///
/// # Errors
/// Reject stale or ambiguous inputs and edits that the current sketch cannot solve.
pub fn plan(
    part: &PersistentData,
    model: &BuiltModel,
    edit: &Edit,
    seed: Uuid,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if !edit.valid() || seed.is_nil() {
        return Err(Error::Invalid);
    }
    let target = match edit {
        Edit::Create {
            name,
            plane,
            offset_mm,
        } => {
            let s = Sketch {
                plane: base(*plane).with_offset(*offset_mm),
                ..Sketch::default()
            };
            let writes = super::part_edit::create(part, seed, name, ModelingOperation::Sketch(s))?;
            return Ok((writes, seed, json!({"sketch":seed})));
        }
        Edit::Point { sketch, .. }
        | Edit::Line { sketch, .. }
        | Edit::Circle { sketch, .. }
        | Edit::Arc { sketch, .. }
        | Edit::Ellipse { sketch, .. }
        | Edit::Construction { sketch, .. }
        | Edit::Dimension { sketch, .. }
        | Edit::Expression { sketch, .. }
        | Edit::Constrain { sketch, .. }
        | Edit::Keep { sketch, .. }
        | Edit::RemoveConstraint { sketch, .. }
        | Edit::PlaceDimension { sketch, .. }
        | Edit::Plane { sketch, .. }
        | Edit::Offset { sketch, .. }
        | Edit::Trim { sketch, .. }
        | Edit::Extend { sketch, .. } => id(sketch)?,
    };
    let step = super::part_edit::step(part, target)?;
    if step.suppressed {
        return Err(Error::Invalid);
    }
    let stored = sketch(step)?;
    let shown = unique(&model.sketches, target)?;
    if shown.points.iter().any(|(i, _)| *i == seed)
        || shown.entities.iter().any(|(i, _)| *i == seed)
        || shown.constraints.iter().any(|(i, _)| *i == seed)
    {
        return Err(Error::Invalid);
    }
    let editor = Editor {
        step,
        stored,
        shown,
        seed,
    };
    let (object, writes) = editor.writes(part, edit)?;
    let mut next = part.clone();
    for tx in &writes {
        next.apply(tx.clone());
    }
    let updated = super::part_edit::step(&next, target)?;
    if updated == step {
        return Err(Error::Invalid);
    }
    let resolved = next.resolve(updated, &[]).map_err(|_| {
        problem(texts::untranslated(
            "The new sketch inputs could not be evaluated.",
        ))
    })?;
    let result = sketch(&resolved)?.with_projections(shown);
    if matches!(edit, Edit::Constrain { .. }) {
        unique(&result.constraints, seed)?;
    }
    let (status, report) = solver(&result);
    match status {
        SolveStatus::TooLarge => return Err(Error::TooLarge),
        SolveStatus::Inconsistent => {
            return Err(problem(texts::untranslated(
                "The edited sketch cannot solve. Inspect its constraints.",
            )))
        }
        SolveStatus::Converged => {}
    }
    Ok((
        writes,
        object,
        json!({"sketch":target,"object":object,"solver":report}),
    ))
}
