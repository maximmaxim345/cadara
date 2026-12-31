//! Project data in design terms, independent of the host's UI state.

use super::{
    assembly_edit::Failures, comments, page, problem, text, Answer, AssemblyModule, DrawingModule,
    Error, ModelingModule, ProjectView,
};
use assembly_module::{
    assembly::{Assembly, InstanceTarget},
    build::BuiltAssembly,
};
use design_tools::dependencies::assembly_issues;
pub(super) use design_tools::dependencies::geometry;
use desktop_mcp::policy::{render::Render, Section, Tool, PAGE_SIZE};
use drawing_module::Shows;
use image::{
    codecs::png::{CompressionType, FilterType, PngEncoder},
    ImageEncoder,
};
use materials::{built_in, Material, BUILT_IN};
use model_cache::ModelCache;
use modeling_module::{
    expression::{Parameter, Values},
    number::{Input, Number, Unit},
    operation::{extrude::RegionSelection, sketch::SketchConstraint, ModelingOperation},
    persistent_data::{BuiltModel, PersistentData, Step},
};
use project::DataId;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;
use workspace_kit::ui::thumbnail;

pub(super) fn read(cache: &ModelCache, view: &Arc<ProjectView>, tool: &Tool) -> Answer {
    let (id, inline_part, section, offset, render) = match tool {
        Tool::Render(request) => (
            request.document,
            request.inline_part,
            Section::Image,
            0,
            Some(request.as_ref()),
        ),
        Tool::Inspect {
            document,
            inline_part,
            section,
            offset,
        } => (*document, *inline_part, *section, *offset, None),
        _ => return Err(Error::Invalid),
    };
    let doc = &super::document(view, id)?;
    let data = super::edited(view, id, inline_part)?;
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
                let around = model_cache::outer_parameters(view, data);
                return Ok(page(
                    offset,
                    part.steps().iter().map(|step| feature(part, &around, step)),
                ));
            }
        }
        Section::Parameters => {
            if let Some(part) = part {
                let mut rows =
                    part_parameters(part, &model_cache::outer_parameters(view, data), offset);
                rows["shown_units"] = super::part_edit::units_report(part.units());
                return Ok(rows);
            }
            if let Some(table) = assembly.map(Assembly::parameters) {
                let values = Values::new(table);
                return Ok(page(offset, table.iter().map(|p| parameter(p, &values))));
            }
        }
        Section::Materials if part.is_some() => return Ok(materials(view, offset)),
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
            return model_section(cache, view, data, assembly, section, offset, render);
        }
        _ => {}
    }
    Err(problem(untranslated("Section unavailable. Use steps on Parts, items on Assemblies or Drawings, and geometry on Parts or Assemblies.")))
}

/// The parameters of a part, then the ones of the assembly around it that its formulas read too.
fn part_parameters(part: &PersistentData, around: &[Parameter], offset: usize) -> Value {
    let own = part.parameters();
    let scope = own.scoped(around);
    let values = Values::new(&scope);
    let outside = Values::new(around);
    let around = around.iter().map(|p| {
        let mut row = parameter(p, &outside);
        row["of_assembly"] = json!(true);
        if own.iter().any(|own| own.name == p.name) {
            // A formula of the part that reads this name reads the part's own.
            row["hidden_by_part"] = json!(true);
        }
        row
    });
    page(
        offset,
        own.iter().map(|p| parameter(p, &values)).chain(around),
    )
}

/// The materials a body can be given, which every Part of the project shares, then the built in
/// ones the project does not use.
fn materials(view: &ProjectView, offset: usize) -> Value {
    let library = materials::library_in(view).and_then(|id| materials::library(view, id));
    let library = library.cloned().unwrap_or_default();
    let mut used: BTreeMap<Uuid, BTreeSet<_>> = BTreeMap::new();
    for part in view.open_data_by_type::<ModelingModule>() {
        for material in part.persistent.body_materials().iter().filter_map(|m| m.1) {
            used.entry(material)
                .or_default()
                .insert(view.owner_of(part.id));
        }
    }
    let row = |material: &Material, name: &str| {
        let mut row = super::part_edit::material_values(&material.look, material.valid_density());
        row["material"] = json!(material.id);
        row["name"] = json!(text(name));
        if built_in(material.id).is_some_and(|built_in| built_in.draws_opaque_for_now) {
            row["draws_opaque"] = true.into();
        }
        row
    };
    let held = library.listed().map(|material| {
        let name = library.shown_name(material.id);
        let mut row = row(material, name.as_deref().unwrap_or_default());
        row["in_project"] = true.into();
        row["used_in_documents"] = used.get(&material.id).map_or(0, BTreeSet::len).into();
        row
    });
    let is_held = |id| library.listed().any(|material| material.id == id);
    let others = BUILT_IN.iter().filter(|built_in| !is_held(built_in.id));
    let others = others.map(|built_in| {
        let mut row = row(&built_in.material(), built_in.name);
        row["in_project"] = false.into();
        row
    });
    page(offset, held.chain(others))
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
            "dimensions": sheet.dimensions().len(), "notes": sheet.notes().len(),
            "parts_lists": sheet.parts_tables().len()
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
            Shows::Section { of, letter, .. } => json!({
                "sheet": sheet.id, "view": item.id, "section": text(letter), "of": of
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
    assembly: Option<&Assembly>,
    section: Section,
    offset: usize,
    render: Option<&Render>,
) -> Answer {
    if section == Section::Image && offset == 0 {
        return model_image(cache, view, data, assembly, render);
    }
    let model = build(cache, view, data)?;
    if section == Section::Image {
        return Ok(page(offset, std::iter::empty()));
    }
    let mut issues = model
        .errors
        .iter()
        .map(|e| json!({"step":e.step,"severity":"error","message":e.to_string()}))
        .chain(
            model
                .warnings
                .iter()
                .map(|w| json!({"step":w.step,"severity":"warning","message":w.message})),
        )
        .collect::<Vec<_>>();
    let own = issues.len();
    if let Some(assembly) = assembly {
        let result = cache
            .shown(view, data)
            .and_then(|s| s.output::<BuiltAssembly>())
            .ok_or(Error::Failed)?;
        let failures = Failures::collect(cache, view, assembly, &result)?;
        issues.extend(assembly_issues(&result, &failures));
        // Only inspection needs a summary. Batch validation compares each source failure.
        if !result.failures.is_empty() {
            issues.push(json!({"severity":"error","kind":"sources","count":result.failures.len()}));
        }
    }
    Ok(if section == Section::Issues {
        // Quoting reads every name of the model, so only the shown rows get it.
        let shown = offset.min(own)..own.min(offset.saturating_add(PAGE_SIZE));
        if !shown.is_empty() {
            let names = design_tools::part_edit::Names::of(view, data);
            for issue in &mut issues[shown] {
                let says = issue["message"].as_str().map(|message| names.says(message));
                issue["message"] = json!(says);
            }
        }
        page(offset, issues.into_iter())
    } else {
        let mut summary = geometry(&model);
        summary["issue_count"] = json!(issues.len());
        page(offset, std::iter::once(summary))
    })
}

fn model_image(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    data: DataId,
    assembly: Option<&Assembly>,
    request: Option<&Render>,
) -> Answer {
    let complete = design_tools::inspection::complete(cache, view, data);
    let model = complete.or_else(|why| {
        if why != design_tools::PlanError::Failed {
            return Err(why.into());
        }
        // A photo to model from lies in the Part before its first body.
        let photos = build(cache, view, data)?;
        let alone = photos.errors.is_empty() && !photos.images.is_empty();
        let shown = alone && photos.occurrences.is_empty() && request.is_some();
        shown.then_some(photos).ok_or_else(|| {
            problem(untranslated(
                "The model is incomplete. Inspect issues before requesting an image.",
            ))
        })
    })?;
    let Some(request) = request else {
        let solids = thumbnail::bases(materials::of_solids(&**view, data, &model));
        return image_of(&model, &solids);
    };
    // Apply the saved view once at the root. Paths and visibility
    // inside each moved subassembly still come from the same model.
    let apart;
    let placements = if let Some(id) = request.explosion {
        let assembly = assembly.ok_or_else(|| {
            problem(untranslated(
                "Choose an Assembly to render an exploded view.",
            ))
        })?;
        let saved = assembly.explosion(id).ok_or(Error::Stale)?;
        super::assembly_edit::validate_explosion(saved, &model)?;
        (apart, _) = super::assembly_edit::build(cache, view, data)?.apart(saved);
        &apart
    } else {
        &model.occurrences
    };
    let colors = thumbnail::bases(materials::of_bodies(&**view, data, &model));
    super::render::image(&model, placements, &colors, request, (view, data), cache)
}

pub(super) fn build(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    data: DataId,
) -> Result<Arc<BuiltModel>, Error> {
    design_tools::inspection::build(cache, view, data).map_err(Error::from)
}

/// Draw only the committed geometry in this replica. A window screenshot would also
/// include unrelated tabs, drafts and private UI.
fn image_of(model: &BuiltModel, solids: &[[f32; 3]]) -> Answer {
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
    let bases = thumbnail::triangle_bases(&model.shape, &mesh, solids);
    let rgba = thumbnail::render(
        mesh.vertices(),
        mesh.indices(),
        |triangle| bases.get(triangle).copied().unwrap_or(thumbnail::BASE),
        WIDTH,
        HEIGHT,
    );
    Ok(
        json!({"view":"isometric","width_px":WIDTH,"height_px":HEIGHT,"image_png":png(&rgba, WIDTH, HEIGHT)?}),
    )
}

pub(super) fn png(rgba: &[u8], width: u32, height: u32) -> Result<String, Error> {
    png_as(CompressionType::Fast, rgba, width, height)
}

pub(super) fn png_as(
    compression: CompressionType,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<String, Error> {
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, compression, FilterType::Adaptive)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|_| Error::Failed)?;
    Ok(data_encoding::BASE64.encode(&png))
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

fn feature(part: &PersistentData, around: &[Parameter], step: &Step) -> Value {
    // Count every dimension, but build descriptions for only the first few.
    const MAX_FIELDS: usize = 12;
    let editable_distance_mm = super::extrusion::literal_depth(step).map(f64::abs);
    let (step, error) = part.resolved(step, around);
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
            match (input, op) {
                (Input::Dimension(id), ModelingOperation::Sketch(sketch)) => {
                    // The solver holds a radius where the editable field shows a diameter.
                    // Steps list inputs. The sketch read measures driven dimensions on the build.
                    let diameter = sketch.shows_diameter(id);
                    item["dimension"] = json!(id);
                    item["diameter"] = json!(diameter);
                    item["driven"] = json!(sketch.is_driven(id));
                    if diameter {
                        item["value"] = json!(value * 2.);
                    }
                }
                (Input::Number(number), _) => {
                    if let Some((field, unit)) = super::part_edit::input_field(number) {
                        item["field"] = json!(field);
                        item["field_unit"] = json!(unit);
                    }
                }
                _ => {}
            }
            item
        })
        .collect::<Vec<_>>();
    let count = fields.len() + inputs.count();
    let mut row = json!({
        "step": step.id, "name": text(&step.name), "kind": operation_name(op),
        "folder": part.folder_of(step.id).map(|f| json!({"id":f.id,"name":text(&f.name)})),
        "suppressed": step.suppressed, "input_error": error.is_some(),
        "dimensions": fields, "dimension_count": count, "editable_distance_mm": editable_distance_mm
    });
    match op {
        ModelingOperation::Extrude(e) if e.faces.is_empty() => {
            row["profile"] = profile_inputs(e.sketch_id, &e.regions);
        }
        ModelingOperation::Revolve(r) => row["profile"] = profile_inputs(r.sketch_id, &r.regions),
        ModelingOperation::Sweep(sweep) => row["sweep"] = sweep_inputs(sweep),
        ModelingOperation::ReferenceImage(image) => {
            row["image"] = json!({"pixels":image.pixels,"flipped":image.flipped,
                "plane":super::sketch_edit::plane_report(&image.plane),
                "plane_offset_mm":image.plane.offset(),"height_mm":image.height()});
        }
        _ => {}
    }
    row
}

// Stored picks can follow a pattern or merge into one face. Report the
// input count, never present it as a count of the resulting solids.
fn profile_inputs(sketch: Uuid, regions: &RegionSelection) -> Value {
    match regions {
        RegionSelection::All => json!({"sketch":sketch, "regions":"all"}),
        RegionSelection::Regions(picks) => {
            json!({"sketch":sketch, "regions":"selected", "pick_count":picks.len()})
        }
    }
}

fn sweep_inputs(sweep: &modeling_module::operation::sweep::Sweep) -> Value {
    use design_tools::commands::part_edit::MAX_SOLID_INPUTS;
    use modeling_module::operation::{
        extrude::{ExtrudeMode, RegionSelection},
        sweep::SweepOrientation,
    };

    let mode = match sweep.mode {
        ExtrudeMode::Add => "add",
        ExtrudeMode::Subtract => "subtract",
        ExtrudeMode::NewBody => "new_body",
    };
    let profile = sweep.round.as_ref().map_or_else(
        || {
            json!({"kind":"sketch","sketch":sweep.profile_sketch,
            "all_regions":matches!(sweep.regions, RegionSelection::All),
            "parallel":sweep.orientation == SweepOrientation::Parallel,
            "guided":sweep.guide.is_some()})
        },
        |round| {
            let mut profile = json!({"kind":"round","diameter_mm":round.diameter});
            if let Some(wall) = round.wall {
                profile["wall_mm"] = json!(wall);
            }
            profile
        },
    );
    let mut value = json!({"mode":mode,"profile":profile,"partial":sweep.part.is_some()});
    // A mixed path overrides the original sketch chain. Never advertise
    // the unused sketch IDs to a client looking for the driving geometry.
    if sweep.along.is_empty() {
        let n = sweep.path.len().min(MAX_SOLID_INPUTS);
        value["path_sketch"] = json!(sweep.path_sketch);
        value["path"] = json!(&sweep.path[..n]);
        if sweep.path.len() > n {
            value["truncated"] = json!(true);
        }
    } else {
        value["mixed_path"] = json!(true);
    }
    value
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
