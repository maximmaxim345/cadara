//! Rebuild a proposed Part before the window can accept it.

use super::{
    document, extrusion, inspect, problem, Answer, Error, ModelingModule, ModuleRegistry, Project,
    ProjectView,
};
use model_cache::ModelCache;
use modeling_module::{
    expression::{is_literal, Expression, Parameter, Units, Values},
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
};
use project::{Change, ChangeBuilder, DataId};
use serde_json::json;
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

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
        let value = if unit == "scalar" {
            self.value.to_string()
        } else {
            format!("{} {unit}", self.value)
        };
        let mut new = old.clone();
        new.expression = Expression::new(value, old.expression.units);
        let before = inspect::parameter(old, &values);
        let original = inspect::build(cache, view, data)?;
        let mut changes = ChangeBuilder::from(view.as_ref());
        for tx in part.settled(vec![ModelingTransaction::SetParameter(new)]) {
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
        Ok(
            json!({"document":doc.id,"preview":preview,"before":before,"after":inspect::parameter(actual,&values),
            "geometry_before":inspect::geometry(&original),"geometry_after":inspect::geometry(&model),
            "review":if preview {"change_parameter"} else {"history"}}),
        )
    }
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
        return Err(Error::Design(format!("{reason} {}", first.step)));
    }
    Ok(model)
}

pub(super) struct ExtrudeEdit {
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
        let original = rebuilt(cache, view, data)?;
        let before = solid_volume(&original)?;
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
        let model = rebuilt(cache, &updated, data)?;
        let after = solid_volume(&model)?;
        let saved = updated
            .open_data_by_id::<ModelingModule>(data)
            .and_then(|part| part.persistent.steps().iter().find(|s| s.id == self.step))
            .and_then(extrusion::literal_depth);
        if saved != Some(depth)
            || original.body_count() != model.body_count()
            // Allow for the measurement tolerance of both shapes (measure.cpp).
            || (after - before).abs() <= 1e-8 * (before + after)
        {
            return Err(problem(untranslated("The distance did not produce the expected solid change. Review the Part in CADara.")));
        }
        Ok(json!({
            "document": doc.id, "step": self.step, "name": super::text(&step.name), "preview": preview,
            "before": {"distance_mm": old.abs()}, "after": {"distance_mm": depth.abs()},
            "reversed": depth.is_sign_negative(), "geometry_before": inspect::geometry(&original),
            "geometry_after": inspect::geometry(&model),
            "review": if preview {"change_extrude"} else {"history"}
        }))
    }
}

fn solid_volume(model: &BuiltModel) -> Result<f64, Error> {
    let bad = || {
        problem(untranslated("The Part needs valid solids and a clean rebuild. Inspect issues or try another distance."))
    };
    if model.body_count() == 0
        || !model.warnings.is_empty()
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

pub(super) fn create_box(
    project: &mut Project,
    reg: &ModuleRegistry,
    view: &ProjectView,
    cache: &ModelCache,
    name: &str,
    size: [f64; 3],
) -> Answer {
    let path = format!("/{name}").try_into().map_err(|_| Error::Invalid)?;
    if view.path_taken(&path) {
        return Err(problem(untranslated(
            "A document or folder has this name. Choose another name.",
        )));
    }
    let mut changes = ChangeBuilder::from(view);
    let doc = view.create_document::<ModelingModule>(&mut changes, path);
    let (id, data) = (doc.id, doc.primary);
    for tx in PersistentData::default().settled(box_steps(size)) {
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

fn box_steps([width, depth, height]: [f64; 3]) -> Vec<ModelingTransaction> {
    let sketch = Uuid::new_v4();
    let extrude = Uuid::new_v4();
    let x = Uuid::new_v4();
    let y = Uuid::new_v4();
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
        ModelingTransaction::SetParameter(Parameter::new(
            name,
            format!(
                "{value} {}",
                modeling_module::expression::LengthUnit::Millimeter.suffix()
            ),
        ))
    };
    let extrusion = Extrude {
        sketch_id: sketch,
        extent: ExtrudeExtent::Blind { depth: height },
        picked_mode: Some(ExtrudeMode::NewBody),
        regions: RegionSelection::All,
        ..Extrude::default()
    };
    vec![
        parameter("width", width),
        parameter("depth", depth),
        parameter("height", height),
        create(
            sketch,
            untranslated("Footprint"),
            ModelingOperation::Sketch(rectangle(width, depth, x, y)),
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
    ]
}

fn rectangle(width: f64, depth: f64, x: Uuid, y: Uuid) -> Sketch {
    let corners = [(0., 0.), (width, 0.), (width, depth), (0., depth)];
    let points = corners.map(|_| Uuid::new_v4());
    let sides = corners.map(|_| Uuid::new_v4());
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
        sketch.constraints.push((Uuid::new_v4(), direction));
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
