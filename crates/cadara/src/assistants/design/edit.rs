//! Create documents and rebuild proposed Part edits before the window can accept them.

use super::{
    document, extrusion, inspect, problem, Answer, Error, ModelingModule, ModuleRegistry, Project,
    ProjectView,
};
use assembly_workspace::AssemblyWorkspace;
use desktop_mcp::policy::DocumentKind;
use drawing_workspace::DrawingWorkspace;
use model_cache::ModelCache;
use modeling_module::{
    expression::{is_literal, Expression, LengthUnit, Parameter, Units, Values},
    number::{Input, Number},
    operation::{
        extrude::{Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection},
        sketch::{
            DistanceAxis, Plane, Point2D, Sketch, SketchConstraint, SketchEntity, SketchPlane,
            SketchPoint,
        },
        ModelingChange, ModelingOperation,
    },
    persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData},
    tool::parameters::ParameterTool,
};
use part_workspace::PartWorkspace;
use project::{Change, ChangeBuilder, DataId};
use serde_json::json;
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;
use workspace_kit::kinds::Kind;

pub(super) struct Adjustment<'a> {
    pub document: Uuid,
    pub parameter: Uuid,
    pub value: f64,
    pub unit: &'a str,
}

impl Adjustment<'_> {
    pub fn apply(
        &self,
        project: &mut Project,
        reg: &ModuleRegistry,
        view: &Arc<ProjectView>,
        cache: &ModelCache,
        preview: bool,
    ) -> Answer {
        let doc = document(view, self.document)?;
        let data = doc.primary();
        let part = view
            .open_data_by_id::<ModelingModule>(data)
            .ok_or_else(|| {
                problem(untranslated(
                    "Choose a Part. Assembly parameters can only be inspected.",
                ))
            })?
            .persistent;
        let params = part.parameters();
        let old = params
            .iter()
            .find(|p| p.id == self.parameter)
            .ok_or_else(|| {
                problem(untranslated(
                    "Unknown parameter. Inspect parameters for its current ID.",
                ))
            })?;
        let values = Values::new(params);
        if !is_literal(&old.expression.text) {
            return Err(problem(untranslated(
                "This parameter uses a formula. Change a literal input to preserve the formula.",
            )));
        }
        let (unit, previous) = inspect::measurement(old, &values).ok_or_else(|| {
            problem(untranslated(
                "Fix the parameter expression in the app first.",
            ))
        })?;
        if self.unit != unit {
            return Err(problem(untranslated(
                "Unit mismatch. Use the exact unit returned by inspect.",
            )));
        }
        if previous.to_bits() == self.value.to_bits() {
            return Err(problem(untranslated(
                "The parameter already has this value.",
            )));
        }
        let before = inspect::parameter(old, &values);
        let original = inspect::build(cache, view, data)?;
        let mut changes = ChangeBuilder::from(view.as_ref());
        let (_, edits) = cache.trying(data, || {
            parameter_edits(view, self.document, self.parameter, self.value, unit)
        })?;
        for tx in edits {
            changes.push(Change::new_transaction::<ModelingModule>(data, tx));
        }
        project
            .apply_changes_in(changes, data, reg)
            .map_err(|_| Error::Failed)?;
        let updated = Arc::new(project.create_view(reg).map_err(|_| Error::Failed)?);
        let model = rebuilt(cache, &updated, data)?;
        let table = updated
            .open_data_by_id::<ModelingModule>(data)
            .ok_or(Error::Failed)?
            .persistent
            .parameters();
        let actual = table
            .iter()
            .find(|p| p.id == self.parameter)
            .ok_or(Error::Failed)?;
        let values = Values::new(table);
        if inspect::measurement(actual, &values) != Some((unit, self.value)) {
            return Err(problem(untranslated(
                "The model could not keep that value. Try a different size.",
            )));
        }
        let (_, diagnostics) = super::batch::dependents(cache, view, &updated)?;
        Ok(
            json!({"document":doc.id,"preview":preview,"before":before,"after":inspect::parameter(actual,&values),
            "geometry_before":inspect::geometry(&original),"geometry_after":inspect::geometry(&model),
            "diagnostics":diagnostics,
            "review":if preview {"change_parameter"} else {"history"}}),
        )
    }
}

/// Derive the entire authorized delta independently of the worker output.
pub fn parameter_edits(
    view: &ProjectView,
    document_id: Uuid,
    parameter: Uuid,
    value: f64,
    unit: &str,
) -> Result<(DataId, Vec<ModelingTransaction>), Error> {
    let data = document(view, document_id)?.primary();
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .ok_or(Error::Denied)?
        .persistent;
    let params = part.parameters();
    let mut new = params
        .iter()
        .find(|p| p.id == parameter)
        .ok_or(Error::Denied)?
        .clone();
    let (actual, old) = inspect::measurement(&new, &Values::new(params)).ok_or(Error::Denied)?;
    if !is_literal(&new.expression.text) || unit != actual || old.to_bits() == value.to_bits() {
        return Err(Error::Denied);
    }
    let text = if unit == "scalar" {
        value.to_string()
    } else {
        format!("{value} {unit}")
    };
    new.expression = Expression::new(text, new.expression.units);
    let writes = ParameterTool::new(part, &[], None).save(Some(new), None);
    let edits = writes.map_err(|_| Error::Denied)?.into_persistent();
    let mut next = part.clone();
    for edit in &edits {
        module::DataSection::apply(&mut next, edit.clone());
    }
    super::part_edit::check_placed_budget(view, data, part, &next)?;
    Ok((data, edits))
}

fn rebuilt(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    data: DataId,
) -> Result<Arc<BuiltModel>, Error> {
    let model = inspect::build(cache, view, data)?;
    if let Some(first) = model.errors.first() {
        let reason = untranslated(
            "Part rebuild failed. Nothing was saved. Check this step or try a different value.",
        );
        let part = view.open_data_by_id::<ModelingModule>(data);
        let part = part.map(|part| part.persistent);
        let says = super::part_edit::Names::of(view, data).says(&first.to_string());
        let says = match part {
            Some(part) => super::part_edit::named(part, first.step, &says),
            None => says,
        };
        return Err(Error::Design(format!("{reason} {} {says}", first.step)));
    }
    Ok(model)
}

pub(super) struct ExtrudeEdit {
    pub batch: bool,
    pub document: Uuid,
    pub step: Uuid,
    pub distance_mm: f64,
}

impl ExtrudeEdit {
    pub fn apply(
        &self,
        project: &mut Project,
        reg: &ModuleRegistry,
        view: &Arc<ProjectView>,
        cache: &ModelCache,
        preview: bool,
    ) -> Answer {
        let doc = document(view, self.document)?;
        let data = doc.primary();
        let part = view
            .open_data_by_id::<ModelingModule>(data)
            .ok_or_else(|| {
                problem(untranslated(
                    "Choose a Part. Inspect its steps for an editable Extrude.",
                ))
            })?
            .persistent;
        let step = part
            .steps()
            .iter()
            .find(|step| step.id == self.step)
            .ok_or_else(|| {
                problem(untranslated(
                    "Step not found. Inspect steps on this Part again.",
                ))
            })?;
        let old = extrusion::literal_depth(step).ok_or_else(|| {
            problem(untranslated("Inspect steps for an Extrude with editable_distance_mm. For a linked distance, preview its parameter instead."))
        })?;
        let depth = extrusion::new_depth(step, self.distance_mm).ok_or_else(|| {
            problem(untranslated(
                "Choose a different positive distance in millimeters.",
            ))
        })?;
        // The batch compares stable errors across the entire dependency
        // graph at delivery. The standalone edit still requires a clean Part.
        let build = if self.batch { inspect::build } else { rebuilt };
        let original = build(cache, view, data)?;
        let before = solid_volume(&original, self.batch);
        let edit = ModelingTransaction::Edit {
            step_id: self.step,
            change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                depth,
            })),
        };
        let mut changes = ChangeBuilder::from(view.as_ref());
        changes.push(Change::new_transaction::<ModelingModule>(data, edit));
        project
            .apply_changes_in(changes, data, reg)
            .map_err(|_| Error::Failed)?;
        let updated = Arc::new(project.create_view(reg).map_err(|_| Error::Failed)?);
        let model = build(cache, &updated, data)?;
        let after = solid_volume(&model, self.batch)?;
        let repair = self.batch && model.errors.len() < original.errors.len();
        let before = if repair { None } else { Some(before?) };
        let saved = updated
            .open_data_by_id::<ModelingModule>(data)
            .and_then(|part| part.persistent.steps().iter().find(|s| s.id == self.step))
            .and_then(extrusion::literal_depth);
        if saved != Some(depth)
            || (!repair && original.body_count() != model.body_count())
            // Allow for the measurement tolerance of both shapes (measure.cpp).
            || before.is_some_and(|volume| (after - volume).abs() <= 1e-8 * (volume + after))
        {
            return Err(problem(untranslated("The distance did not produce the expected solid change. Review the Part in Hinagata.")));
        }
        let diagnostics = if self.batch {
            Vec::new()
        } else {
            super::batch::dependents(cache, view, &updated)?.1
        };
        Ok(json!({
            "document": doc.id, "step": self.step, "name": super::text(&step.name), "preview": preview,
            "before": {"distance_mm": old.abs()}, "after": {"distance_mm": depth.abs()},
            "reversed": depth.is_sign_negative(), "geometry_before": inspect::geometry(&original),
            "geometry_after": inspect::geometry(&model), "diagnostics": diagnostics,
            "review": if preview {"change_extrude"} else {"history"}
        }))
    }
}

fn solid_volume(model: &BuiltModel, batch: bool) -> Result<f64, Error> {
    let bad = || {
        problem(untranslated("The Part needs valid solids and a clean rebuild. Inspect issues or try another distance."))
    };
    if model.body_count() == 0
        || (!batch && !model.warnings.is_empty())
        || model.shape.is_null()
        || !model.shape.is_valid()
    {
        return Err(bad());
    }
    model
        .shape
        .measures()
        .map(|m| m.volume)
        .filter(|v| v.is_finite() && *v > 0.)
        .ok_or_else(bad)
}

fn unused_path(view: &ProjectView, name: &str) -> Result<project::Path, Error> {
    let path = format!("/{name}").try_into().map_err(|_| Error::Invalid)?;
    if view.path_taken(&path) {
        return Err(problem(untranslated(
            "A document or folder has this name. Choose another name.",
        )));
    }
    Ok(path)
}

pub(super) fn create_document(
    project: &mut Project,
    reg: &ModuleRegistry,
    view: &ProjectView,
    name: &str,
    kind: DocumentKind,
    length: LengthUnit,
) -> Answer {
    let path = unused_path(view, name)?;
    let mut changes = ChangeBuilder::from(view);
    let workspace = match kind {
        DocumentKind::Part => Kind::of_workspace::<PartWorkspace>(),
        DocumentKind::Assembly => Kind::of_workspace::<AssemblyWorkspace>(),
        DocumentKind::Drawing => Kind::of_workspace::<DrawingWorkspace>(),
    };
    let (id, _) = workspace.create(view, &mut changes, path, length);
    project
        .apply_changes(changes, reg)
        .map_err(|_| Error::Failed)?;
    Ok(json!({"document":id}))
}

pub(super) fn create_box(
    project: &mut Project,
    reg: &ModuleRegistry,
    view: &ProjectView,
    cache: &ModelCache,
    name: &str,
    length: LengthUnit,
    size: [f64; 3],
) -> Answer {
    let path = unused_path(view, name)?;
    let mut changes = ChangeBuilder::from(view);
    let (id, data) = Kind::of_workspace::<PartWorkspace>().create(view, &mut changes, path, length);
    for tx in box_steps(id.uuid(), size) {
        changes.push(Change::new_transaction::<ModelingModule>(data, tx));
    }
    project
        .apply_changes(changes, reg)
        .map_err(|_| Error::Failed)?;
    let updated = Arc::new(project.create_view(reg).map_err(|_| Error::Failed)?);
    let model = rebuilt(cache, &updated, data)?;
    if model.body_count() != 1 || model.shape.volume() <= 0.0 {
        return Err(problem(untranslated(
            "No solid formed. Choose larger dimensions.",
        )));
    }
    Ok(json!({"document":id,"name":name,"geometry":inspect::geometry(&model),"review":"history"}))
}

/// Generate the full recipe from a new document id so validation can
/// reconstruct it without accepting arbitrary worker-supplied transactions.
pub fn box_steps(document: Uuid, [width, depth, height]: [f64; 3]) -> Vec<ModelingTransaction> {
    let sketch = Uuid::new_v5(&document, b"sketch");
    let extrude = Uuid::new_v5(&document, b"extrude");
    let x = Uuid::new_v5(&document, b"x");
    let y = Uuid::new_v5(&document, b"y");
    let create = |id, name: &str, operation, part_number| {
        ModelingTransaction::Create(Create {
            id,
            before: None,
            name: name.to_owned(),
            operation,
            part_number,
            joins_touching: true,
            folder: None,
        })
    };
    let formula = |step_id, input, name: &str| ModelingTransaction::SetExpression {
        step_id,
        input,
        expression: Some(Expression::new(name, Units::default())),
        settled: None,
    };
    let parameter = |name: &str, value: f64| {
        ModelingTransaction::SetParameter(Parameter {
            id: Uuid::new_v5(&document, name.as_bytes()),
            ..Parameter::new(
                name,
                format!(
                    "{value} {}",
                    modeling_module::expression::LengthUnit::Millimeter.suffix()
                ),
            )
        })
    };
    let extrusion = Extrude {
        sketch_id: sketch,
        extent: ExtrudeExtent::Blind { depth: height },
        picked_mode: Some(ExtrudeMode::NewBody),
        regions: RegionSelection::All,
        ..Extrude::default()
    };
    PersistentData::default().settled(vec![
        parameter("width", width),
        parameter("depth", depth),
        parameter("height", height),
        create(
            sketch,
            untranslated("Footprint"),
            ModelingOperation::Sketch(rectangle(sketch, width, depth, x, y)),
            None,
        ),
        formula(sketch, Input::Dimension(x), "width"),
        formula(sketch, Input::Dimension(y), "depth"),
        create(
            extrude,
            untranslated("Extrude"),
            ModelingOperation::Extrude(extrusion),
            Some(1),
        ),
        formula(extrude, Input::Number(Number::Depth), "height"),
    ])
}

fn rectangle(sketch_id: Uuid, width: f64, depth: f64, x: Uuid, y: Uuid) -> Sketch {
    let corners = [(0., 0.), (width, 0.), (width, depth), (0., depth)];
    let points = [0, 1, 2, 3].map(|i| Uuid::new_v5(&sketch_id, &[0, i]));
    let sides = [0, 1, 2, 3].map(|i| Uuid::new_v5(&sketch_id, &[1, i]));
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..Sketch::default()
    };
    for (i, (a, b)) in corners.into_iter().enumerate() {
        sketch.points.push((
            points[i],
            SketchPoint {
                pos: Point2D::new(a, b),
                fixed: i == 0,
            },
        ));
        let line = sides[i];
        sketch.entities.push((
            line,
            SketchEntity::Line {
                start: points[i],
                end: points[(i + 1) % 4],
            },
        ));
        let direction = if i % 2 == 0 {
            SketchConstraint::Horizontal { line }
        } else {
            SketchConstraint::Vertical { line }
        };
        sketch
            .constraints
            .push((Uuid::new_v5(&sides[i], b"direction"), direction));
    }
    for (id, b, value, axis) in [
        (x, points[1], width, DistanceAxis::Horizontal),
        (y, points[3], depth, DistanceAxis::Vertical),
    ] {
        sketch.constraints.push((
            id,
            SketchConstraint::Distance {
                a: points[0],
                b,
                value,
                axis,
            },
        ));
    }
    sketch
}
