//! Plan persistent sketch changes using only the committed Part and its matching build.
use super::wire::sketch_edit::{self as wire, Edit, Target};
use crate::input;
use crate::inspection::GeometryKey;
use crate::PlanError as Error;
use ::project::{DataId, ProjectView};
use model_cache::ModelCache;
use modeling_module::{
    expression::{Expression, Parameter, Units},
    inputs::{NoProject, ProjectInputs},
    number::{Input, Unit},
    operation::{
        sketch::{
            axis_ends, axis_line, DimensionPlacement, Plane, Point2D, Sketch,
            SketchChange as Change, SketchConstraint as Constraint, SketchEntity as Entity,
            SketchPlane, SketchPoint, ORIGIN, X_AXIS, Y_AXIS,
        },
        sketch_commit::{
            constraint_value, drive_dimension, set_dimension_value, solve_edit, DriveError,
            ValueError,
        },
        sketch_diagnostics::sketch_diagnostics,
        sketch_edit::{extension, trim_changes},
        sketch_rectangle::{dimensioned, Anchor, Dimensioned},
        sketch_solve::{defining_driven, solve_sketch, SolvedSketch},
        sketch_transform::TransformValues,
        ModelingOperation,
    },
    persistent_data::{BuiltModel, ModelingTransaction as Tx, PersistentData, Step},
    tool::{self, sketch::keep, sketch_curves::set_construction},
    topo::name::{SubshapeKind, TopoRef},
    ModelingModule,
};
use module::DataSection;
use serde_json::{json, Value};
use sketch_solver::{ConstraintState, SolveStatus};
use std::{borrow::Cow, collections::BTreeMap, sync::Arc};
use texts::untranslated;
use uuid::Uuid;

mod constrain;
mod corner;
pub mod image;
mod modify;
mod pattern;
mod point;
mod polygon;
mod profile;
mod project;
mod read;
mod size;
mod slot;
mod spline;
pub(crate) mod text;
pub(crate) use pattern::numbers;
pub use profile::profile_changes;
pub use project::plan_projection;
pub use read::{frame_report, inspect, plane_report};
pub(crate) use size::check_counts;
pub use size::{counts_by_formula, curve_count, without_copies, MOST_CURVES};
pub(crate) use spline::has_spline;

fn problem(message: &'static str) -> Error {
    Error::Design(message.into())
}

fn conflicts(ids: &[Uuid]) -> Error {
    let message = untranslated(
        "The other constraints cannot reach this value. Inspect these constraints or fixed points.",
    );
    Error::Design(format!("{message} {:?}", &ids[..ids.len().min(12)]))
}

/// Names what holds an edited sketch in two places at once.
fn inconsistent(stored: &Sketch, solved: &Sketch) -> Error {
    let ids = sketch_diagnostics(stored, solved)
        .definition
        .map_or_else(Vec::new, |definition| definition.conflicts);
    if ids.is_empty() {
        return problem(untranslated(
            "The edited sketch cannot solve. Inspect its constraints.",
        ));
    }
    let message = untranslated(
        "The edited sketch cannot solve. These constraints or fixed points contradict each other.",
    );
    Error::Design(format!("{message} {:?}", &ids[..ids.len().min(12)]))
}

fn id(target: &Target) -> Result<Uuid, Error> {
    target.id().ok_or(Error::Invalid)
}

// These IDs are part of the sketch frame and cannot name stored geometry.
fn reserved(id: Uuid) -> bool {
    matches!(id, ORIGIN | X_AXIS | Y_AXIS) || axis_ends().iter().any(|(end, _)| id == *end)
}

fn no_value() -> Error {
    input(untranslated(
        "This constraint has no value. Give a dimension, listed with its value by sketch.",
    ))
}

fn unique<T>(items: &[(Uuid, T)], wanted: Uuid) -> Result<&T, Error> {
    let mut matches = items.iter().filter(|(i, _)| *i == wanted);
    let (_, value) = matches.next().ok_or(Error::Stale)?;
    if matches.next().is_some() {
        return Err(Error::Invalid);
    }
    Ok(value)
}

fn sketch(step: &Step) -> Result<&Sketch, Error> {
    if let ModelingOperation::Sketch(s) = &step.operation {
        Ok(s)
    } else {
        Err(input(untranslated("sketch takes a sketch step, and the step given is none. List the sketches with inspect steps.")))
    }
}

pub(super) const fn base(plane: wire::Plane) -> SketchPlane {
    SketchPlane::World(match plane {
        wire::Plane::Xy => Plane::XY,
        wire::Plane::Xz => Plane::XZ,
        wire::Plane::Yz => Plane::YZ,
    })
}

/// The plane a sketch goes on: an origin plane or the datum plane of an earlier step.
fn drawn_on(
    part: &PersistentData,
    model: &BuiltModel,
    (plane, datum): (Option<wire::Plane>, Option<&Target>),
    sketch: Option<Uuid>,
) -> Result<SketchPlane, Error> {
    match (plane, datum) {
        (Some(plane), None) => Ok(base(plane)),
        (None, Some(datum)) => {
            let datum = id(datum)?;
            let plane = super::part_edit::datum_plane(part, model, datum)?;
            let position = |step| part.steps().iter().position(|s| s.id == step);
            if sketch.is_some_and(|sketch| position(sketch) < position(datum)) {
                return Err(problem(untranslated(
                    "The datum plane comes after this sketch. Move it before the sketch with reorder first.",
                )));
            }
            Ok(plane)
        }
        _ => Err(Error::Invalid),
    }
}

fn solver_report(solved: &SolvedSketch) -> (SolveStatus, Value) {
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
    part: &'a PersistentData,
    model: &'a BuiltModel,
    step: &'a Step,
    stored: &'a Sketch,
    shown: &'a Sketch,
    seed: Uuid,
    /// The parameters of the assembly around the Part.
    outer: &'a [Parameter],
    /// All parameters a formula can name, the Part's own first.
    scope: Cow<'a, [Parameter]>,
    /// What the part of the sketch reads of its project.
    inputs: &'a dyn ProjectInputs,
}

fn formula(scope: &[Parameter], text: &str, unit: Unit) -> Result<(f64, Expression), Error> {
    let expression = Expression::new(text, Units::default());
    let value = expression.evaluate(unit, scope).map_err(|error| {
        let refusal = crate::formula::refusal(&expression, Some(unit), scope, scope, &error);
        Error::Design(refusal)
    })?;
    Ok((value, expression))
}

fn length(scope: &[Parameter], size: &wire::Length) -> Result<(f64, Option<Expression>), Error> {
    match size {
        wire::Length::Millimeters(value) => Ok((*value, None)),
        wire::Length::Expression(text) => {
            let (value, expression) = formula(scope, text, Unit::Millimeter)?;
            if !wire::length(value) {
                return Err(input(untranslated(
                    "The expression gives a length outside of 0.001 to 1000000 mm.",
                )));
            }
            Ok((value, Some(expression)))
        }
    }
}

/// Deterministic sub-IDs do not depend on existing sketch contents.
#[derive(Clone, Copy)]
struct Profile {
    seed: Uuid,
}

impl Profile {
    fn sub_ids(self) -> impl FnMut() -> Uuid {
        let mut sequence = 0_u32;
        move || {
            sequence += 1;
            Uuid::new_v5(&self.seed, &sequence.to_be_bytes())
        }
    }
}

impl Editor<'_> {
    const fn profile(&self) -> Profile {
        Profile { seed: self.seed }
    }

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
                return Err(input(untranslated(
                    "The curve names one point twice. Give a different point for each place.",
                )));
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
        let next = self.profile().sub_ids();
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
            Edit::MovePoint { point, xy_mm, .. } => self.move_point(point, *xy_mm),
            Edit::ReleaseFix { geometry, .. } => self.release_fix(geometry),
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
            Edit::Spline {
                through, closed, ..
            } => added(self.spline(through, *closed)?),
            Edit::Construction {
                entity,
                construction,
                ..
            } => {
                let id = self.entity(entity)?;
                let owned = stored.shape_owning(id).is_some() || stored.is_projected(id);
                if owned || axis_line(id).is_some() {
                    return Err(input(untranslated("The curve belongs to a polygon, a text or a projection, or is an axis. These keep their own.")));
                }
                let change = set_construction(stored, id, *construction).ok_or(
                    Error::Unchanged(untranslated("The curve already is as asked.")),
                )?;
                Ok((id, vec![change]))
            }
            Edit::Keep { constraint, .. } => {
                let id = id(constraint)?;
                unique(&stored.constraints, id)?;
                let change = keep(stored, id).ok_or(Error::Unchanged(untranslated(
                    "This constraint is no automatic one, so it stays already.",
                )))?;
                Ok((id, vec![change]))
            }
            Edit::RemoveConstraint { constraint, .. } => {
                let id = id(constraint)?;
                if stored.fillet_owning(id).is_some() {
                    return Err(input(untranslated(
                        "This constraint belongs to a sketch fillet or chamfer and goes with it.",
                    )));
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
                constraint_value(unique(&stored.constraints, id)?).ok_or_else(no_value)?;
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
            Edit::Plane { plane, datum, .. } => {
                let sketch = self.step.id;
                let picked = (*plane, datum.as_ref());
                let base = drawn_on(self.part, self.model, picked, Some(sketch))?;
                Ok((sketch, vec![Change::SetBase(base)]))
            }
            Edit::Offset { offset_mm, .. } => {
                if self.step.formula(&Input::SketchOffset).is_some() {
                    return Err(input(untranslated("The offset of this sketch follows a formula. Change the parameter it reads.")));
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
                    return Err(input(untranslated(
                        "The curve is a projection of the model and cannot be trimmed.",
                    )));
                }
                let changes = trim_changes(self.shown, id, Point2D::new(*x, *y), next)
                    .ok_or_else(|| input(untranslated("Nothing crosses the curve around at_mm, or at_mm is not on it. Give a point of the part to remove.")))?;
                Ok((id, changes))
            }
            Edit::Extend {
                entity, endpoint, ..
            } => {
                let id = self.entity(entity)?;
                let changes = extension(self.shown, id, self.point(endpoint)?, next)
                    .ok_or_else(|| {
                        input(untranslated(
                            "The curve meets nothing beyond this end, or endpoint is no end of it.",
                        ))
                    })?
                    .changes(self.shown)
                    .map_err(|e| problem(e.reason()))?;
                Ok((id, changes))
            }
            Edit::Resize {
                entity, radius_mm, ..
            } => self.resize(entity, *radius_mm),
            Edit::Pattern { curves, layout, .. } => self.add_pattern(curves, layout),
            Edit::EditPattern {
                pattern,
                curves,
                layout,
                ..
            } => self.edit_pattern(pattern, curves.as_deref(), layout.as_ref()),
            Edit::Corner { corners, shape, .. } => self.add_corner(corners, shape),
            Edit::EditCorner {
                fillet,
                corners,
                shape,
                ..
            } => self.edit_corner(fillet, corners.as_deref(), shape.as_ref()),
            Edit::ReleaseCorner { fillet, .. } => self.release_corner(fillet),
            Edit::DrivenDimension { measure, .. } => Ok((self.seed, self.driven(measure)?)),
            Edit::Text {
                curve,
                content,
                height_mm,
                font,
                align,
                stands,
                turned,
                ..
            } => self.add_text(
                curve,
                &text::Fields {
                    content: Some(content),
                    height: Some(*height_mm),
                    font: Some(*font),
                    align: Some(*align),
                    stands: Some(*stands),
                    turned: Some(*turned),
                },
            ),
            Edit::EditText {
                text,
                content,
                height_mm,
                font,
                align,
                stands,
                turned,
                ..
            } => self.edit_text(
                text,
                &text::Fields {
                    content: content.as_ref(),
                    height: *height_mm,
                    font: *font,
                    align: *align,
                    stands: *stands,
                    turned: *turned,
                },
            ),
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
            return Err(input(untranslated(
                "An angle takes deg up to 180, every other dimension mm from 0.001 to 1000000.",
            )));
        }
        let mut typed = self.shown.clone();
        typed.set_dimension(id, value);
        let value = constraint_value(unique(&typed.constraints, id)?).ok_or_else(no_value)?;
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

    fn rectangle(
        &self,
        anchor: wire::Anchor,
        [x, y]: [f64; 2],
        [width, height]: [&wire::Length; 2],
        expressions: &mut Vec<(Input, Option<Expression>)>,
    ) -> Result<Dimensioned, Error> {
        let anchor = match anchor {
            wire::Anchor::Corner => Anchor::Corner,
            wire::Anchor::Center => Anchor::Center,
        };
        let (width, width_formula) = length(&self.scope, width)?;
        let (height, height_formula) = length(&self.scope, height)?;
        let shape = dimensioned(
            anchor,
            (self.seed, Point2D::new(x, y)),
            width,
            height,
            self.profile().sub_ids(),
        )
        .ok_or(Error::Invalid)?;
        for (id, expression) in [
            (shape.width_constraint, width_formula),
            (shape.height_constraint, height_formula),
        ] {
            if let Some(expression) = expression {
                expressions.push((Input::Dimension(id), Some(expression)));
            }
        }
        Ok(shape)
    }

    fn check_profile(&self, changes: &[Change]) -> Result<(), Error> {
        use modeling_module::operation::sketch_polygon::PolygonPart;
        let mut added = std::collections::BTreeSet::new();
        let mut fresh = |id| {
            if id == Uuid::nil()
                || reserved(id)
                || !added.insert(id)
                || [self.stored, self.shown].iter().any(|sketch| {
                    sketch.point_position(id).is_some()
                        || sketch.entity(id).is_some()
                        || sketch.constraints.iter().any(|(i, _)| *i == id)
                        || sketch.polygon(id).is_some()
                        || sketch
                            .patterns
                            .iter()
                            .any(|(i, p)| *i == id || p.sources.contains(&id))
                        || sketch.fillets.iter().any(|(i, _)| *i == id)
                })
                || self
                    .step
                    .expressions
                    .iter()
                    .any(|(input, _)| *input == Input::Dimension(id))
            {
                return Err(Error::Invalid);
            }
            Ok(())
        };
        for change in changes {
            match change {
                Change::AddPoint { id, point } => {
                    if !wire::coordinate(point.pos.x) || !wire::coordinate(point.pos.y) {
                        return Err(input(untranslated(
                            "A point would lie beyond 1000000 mm from the origin of the sketch.",
                        )));
                    }
                    fresh(*id)?;
                }
                Change::AddEntity { id, .. } | Change::AddConstraint { id, .. } => fresh(*id)?,
                Change::SetPolygon { id, polygon } => {
                    fresh(*id)?;
                    // The center and first corner have explicit AddPoint writes.
                    // The polygon creates all its other IDs implicitly.
                    for (piece, kind) in polygon.parts(*id) {
                        if !matches!(kind, PolygonPart::Center | PolygonPart::Corner(0)) {
                            fresh(piece)?;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Checks what `planned` writes on the edited sketch and adds what its solver says.
    fn finish(
        &self,
        part: &PersistentData,
        edit: Option<&Edit>,
        new_profile: bool,
        (object, writes, mut result): (Uuid, Vec<Tx>, Value),
    ) -> Result<(Vec<Tx>, Uuid, Value), Error> {
        let target = self.step.id;
        let mut next = part.clone();
        for tx in &writes {
            next.apply(tx.clone());
        }
        let updated = super::part_edit::step(&next, target)?;
        if updated == self.step {
            return Err(Error::Unchanged(untranslated(
                "Nothing changed, the sketch already is as asked.",
            )));
        }
        let resolved = next.resolve(updated, self.outer).map_err(|_| {
            problem(texts::untranslated(
                "The new sketch inputs could not be evaluated.",
            ))
        })?;
        let edited = sketch(&resolved)?;
        let solved = edited.with_projections(&project::kept_projections(self.shown, edited));
        if matches!(
            edit,
            Some(Edit::Constrain { .. } | Edit::DrivenDimension { .. })
        ) {
            unique(&solved.constraints, self.seed)?;
        }
        // Validate the result so removing a broken relation can repair a sketch.
        if new_profile {
            image::check_solver_input(&solved)?;
        } else {
            image::check_semantics(&solved)?;
        }
        let solution = solve_sketch(&solved, None);
        let (status, report) = solver_report(&solution);
        match status {
            SolveStatus::TooLarge => return Err(Error::TooLarge),
            SolveStatus::Inconsistent => return Err(inconsistent(edited, &solved)),
            SolveStatus::Converged => {}
        }
        spline::check_edit(self.shown, &solved, &solution)?;
        if let Some(Edit::MovePoint { xy_mm: [x, y], .. }) = edit {
            point::check_target(*unique(&solution.positions, object)?, Point2D::new(*x, *y))?;
        }
        if let Some(edit) = edit {
            let sketches = [self.stored, &solved];
            modified(edit, sketches, &solution, object, self.inputs, &mut result)?;
        }
        // A changed contour can also multiply the work of a later pattern or sweep.
        super::part_edit::check_budget_with_host(part, &next, self.outer, self.inputs)?;
        result["sketch"] = json!(target);
        result["object"] = json!(object);
        result["solver"] = report;
        Ok((writes, object, result))
    }

    #[allow(clippy::too_many_lines, reason = "one arm per edit")]
    fn writes(&self, part: &PersistentData, edit: &Edit) -> Result<(Uuid, Vec<Tx>, Value), Error> {
        self.check_size(edit)?;
        let mut expressions = Vec::new();
        let mut result = json!({});
        let (target, changes) = match edit {
            Edit::Rectangle {
                anchor,
                xy_mm,
                width_mm,
                height_mm,
                ..
            } => {
                let shape =
                    self.rectangle(*anchor, *xy_mm, [width_mm, height_mm], &mut expressions)?;
                result = json!({
                    "width_constraint":shape.width_constraint, "height_constraint":shape.height_constraint,
                    "corners":shape.rectangle.corners, "lines":shape.rectangle.lines,
                });
                (shape.anchor, shape.changes)
            }
            Edit::RoundProfile {
                x_mm,
                y_mm,
                radius_mm,
                ..
            } => {
                let (changes, profile) =
                    self.round_profile([x_mm, y_mm], radius_mm, &mut expressions)?;
                result = profile;
                (self.seed, changes)
            }
            Edit::RegularPolygon { .. } => {
                let (changes, polygon) =
                    self.profile()
                        .regular_polygon(&self.scope, edit, &mut expressions)?;
                result = polygon;
                (self.seed, changes)
            }
            Edit::Slot { .. } => {
                let (changes, slot) = self.profile().slot(&self.scope, edit, &mut expressions)?;
                slot::check_slot(&changes)?;
                result = slot;
                (self.seed, changes)
            }
            Edit::SetCoordinate {
                constraint,
                offset_mm,
                replace_expression,
                ..
            } => {
                self.set_coordinate(constraint, offset_mm, *replace_expression, &mut expressions)?
            }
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
                let (value, formula) =
                    formula(&self.scope, expression, input.unit(&self.step.operation))?;
                if self.holds(input, &formula) && !self.shown.is_driven(id(constraint)?) {
                    return Err(Error::Unchanged(super::part_edit::STORED));
                }
                expressions.push((input, Some(formula)));
                self.dimension(constraint, *unit, value)?
            }
            Edit::Delete { geometry, .. } => {
                let written = self.delete(geometry)?;
                result = written.report;
                (written.target, written.changes)
            }
            Edit::Transform {
                geometry,
                move_mm: [x, y],
                angle_deg,
                scale,
                about,
                copy,
                ..
            } => {
                let written = self.transform(&modify::Move {
                    geometry,
                    values: TransformValues {
                        x: *x,
                        y: *y,
                        angle: *angle_deg,
                        scale: *scale,
                    },
                    about: about.as_ref(),
                    copy: *copy,
                })?;
                result = written.report;
                expressions = written.expressions;
                (written.target, written.changes)
            }
            _ => self.change(edit)?,
        };
        if matches!(
            edit,
            Edit::Rectangle { .. }
                | Edit::RoundProfile { .. }
                | Edit::RegularPolygon { .. }
                | Edit::Slot { .. }
                | Edit::Spline { .. }
        ) {
            self.check_profile(&changes)?;
        }
        let writes = self.transactions(part, changes, expressions)?;
        Ok((target, writes, result))
    }

    /// Whether `input` reads `formula` already.
    fn holds(&self, input: Input, formula: &Expression) -> bool {
        let unit = input.unit(&self.step.operation);
        let stored = self.step.formula(&input);
        stored.is_some_and(|stored| tool::expressions::is_shown(stored, formula, unit, &self.scope))
    }

    fn transactions(
        &self,
        part: &PersistentData,
        changes: Vec<Change>,
        expressions: Vec<(Input, Option<Expression>)>,
    ) -> Result<Vec<Tx>, Error> {
        // A signed distance or diameter may need a longer expression than the
        // one supplied. It must still be readable and editable in full.
        if expressions.iter().any(|(_, formula)| {
            formula
                .as_ref()
                .is_some_and(|e| e.text.len() > wire::MAX_TEXT_BYTES)
        }) {
            return Err(Error::TooLarge);
        }
        let changes = solve_edit(self.stored, Some((self.stored, self.shown)), changes, true)
            .map_err(|_| {
                problem(texts::untranslated(
                    "A curve would collapse or lose an endpoint.",
                ))
            })?;
        Ok(part.settled(tool::sketch::edits(self.step, changes, expressions)))
    }
}

fn editor<'a>(
    (part, outer): (&'a PersistentData, &'a [Parameter]),
    model: &'a BuiltModel,
    target: Uuid,
    seed: Uuid,
    new_profile: bool,
    inputs: &'a dyn ProjectInputs,
) -> Result<Editor<'a>, Error> {
    let step = super::part_edit::step(part, target)?;
    if step.suppressed {
        return Err(input(untranslated(
            "The sketch is suppressed. Turn it on with suppress before changing it.",
        )));
    }
    let stored = sketch(step)?;
    let shown = unique(&model.sketches, target)?;
    if shown.points.iter().any(|(i, _)| *i == seed)
        || shown.entities.iter().any(|(i, _)| *i == seed)
        || shown.constraints.iter().any(|(i, _)| *i == seed)
        || shown.pattern(seed).is_some()
        || shown.fillet(seed).is_some()
        || shown.polygon(seed).is_some()
    {
        return Err(Error::Invalid);
    }
    if new_profile {
        // Bound existing patterns and check their references before solve_edit
        // regenerates copies or follows projected geometry.
        image::check_edit_input((part, outer), step, stored)?;
        image::check_solver_input(shown)?;
    }
    Ok(Editor {
        part,
        model,
        step,
        stored,
        shown,
        seed,
        outer,
        scope: part.parameters().scoped(outer),
        inputs,
    })
}

/// Refuses the result of a modify tool as its dialog does, and reports what it made and took away.
fn modified(
    edit: &Edit,
    [before, after]: [&Sketch; 2],
    solution: &SolvedSketch,
    object: Uuid,
    inputs: &dyn ProjectInputs,
    result: &mut Value,
) -> Result<(), Error> {
    let report = match edit {
        Edit::Pattern { .. } | Edit::EditPattern { .. } => pattern::check(after, object)?,
        Edit::Corner { .. } | Edit::EditCorner { .. } => corner::report(after, object)?,
        Edit::Text { .. } | Edit::EditText { .. } => text::report(after, object, inputs)?,
        Edit::Resize { radius_mm, .. } => {
            modify::check_radius(solution, object, *radius_mm)?;
            json!({})
        }
        Edit::Delete { .. } | Edit::ReleaseCorner { .. } | Edit::Transform { .. } => json!({}),
        _ => return Ok(()),
    };
    if let (Value::Object(result), Value::Object(report)) = (&mut *result, report) {
        result.extend(report);
    }
    result["removed"] = modify::removed(before, after);
    Ok(())
}

/// Derive the writes again on the host from the same committed build and operation seed.
/// Reads nothing outside `part`. For one of a project use [`plan_in`].
///
/// Reads nothing outside `part`. For one of a project use [`plan_in`], as a part modeled in an
/// assembly also reads the parameters around it.
///
/// Constraints may reference the origin and axes returned by [`inspect`].
/// The origin is a point, and each axis is an infinite line without a length
/// or midpoint. Geometry edits and Fix still require stored items.
///
/// # Errors
/// Reject stale or ambiguous inputs and edits that the current sketch cannot solve.
pub fn plan(
    part: &PersistentData,
    model: &BuiltModel,
    edit: &Edit,
    seed: Uuid,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    plan_with((part, &[]), model, edit, seed, &NoProject)
}

/// Like [`plan`] for the Part `data` as it stands in `view`.
///
/// Its formulas also read the parameters of the assembly around it, and its steps and texts the
/// files of the project. `keys` holds the handles the host bound to its picks.
///
/// # Errors
/// Like [`plan`], and rejects missing, stale or repeated picks and those of another document.
pub fn plan_in(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    data: DataId,
    edit: &Edit,
    seed: Uuid,
    keys: &BTreeMap<Uuid, GeometryKey>,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if !edit.selections().is_empty() {
        return project::plan_selected(view, cache, data, edit, seed, keys);
    }
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .ok_or(Error::Invalid)?
        .persistent;
    let model = crate::inspection::build(cache, view, data)?;
    let inputs = super::part_edit::Inputs::of(view, data, &model);
    plan_with((part, &inputs.outer), &model, edit, seed, &inputs)
}

fn plan_with(
    (part, outer): (&PersistentData, &[Parameter]),
    model: &BuiltModel,
    edit: &Edit,
    seed: Uuid,
    inputs: &dyn ProjectInputs,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if !edit.valid() || seed.is_nil() || reserved(seed) {
        return Err(Error::Invalid);
    }
    let target = match edit {
        Edit::Create {
            name,
            plane,
            datum,
            offset_mm,
        } => {
            let plane = drawn_on(part, model, (*plane, datum.as_ref()), None)?;
            let s = Sketch {
                plane: plane.with_offset(*offset_mm),
                ..Sketch::default()
            };
            let writes = super::part_edit::create(part, seed, name, ModelingOperation::Sketch(s))?;
            return Ok((writes, seed, json!({"sketch":seed})));
        }
        Edit::Point { sketch, .. }
        | Edit::MovePoint { sketch, .. }
        | Edit::ReleaseFix { sketch, .. }
        | Edit::Rectangle { sketch, .. }
        | Edit::RoundProfile { sketch, .. }
        | Edit::RegularPolygon { sketch, .. }
        | Edit::Slot { sketch, .. }
        | Edit::Spline { sketch, .. }
        | Edit::SetCoordinate { sketch, .. }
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
        | Edit::Extend { sketch, .. }
        | Edit::Delete { sketch, .. }
        | Edit::Resize { sketch, .. }
        | Edit::Pattern { sketch, .. }
        | Edit::EditPattern { sketch, .. }
        | Edit::Corner { sketch, .. }
        | Edit::EditCorner { sketch, .. }
        | Edit::ReleaseCorner { sketch, .. }
        | Edit::Transform { sketch, .. }
        | Edit::DrivenDimension { sketch, .. }
        | Edit::Text { sketch, .. }
        | Edit::EditText { sketch, .. } => id(sketch)?,
        // Its picks need the handles of the connection, see `plan_in`.
        Edit::Project { .. } => return Err(Error::Invalid),
    };
    let new_profile = matches!(
        edit,
        Edit::RegularPolygon { .. } | Edit::Slot { .. } | Edit::Spline { .. }
    );
    let editor = editor((part, outer), model, target, seed, new_profile, inputs)?;
    let planned = editor.writes(part, edit)?;
    editor.finish(part, Some(edit), new_profile, planned)
}
