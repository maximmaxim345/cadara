use computegraph::node;
use modeling_module::operation::sketch::{
    compute_regions, projected_point_ids, ResolvedFrame, Sketch, SketchEntity,
};
use modeling_module::operation::sketch_freedom::SketchFreedom;
use modeling_module::operation::sketch_solve::{
    sketch_definition, sketch_freedom, SketchDefinition,
};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::profile::too_busy_for_regions;
use modeling_module::topo::name::CurveFragmentKey;
use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};
use uuid::Uuid;
use viewport::ProjectState;

use super::{
    inference::ModelSnaps, path_line::path_line, plane_pick, sketch_mode::tessellate_entity,
};
use model_mesh::mesh_cache::SharedModel;
use model_mesh::rich_mesh::RichMesh;

/// How far the arrows marking how free geometry moves reach from their point, in logical pixels.
pub const FREEDOM_MARK_REACH: f32 = 22.0;

/// The sketch being edited as the walk resolved it, empty outside sketch mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveSketchNode {
    pub data_uuid: project::DataId,
}

#[node(ActiveSketchNode)]
fn run(&self, project: &ProjectState, model: &SharedModel) -> Sketch {
    let Some(data_view) =
        project.open_data_by_id::<modeling_module::ModelingModule>(self.data_uuid)
    else {
        return Sketch::default();
    };
    let session = data_view.session_data();
    let Some(step) = session
        .active_sketch
        .and_then(|id| session.step(data_view.persistent().steps(), id))
    else {
        return Sketch::default();
    };
    let modeling_module::operation::ModelingOperation::Sketch(sketch) = &step.operation else {
        return Sketch::default();
    };
    resolved_sketch(&model.0, step, sketch)
}

/// Which curves the constraints of the sketch being edited hold or over define.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SketchDefinitionNode;

#[node(SketchDefinitionNode)]
fn run(&self, sketch: &Sketch) -> SketchDefinition {
    sketch_definition(sketch)
}

/// Overlay data for the sketch being edited, `None` outside sketch mode.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SketchDrawData {
    pub sketch: Option<ActiveSketchDraw>,
    /// World-space polylines of every sketch that is not being edited,
    /// so finished sketches stay visible in the 3D view, and of every 3D path.
    pub idle_curves: Vec<Vec<glam::Vec3>>,
    /// Sketch step and entity of each idle curve, a 3D path step twice.
    pub idle_curve_ids: Vec<(Uuid, Uuid)>,
    /// Whether each idle curve is a construction curve.
    pub idle_construction: Vec<bool>,
    /// Shaded regions of the idle sketches, drawn while hovered or picked.
    pub idle_regions: Vec<(Uuid, RegionMesh)>,
    /// World position of every idle sketch point, by sketch step and point.
    pub idle_points: Vec<(Uuid, Uuid, glam::Vec3)>,
    /// The idle sketch points no curve shows, by sketch step and point.
    pub idle_lone: Vec<(Uuid, Uuid)>,
    /// Corner quads of visible datum planes.
    pub datum_planes: Vec<[glam::Vec3; 4]>,
    /// Both ends of every visible datum axis, by its step.
    pub datum_axes: Vec<(Uuid, [glam::Vec3; 2])>,
    /// The visible datum points, by their step.
    pub datum_points: Vec<(Uuid, glam::Vec3)>,
    /// Sketches whose curves cross too often to show their regions.
    pub regions_hidden: Vec<Uuid>,
    /// The step whose dialog is open. A 3D path draws through the model meanwhile.
    pub drafted: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveSketchDraw {
    pub step_id: uuid::Uuid,
    /// Resolved world frame the sketch lives on.
    pub frame: ResolvedFrame,
    /// Cloned sketch data for render-time tessellation.
    pub sketch: Sketch,
    /// Shaded triangles per enclosed region, `None` while its curves cross too often to show them.
    pub region_meshes: Option<Vec<RegionMesh>>,
    /// How long the regions took to build, which a count drag reads to stay responsive.
    pub region_time: web_time::Duration,
    /// Which curves the constraints hold, for their colors.
    pub definition: SketchDefinition,
    /// How the free points move, worked out once per sketch on the first [`ActiveSketchDraw::freedom`].
    freedom: Arc<OnceLock<SketchFreedom>>,
    /// Projected entities and their points.
    pub projected: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegionMesh {
    pub vertices: Vec<glam::Vec3>,
    pub indices: Vec<u32>,
    pub boundary: Vec<CurveFragmentKey>,
}

/// The sketch draw data shared by reference count, so each frame shares it instead of copying it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedSketchNode;

#[node(SharedSketchNode)]
fn run(&self, sketch: &SketchDrawData) -> Arc<SketchDrawData> {
    Arc::new(sketch.clone())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SketchOverlayNode {
    pub data_uuid: project::DataId,
}

#[node(SketchOverlayNode)]
fn run(
    &self,
    project: &ProjectState,
    model: &SharedModel,
    mesh: &std::sync::Arc<RichMesh>,
    definition: &SketchDefinition,
) -> SketchDrawData {
    let Some(data_view) =
        project.open_data_by_id::<modeling_module::ModelingModule>(self.data_uuid)
    else {
        return SketchDrawData::default();
    };
    let session = data_view.session_data();
    let active_id = session.active_sketch;
    let persistent = data_view.persistent();
    let hidden = session.hidden_steps(persistent.steps());
    let drafted = session.draft.as_ref().map(|d| d.item.id);

    // Finished sketches stay visible as world-space curves, unless the
    // user hid them from the tree.
    let mut idle_curves: Vec<Vec<glam::Vec3>> = Vec::new();
    let mut idle_curve_ids: Vec<(Uuid, Uuid)> = Vec::new();
    let mut idle_construction: Vec<bool> = Vec::new();
    let mut idle_regions: Vec<(Uuid, RegionMesh)> = Vec::new();
    let mut idle_points: Vec<(Uuid, Uuid, glam::Vec3)> = Vec::new();
    let mut idle_lone: Vec<(Uuid, Uuid)> = Vec::new();
    let mut regions_hidden: Vec<Uuid> = Vec::new();
    for step in persistent.steps() {
        if [active_id, drafted].contains(&Some(step.id)) || hidden.contains(&step.id) {
            continue;
        }
        let modeling_module::operation::ModelingOperation::Sketch(sk) = &step.operation else {
            continue;
        };
        let sk = &resolved_sketch(&model.0, step, sk);
        let Some(frame) = model.0.sketch_frames.iter().find(|(id, _)| *id == step.id) else {
            continue;
        };
        match region_meshes(step.id, sk, &frame.1) {
            Some(meshes) => idle_regions.extend(meshes.into_iter().map(|mesh| (step.id, mesh))),
            None => regions_hidden.push(step.id),
        }
        for (point_id, point) in &sk.points {
            idle_points.push((step.id, *point_id, lifted(&frame.1, point.pos)));
        }
        idle_lone.extend(sk.lone_points().into_iter().map(|point| (step.id, point)));
        for (entity_id, _) in &sk.entities {
            if let Some(polyline) = tessellate_entity(sk, *entity_id, &[], &[]) {
                idle_curve_ids.push((step.id, *entity_id));
                idle_construction.push(sk.construction.contains(entity_id));
                idle_curves.push(polyline.iter().map(|p| lifted(&frame.1, *p)).collect());
            }
        }
    }
    for (id, line) in shown_paths(&model.0, &hidden, drafted) {
        idle_curves.push(line);
        idle_curve_ids.push((id, id));
        idle_construction.push(false);
    }
    let datums = shown_datums(mesh, |id| !hidden.contains(id));
    let datums_for_idle = datums.clone();
    let construction_for_idle = idle_construction.clone();
    let idle = move |idle_curves: Vec<Vec<glam::Vec3>>| SketchDrawData {
        sketch: None,
        idle_curves,
        idle_curve_ids,
        idle_construction: construction_for_idle,
        idle_regions,
        idle_points,
        idle_lone,
        regions_hidden,
        drafted,
        ..datums_for_idle
    };

    let Some(step_id) = active_id else {
        return idle(idle_curves);
    };
    let Some(step) = session.step(persistent.steps(), step_id) else {
        return idle(idle_curves);
    };
    let modeling_module::operation::ModelingOperation::Sketch(sketch) = &step.operation else {
        return idle(idle_curves);
    };
    // The walk resolved the sketch frame; a sketch it never reached (broken
    // plane reference) shows no overlay geometry.
    let Some(frame) = model
        .0
        .sketch_frames
        .iter()
        .find(|(id, _)| *id == step_id)
        .map(|(_, f)| f.clone())
    else {
        return idle(idle_curves);
    };
    let active = ActiveSketchDraw::new(step, frame, sketch, &model.0, definition);
    SketchDrawData {
        regions_hidden: active
            .region_meshes
            .is_none()
            .then_some(step_id)
            .into_iter()
            .collect(),
        sketch: Some(active),
        idle_curves,
        idle_construction,
        drafted,
        ..datums
    }
}

/// The datums whose step is `shown`, without any sketch.
fn shown_datums(mesh: &RichMesh, shown: impl Fn(&Uuid) -> bool) -> SketchDrawData {
    SketchDrawData {
        datum_planes: plane_pick::datum_quads(mesh)
            .into_iter()
            .filter(|(id, _)| shown(id))
            .map(|(_, quad)| quad)
            .collect(),
        datum_axes: plane_pick::datum_axes(mesh)
            .into_iter()
            .filter(|(id, _)| shown(id))
            .collect(),
        datum_points: plane_pick::datum_points(mesh)
            .filter(|(id, _)| shown(id))
            .collect(),
        ..SketchDrawData::default()
    }
}

/// The 3D paths not in `hidden`, and the one being edited also when it is hidden.
fn shown_paths<'a>(
    model: &'a BuiltModel,
    hidden: &'a BTreeSet<Uuid>,
    drafted: Option<Uuid>,
) -> impl Iterator<Item = (Uuid, Vec<glam::Vec3>)> + 'a {
    (model.paths.iter())
        .filter(move |(id, _)| !hidden.contains(id) || drafted == Some(*id))
        .map(|(id, path)| (*id, path_line(path)))
}

impl ActiveSketchDraw {
    fn new(
        step: &modeling_module::persistent_data::Step,
        frame: ResolvedFrame,
        stored: &Sketch,
        model: &BuiltModel,
        definition: &SketchDefinition,
    ) -> Self {
        let step_id = step.id;
        let projected = stored
            .entities
            .iter()
            .filter(|(_, e)| matches!(e, SketchEntity::Projected { .. }))
            .flat_map(|(id, _)| std::iter::once(*id).chain(projected_point_ids(*id)))
            .collect();
        let sketch = resolved_sketch(model, step, stored);
        let started = web_time::Instant::now();
        let region_meshes = region_meshes(step_id, &sketch, &frame);
        Self {
            step_id,
            region_meshes,
            region_time: started.elapsed(),
            definition: definition.clone(),
            freedom: Arc::default(),
            frame,
            sketch,
            projected,
        }
    }

    /// Where the free points slide and which of them move together.
    #[must_use]
    pub fn freedom(&self) -> &SketchFreedom {
        self.freedom.get_or_init(|| sketch_freedom(&self.sketch))
    }

    /// This sketch with the projections of `model` resolved in it, drawn like projected geometry.
    #[must_use]
    pub fn with_model(&self, model: &ModelSnaps) -> std::borrow::Cow<'_, Self> {
        if model.0.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut out = self.clone();
        out.sketch = model.onto(&self.sketch);
        out.projected.extend(
            model
                .0
                .iter()
                .flat_map(|p| std::iter::once(p.id).chain(p.points.iter().map(|(id, _)| *id))),
        );
        std::borrow::Cow::Owned(out)
    }
}

#[allow(clippy::cast_possible_truncation)]
fn lifted(frame: &ResolvedFrame, p: modeling_module::operation::sketch::Point2D) -> glam::Vec3 {
    let point = frame.lift(p);
    glam::Vec3::new(point.x() as f32, point.y() as f32, point.z() as f32)
}

/// The stored sketch of `step` as the walk built it when the walk solves it.
pub(super) fn resolved_sketch(
    model: &BuiltModel,
    step: &modeling_module::persistent_data::Step,
    stored: &Sketch,
) -> Sketch {
    if !step.solves_in_walk() {
        return stored.clone();
    }
    model
        .sketches
        .iter()
        .find(|(id, _)| *id == step.id)
        .map_or_else(|| stored.clone(), |(_, walked)| walked.clone())
}

/// Shaded triangles of every enclosed region, none for a broken sketch, `None` for one [`too_busy_for_regions`].
fn region_meshes(step_id: Uuid, sketch: &Sketch, frame: &ResolvedFrame) -> Option<Vec<RegionMesh>> {
    if too_busy_for_regions(sketch) {
        return None;
    }
    let regions = compute_regions(step_id, sketch, frame).unwrap_or_default();
    let mut compound = occara::shape::Compound::builder();
    for region in &regions {
        compound.add(&occara::shape::Shape::from_face(&region.face));
    }
    let Ok(mapped) = compound.build().mesh_mapped(0.05) else {
        return Some(Vec::new());
    };
    let meshes = regions
        .into_iter()
        .zip(mapped.face_spans())
        .map(|(region, span)| {
            let indices = &mapped.indices()[span.start..span.start + span.count];
            // Each face's vertices form one block of the shared mesh.
            let first = indices.iter().copied().min().unwrap_or(0);
            let last = indices.iter().copied().max().map_or(first, |i| i + 1);
            RegionMesh {
                vertices: mapped.vertices()[first..last]
                    .iter()
                    .map(|p| glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32))
                    .collect(),
                indices: indices.iter().map(|i| (i - first) as u32).collect(),
                boundary: region.key.boundary,
            }
        })
        .collect();
    Some(meshes)
}
