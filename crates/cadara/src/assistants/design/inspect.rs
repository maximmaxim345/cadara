//! Project data in design terms, independent of the host's UI state.

use super::{
    comments, page, problem, text, Answer, AssemblyModule, DocumentView, DrawingModule, Error,
    ModelingModule, ProjectView,
};
use assembly_module::{
    assembly::{Assembly, InstanceTarget},
    build::BuiltAssembly,
};
use desktop_mcp::policy::Section;
use drawing_module::Shows;
use model_cache::ModelCache;
use modeling_module::{
    expression::{Parameter, Values},
    number::{Input, Number, Unit},
    operation::{sketch::SketchConstraint, ModelingOperation},
    persistent_data::{BuiltModel, PersistentData, Step},
};
use project::DataId;
use serde_json::{json, Value};
use std::sync::Arc;
use texts::untranslated;

pub(super) fn read(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    doc: &DocumentView<'_>,
    section: Section,
    offset: usize,
) -> Answer {
    let data = doc.primary();
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .map(|p| p.persistent);
    let assembly = view
        .open_data_by_id::<AssemblyModule>(data)
        .map(|a| a.persistent);
    let drawing = view
        .open_data_by_id::<DrawingModule>(data)
        .map(|d| d.persistent);
    match section {
        Section::Comments => return Ok(comments::read(doc, offset)),
        Section::Steps => {
            if let Some(part) = part {
                return Ok(page(
                    offset,
                    part.steps().iter().map(|step| feature(part, step)),
                ));
            }
        }
        Section::Parameters => {
            if let Some(table) = part
                .map(PersistentData::parameters)
                .or_else(|| assembly.map(Assembly::parameters))
            {
                let values = Values::new(table);
                return Ok(page(offset, table.iter().map(|p| parameter(p, &values))));
            }
        }
        Section::Items => {
            if let Some(assembly) = assembly {
                return Ok(assembly_items(view, assembly, offset));
            }
            if let Some(drawing) = drawing {
                return Ok(drawing_items(view, drawing, offset));
            }
        }
        Section::Geometry | Section::Image | Section::Issues
            if part.is_some() || assembly.is_some() =>
        {
            return model_section(cache, view, data, assembly.is_some(), section, offset);
        }
        _ => {}
    }
    Err(problem(untranslated("Section unavailable. Use steps on Parts, items on Assemblies or Drawings, and geometry on Parts or Assemblies.")))
}

fn assembly_items(view: &ProjectView, assembly: &Assembly, offset: usize) -> Value {
    let sources = view
        .documents()
        .map(|doc| (doc.primary(), doc))
        .collect::<std::collections::HashMap<_, _>>();
    let instances = assembly.instances().iter().map(|item| {
        let source = sources.get(&item.source);
        let name = match source {
            Some(doc) if item.name.is_empty() => text(&doc.name()),
            _ => text(&item.name),
        };
        json!({
            "placement": item.id, "name": name, "number": item.number,
            "grounded": item.grounded, "source_document": source.map(|doc| doc.id),
            "single_body": matches!(item.target, InstanceTarget::Body(_))
        })
    });
    let joints = assembly.joints().iter().map(|joint| {
        json!({
            "joint": joint.id, "name": text(&joint.name), "kind": joint.kind,
            "offset_mm": joint.offset, "angle_deg": joint.angle_deg
        })
    });
    page(offset, instances.chain(joints))
}

fn drawing_items(view: &ProjectView, drawing: &drawing_module::Drawing, offset: usize) -> Value {
    let sources = view
        .documents()
        .map(|doc| (doc.primary(), doc.id))
        .collect::<std::collections::HashMap<_, _>>();
    let rows = drawing.sheets().iter().flat_map(|sheet| {
        let summary = json!({
            "sheet": sheet.id, "name": text(&sheet.name), "paper_mm": sheet.size(),
            "scale": [sheet.scale.paper, sheet.scale.model],
            "dimensions": sheet.dimensions().len(), "notes": sheet.notes().len()
        });
        let views = sheet.views().iter().map(|item| match &item.shows {
            Shows::Model {
                source, direction, ..
            } => json!({
                "sheet": sheet.id, "view": item.id, "direction": direction,
                "source_document": sources.get(source)
            }),
            Shows::Side { of, side, .. } => json!({
                "sheet": sheet.id, "view": item.id, "side": side, "of": of
            }),
        });
        std::iter::once(summary).chain(views)
    });
    page(offset, rows)
}

fn model_section(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    data: DataId,
    is_assembly: bool,
    section: Section,
    offset: usize,
) -> Answer {
    let model = build(cache, view, data)?;
    let mut issues = model
        .errors
        .iter()
        .map(|e| json!({"step":e.step,"severity":"error","message":text(&e.to_string())}))
        .chain(
            model
                .warnings
                .iter()
                .map(|w| json!({"step":w.step,"severity":"warning","message":text(&w.message)})),
        )
        .collect::<Vec<_>>();
    if is_assembly {
        let result = cache
            .shown(view, data)
            .and_then(|s| s.output::<BuiltAssembly>())
            .ok_or(Error::Failed)?;
        assembly_issues(&result, &mut issues);
    }
    if section == Section::Image {
        if offset > 0 {
            return Ok(page(offset, std::iter::empty()));
        }
        if !model.errors.is_empty() || issues.iter().any(|issue| issue["severity"] == "error") {
            return Err(problem(untranslated(
                "The model is incomplete. Inspect issues before requesting an image.",
            )));
        }
        return image_of(&model);
    }
    Ok(if section == Section::Issues {
        page(offset, issues.into_iter())
    } else {
        let mut summary = geometry(&model);
        summary["issue_count"] = json!(issues.len());
        page(offset, std::iter::once(summary))
    })
}

pub(super) fn assembly_issues(result: &BuiltAssembly, issues: &mut Vec<Value>) {
    for (kind, ids) in [
        (
            "placement",
            result
                .instance_errors
                .iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>(),
        ),
        (
            "joint",
            result.joint_errors.iter().map(|(id, _)| id).collect(),
        ),
        (
            "link",
            result.link_errors.iter().map(|(id, _)| id).collect(),
        ),
        (
            "pattern",
            result.pattern_errors.iter().map(|(id, _)| id).collect(),
        ),
        (
            "input",
            result.input_errors.iter().map(|(id, _)| id).collect(),
        ),
    ] {
        issues.extend(
            ids.into_iter()
                .map(|id| json!({"severity":"error","kind":kind,"id":id})),
        );
    }
    if !result.failures.is_empty() {
        issues.push(json!({"severity":"error","kind":"sources","count":result.failures.len()}));
    }
}

pub(super) fn build(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    data: DataId,
) -> Result<Arc<BuiltModel>, Error> {
    cache.built(view, data).map_err(|_| {
        problem(untranslated(
            "Cannot build this document. Check its sources in the app.",
        ))
    })
}

pub(super) fn geometry(model: &BuiltModel) -> Value {
    let bounds = model.bounding_box().map(|(min, max)| {
        let size: [f64; 3] = std::array::from_fn(|i| max[i] - min[i]);
        json!({"min_mm":min,"max_mm":max,"size_mm":size})
    });
    let measures = bounds.as_ref().and_then(|_| model.shape.measures());
    json!({"bounds":bounds,"bodies":model.body_count(),"volume_mm3":measures.as_ref().map(|m|m.volume),
        "area_mm2":measures.as_ref().map(|m|m.area),"centroid_mm":measures.map(|m|m.center),
        "step_errors":model.errors.len(),"step_warnings":model.warnings.len()})
}

/// Draw only the committed geometry in this replica. A window screenshot would also
/// include unrelated tabs, drafts and private UI.
fn image_of(model: &BuiltModel) -> Answer {
    use image::ImageEncoder;
    use workspace_kit::ui::thumbnail;
    const WIDTH: u32 = 384;
    const HEIGHT: u32 = 288;
    let empty = || {
        problem(untranslated(
            "There are no visible surfaces. Inspect steps or items first.",
        ))
    };
    if model.shape.is_null() {
        return Err(empty());
    }
    let mesh = model
        .shape
        .mesh_mapped(modeling_module::VIEW_DEFLECTION)
        .map_err(|_| Error::Failed)?;
    if mesh.indices().is_empty() {
        return Err(empty());
    }
    let rgba = thumbnail::render(
        mesh.vertices(),
        mesh.indices(),
        |_| thumbnail::BASE,
        WIDTH,
        HEIGHT,
    );
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&rgba, WIDTH, HEIGHT, image::ExtendedColorType::Rgba8)
        .map_err(|_| Error::Failed)?;
    Ok(
        json!({"view":"isometric","width_px":WIDTH,"height_px":HEIGHT,"image_png":data_encoding::BASE64.encode(&png)}),
    )
}

pub(super) fn measurement(p: &Parameter, values: &Values<'_>) -> Option<(&'static str, f64)> {
    // Check scalars first. Length and angle fields also accept a scalar in document units.
    [
        (Unit::Factor, "scalar"),
        (Unit::Millimeter, "mm"),
        (Unit::Degree, "deg"),
    ]
    .into_iter()
    .find_map(|(unit, name)| {
        p.expression
            .evaluate_with(unit, values)
            .ok()
            .map(|value| (name, value))
    })
}

pub(super) fn parameter(p: &Parameter, values: &Values<'_>) -> Value {
    let measured = measurement(p, values);
    json!({"parameter":p.id,"name":text(&p.name),"expression":text(&p.expression.text),
        "unit":measured.map(|(unit,_)|unit),"value":measured.map(|(_,v)|v),
        "literal":modeling_module::expression::is_literal(&p.expression.text)})
}

fn feature(part: &PersistentData, step: &Step) -> Value {
    // Count every dimension, but build descriptions for only the first few.
    const MAX_FIELDS: usize = 12;
    let editable_distance_mm = super::extrusion::literal_depth(step).map(f64::abs);
    let (step, error) = part.resolved(step, &[]);
    let op = &step.operation;
    let field = |input: Input, value: f64| {
        let unit = match input.unit(op) {
            Unit::Millimeter => "mm",
            Unit::Degree => "deg",
            Unit::Count => "count",
            Unit::Turns => "turns",
            Unit::Percent => "percent",
            Unit::Factor => "factor",
        };
        json!({"label":input.label_in(op),"value":value,"unit":unit,
            "expression":step.formula(&input).map(|e|text(&e.text))})
    };
    let numbers = Number::of(op)
        .into_iter()
        .filter_map(|n| n.get(op).map(|v| (Input::Number(n), v)));
    let constraints = match op {
        ModelingOperation::Sketch(sketch) => sketch.constraints.as_slice(),
        _ => &[],
    };
    let dimensions = constraints.iter().filter_map(|(id, c)| {
        let value = match c {
            SketchConstraint::Distance { value, .. }
            | SketchConstraint::PointLineDistance { value, .. }
            | SketchConstraint::Radius { value, .. } => *value,
            SketchConstraint::Angle { radians, .. } => radians.to_degrees(),
            _ => return None,
        };
        Some((Input::Dimension(*id), value))
    });
    let mut inputs = numbers.chain(dimensions);
    let fields = inputs
        .by_ref()
        .take(MAX_FIELDS)
        .map(|(input, value)| {
            let mut item = field(input, value);
            if let Input::Dimension(id) = input {
                item["dimension"] = json!(id);
            }
            item
        })
        .collect::<Vec<_>>();
    let count = fields.len() + inputs.count();
    json!({
        "step": step.id, "name": text(&step.name), "kind": operation_name(op),
        "suppressed": step.suppressed, "input_error": error.is_some(),
        "dimensions": fields, "dimension_count": count, "editable_distance_mm": editable_distance_mm
    })
}

const fn operation_name(op: &ModelingOperation) -> &'static str {
    match op {
        ModelingOperation::Sketch(_) => untranslated("Sketch"),
        ModelingOperation::Extrude(_) => untranslated("Extrude"),
        ModelingOperation::Fillet(_) => untranslated("Fillet"),
        ModelingOperation::Chamfer(_) => untranslated("Chamfer"),
        ModelingOperation::Datum(_) => untranslated("Datum"),
        ModelingOperation::Hole(_) => untranslated("Hole"),
        ModelingOperation::Shell(_) => untranslated("Shell"),
        ModelingOperation::Revolve(_) => untranslated("Revolve"),
        ModelingOperation::Sweep(_) => untranslated("Sweep"),
        ModelingOperation::Loft(_) => untranslated("Loft"),
        ModelingOperation::Pattern(_) => untranslated("Pattern"),
        ModelingOperation::Move(_) => untranslated("Move"),
        ModelingOperation::ReferenceImage(_) => untranslated("ReferenceImage"),
        ModelingOperation::Import(_) => untranslated("Import"),
        ModelingOperation::Combine(_) => untranslated("Combine"),
        ModelingOperation::Coil(_) => untranslated("Coil"),
        ModelingOperation::Split(_) => untranslated("Split"),
        ModelingOperation::Gear(_) => untranslated("Gear"),
        ModelingOperation::Rib(_) => untranslated("Rib"),
        ModelingOperation::Draft(_) => untranslated("Draft"),
        ModelingOperation::DeleteFace(_) => untranslated("DeleteFace"),
        ModelingOperation::OffsetFace(_) => untranslated("OffsetFace"),
        ModelingOperation::MoveFace(_) => untranslated("MoveFace"),
        ModelingOperation::Thicken(_) => untranslated("Thicken"),
        ModelingOperation::Lid(_) => untranslated("Lid"),
        ModelingOperation::ContourFlange(_) => untranslated("ContourFlange"),
        ModelingOperation::Flange(_) => untranslated("Flange"),
        ModelingOperation::ConvertToSheet(_) => untranslated("ConvertToSheet"),
        ModelingOperation::Scale(_) => untranslated("Scale"),
        ModelingOperation::Thread(_) => untranslated("Thread"),
    }
}
