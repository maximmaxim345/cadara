//! Present design data and measurements. Private topology keys stay on the host.
use super::{Datum, Diagnostic, GeometryKey, Inspection, Item, Kind, LookupError, Source};
use desktop_mcp::policy::{text, Error, GeometryQuery as Query, Tool};
use model_cache::ModelCache;
use model_io::measure::Quantity;
use modeling_module::body::BodyId;
use modeling_module::persistent_data::{BodyMaterial, BuiltModel, PersistentData};
use modeling_module::topo::name::{GeometryKey as Surface, SubshapeKind};
use modeling_module::ModelingModule;
use occara::shape::Stop;
use project::{DataId, DocumentId, ProjectView};
use serde_json::{json, Value};
use std::sync::Arc;
use texts::untranslated;

fn lookup(error: LookupError) -> Error {
    match error {
        LookupError::Stale => Error::Stale,
        LookupError::TooLarge => Error::TooLarge,
        LookupError::Ambiguous | LookupError::Unavailable | LookupError::UnsupportedAxis => {
            Error::Design(error.to_string())
        }
    }
}

fn surface(s: Surface) -> Value {
    match s {
        Surface::Plane { normal } => json!({"type":"plane","normal":normal}),
        Surface::Cylinder { axis, radius } => {
            json!({"type":"cylinder","axis":axis,"radius_mm":radius})
        }
        Surface::Cone { axis, half_angle } => {
            json!({"type":"cone","axis":axis,"half_angle_deg":half_angle.to_degrees()})
        }
        Surface::Sphere { radius } => json!({"type":"sphere","radius_mm":radius}),
        Surface::Torus { axis, major, minor } => {
            json!({"type":"torus","axis":axis,"major_radius_mm":major,"minor_radius_mm":minor})
        }
        Surface::OtherSurface => json!({"type":"other_surface"}),
        Surface::Line { direction } => json!({"type":"line","direction":direction}),
        Surface::Circle { axis, radius } => json!({"type":"circle","axis":axis,"radius_mm":radius}),
        Surface::OtherCurve => json!({"type":"other_curve"}),
        Surface::Point => json!({"type":"point"}),
        Surface::Unknown => json!({"type":"unknown"}),
    }
}

/// The material of a body, null for none on purpose. Nothing for a body that was never given one.
fn material(
    view: &ProjectView,
    part: &PersistentData,
    built: &BuiltModel,
    id: &BodyId,
) -> Option<Value> {
    let (given, inherited) = match part.body_material(built, id) {
        BodyMaterial::Own(given) => (given, false),
        BodyMaterial::Inherited { material, .. } => (material, true),
        BodyMaterial::None => return None,
    };
    let library = materials::library_in(view).and_then(|id| materials::library(view, id));
    Some(given.map_or(Value::Null, |given| {
        let name = library.and_then(|library| library.shown_name(given));
        json!({"id":given,"name":name.as_deref().map(text),"inherited":inherited})
    }))
}

fn describe(view: &ProjectView, model: &Inspection<'_>, key: &GeometryKey) -> Result<Value, Error> {
    let frame = model.placement();
    Ok(match key.item() {
        Item::Body(id, mark) => {
            // The inspected occurrence can have overrides or show just one body of its Part.
            let built = model.model();
            let part = view
                .open_data_by_id::<ModelingModule>(key.source())
                .ok_or(Error::Stale)?;
            let body = built
                .bodies
                .iter()
                .find(|b| b.id == *id)
                .ok_or(Error::Stale)?;
            // Bound imported labels before default_name would clone the entire string.
            let name = part
                .persistent
                .body_name_in(built, id)
                .or(body.label.as_deref())
                .map_or_else(|| body.default_name(), text);
            let mut item = json!({"step":id.step,"name":name,"split_piece":mark.is_some()});
            if let Some((_, saved)) = part.persistent.flat_pattern_in(built, id) {
                item["flat_pattern"] = json!({"k_factor":saved.bend.k_factor(),
                    "base":if saved.base.is_some() { "face" } else { "largest" }});
            }
            if let Some(own) = material(view, part.persistent, built, id) {
                item["material"] = own;
            }
            item
        }
        Item::Subshape { reference, body } => {
            let f = reference.fingerprint.transformed(frame);
            let mut item = json!({"step":reference.name.step,"body_step":body.as_ref().map(|b|b.step),
                "centroid_mm":f.centroid,"geometry":surface(f.geometry),"neighbor_count":reference.adjacency.len()});
            match reference.name.kind {
                SubshapeKind::Face => item["area_mm2"] = json!(f.size),
                SubshapeKind::Edge => item["length_mm"] = json!(f.size),
                SubshapeKind::Vertex => item["point_mm"] = json!(f.centroid),
            }
            item
        }
        Item::Datum(id, datum) => match datum {
            Datum::Point(point) => {
                json!({"step":id,"type":"point","point_mm":(frame * point).coords.as_slice()})
            }
            Datum::Plane(plane) => {
                let p = plane.moved(frame);
                json!({"step":id,"type":"plane","origin_mm":p.origin.coords.as_slice(),"normal":p.normal.as_slice(),"x_axis":p.x_axis.as_slice(),"y_axis":p.y_axis.as_slice()})
            }
            Datum::Axis(line) => {
                json!({"step":id,"type":"axis","origin_mm":(frame * line.origin).coords.as_slice(),"direction":(frame * line.direction).as_slice()})
            }
        },
        Item::Region(region) => {
            json!({"sketch":region.key.sketch,"probe_sketch_mm":[region.probe.x,region.probe.y],"holes":region.holes.len()})
        }
        Item::Lost(lost) => json!({"step":lost.step,"suppressed":lost.suppressed}),
    })
}

fn quantity(q: Quantity) -> Value {
    match q {
        Quantity::Distance(x) => json!({"distance_mm":x}),
        Quantity::Components(x) => json!({"components_mm":x}),
        Quantity::PlaneDistance(x) => json!({"plane_distance_mm":x}),
        Quantity::AxisDistance(x) => json!({"axis_distance_mm":x}),
        Quantity::Angle(x) => json!({"angle_deg":x}),
        Quantity::Length(x) => json!({"length_mm":x}),
        Quantity::Area(x) => json!({"area_mm2":x}),
        Quantity::Radius(x) => json!({"radius_mm":x}),
        Quantity::Diameter(x) => json!({"diameter_mm":x}),
        Quantity::Position(x) => json!({"position_mm":x}),
        Quantity::Volume(x) => json!({"volume_mm3":x}),
        Quantity::SurfaceArea(x) => json!({"surface_area_mm2":x}),
        Quantity::CenterOfMass(x) => json!({"center_of_mass_mm":x}),
    }
}

fn diagnostic(names: &design_tools::part_edit::Names, d: Diagnostic<'_>) -> Value {
    let says = |message: &str| names.says(message);
    match d {
        Diagnostic::Error(e) => {
            json!({"step":e.step,"severity":"error","message":says(&e.to_string())})
        }
        Diagnostic::Warning(w) => {
            json!({"step":w.step,"severity":"warning","message":says(&w.message)})
        }
        Diagnostic::Note(n) => json!({"step":n.step,"severity":"note","message":says(&n.message)}),
    }
}

/// Which step or sketch reads which.
fn dependencies(model: &Inspection<'_>, offset: usize) -> Value {
    let (edges, next) = model.dependencies(offset);
    let items = edges
        .into_iter()
        .map(|(consumer, input)| json!({"consumer":consumer,"input":input}))
        .collect::<Vec<_>>();
    json!({"items":items,"next_offset":next})
}

/// The steps that build on `step`.
fn dependents(model: &Inspection<'_>, step: uuid::Uuid, offset: usize) -> Result<Value, Error> {
    let (rows, next) = model.dependents(step, offset).map_err(lookup)?;
    let items = rows
        .into_iter()
        .map(|(step, name, direct)| json!({"step":step,"name":text(name),"direct":direct}))
        .collect::<Vec<_>>();
    Ok(json!({"items":items,"next_offset":next}))
}

const fn unweighed(reason: &materials::Unweighed) -> &'static str {
    match reason {
        materials::Unweighed::NoMaterial(_) => "no_material",
        materials::Unweighed::NoDensity(_) => "no_density",
        materials::Unweighed::Unowned => "no_solid",
    }
}

/// The path of a pick, for a call that reads `data`, the part inside a document when `inline`.
///
/// A part has coordinates of its own, so its picks measure among themselves only.
fn placed(key: &GeometryKey, data: DataId, inline: bool) -> Result<Vec<uuid::Uuid>, Error> {
    let path = key.path().collect::<Vec<_>>();
    if (path.is_empty() && key.source() != data) || (inline && !path.is_empty()) {
        return Err(Error::Design(untranslated("A pick is of another part than this call reads. Pass the inline_part both picks were read with, or pick both on placements in the assembly.").into()));
    }
    Ok(path)
}

/// Answer a geometry query and return the keys for any new picks.
///
/// # Errors
/// The request is invalid or its inputs cannot be resolved in this snapshot.
pub fn read(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    tool: &Tool,
    inputs: &[GeometryKey],
) -> Result<(Value, Vec<GeometryKey>), Error> {
    let Tool::Geometry {
        document,
        inline_part,
        path,
        query,
        offset,
        sketch,
        step,
        filter,
        second,
        ..
    } = tool
    else {
        return Err(Error::Invalid);
    };
    let root = DocumentId::from_uuid(*document);
    let data = super::super::edited(view, *document, *inline_part)?;
    let open = |ids: &[uuid::Uuid]| {
        let source = if ids.is_empty() {
            Source::Definition(data)
        } else {
            Source::Occurrence(ids)
        };
        Inspection::open(view, cache, root, source).map_err(lookup)
    };
    let from_pick = |key: &GeometryKey| open(&placed(key, data, inline_part.is_some())?);
    let plain = |value| Ok((value, Vec::new()));
    match query {
        Query::Measure => {
            let first = inputs.first().ok_or(Error::Stale)?;
            let model = from_pick(first)?;
            let other = inputs.get(1).map(from_pick).transpose()?;
            if second.is_some() != other.is_some() {
                return Err(Error::Stale);
            }
            let m = model
                .measure(first, other.as_ref().zip(inputs.get(1)), &Stop::default())
                .map_err(lookup)?;
            if m.failed || m.quantities.is_empty() {
                return Err(Error::Design(untranslated("These picks could not be measured. Inspect their geometry and choose another pair.").into()));
            }
            return plain(
                json!({"quantities":m.quantities.into_iter().map(quantity).collect::<Vec<_>>(),"closest_points_mm":m.line}),
            );
        }
        Query::Properties => {
            let [key] = inputs else {
                return Err(Error::Stale);
            };
            let p = from_pick(key)?.properties(key).map_err(lookup)?;
            let mut value = json!({"area_mm2":p.body.area});
            if let Some((volume, center)) = p.body.solid {
                value["volume_mm3"] = json!(volume);
                value["centroid_mm"] = json!(center);
            } else {
                value["volume_unavailable"] = json!("not_closed");
            }
            match p.mass_g {
                Ok(mass) => value["mass_g"] = json!(mass),
                Err(reason) => value["mass_unavailable"] = json!(unweighed(&reason)),
            }
            return plain(value);
        }
        _ => {}
    }
    let model = open(path)?;
    let kind = match query {
        Query::Dependencies => return plain(dependencies(&model, *offset)),
        Query::Dependents => {
            return plain(dependents(&model, step.ok_or(Error::Invalid)?, *offset)?);
        }
        Query::Diagnostics => {
            let (issues, next) = model.diagnostics(*offset);
            let names = model.names();
            return plain(
                json!({"items":issues.into_iter().map(|issue| diagnostic(&names, issue)).collect::<Vec<_>>(),"next_offset":next}),
            );
        }
        Query::Bodies => Kind::Body,
        Query::Faces => Kind::Topology(SubshapeKind::Face),
        Query::Edges => Kind::Topology(SubshapeKind::Edge),
        Query::Vertices => Kind::Topology(SubshapeKind::Vertex),
        Query::Datums => Kind::Datum,
        Query::Regions => Kind::Region(sketch.ok_or(Error::Invalid)?),
        Query::Lost => Kind::Lost,
        Query::Properties | Query::Measure => return Err(Error::Invalid),
    };
    let every = design_tools::commands::GeometryFilter::default();
    let (keys, next) = model
        .page_of(kind, filter.as_deref().unwrap_or(&every), *offset)
        .map_err(lookup)?;
    let items = keys
        .iter()
        .map(|key| describe(view, &model, key))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((json!({"items":items,"next_offset":next}), keys))
}
