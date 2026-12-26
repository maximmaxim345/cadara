use computegraph::node;
use modeling_module::inputs::{HeldFiles, ProjectInputs};
use modeling_module::operation::sketch::{projection_points, ResolvedFrame, Sketch, SketchEntity};
use modeling_module::operation::sketch_freedom::SketchFreedom;
use modeling_module::operation::sketch_solve::{
    sketch_definition, sketch_freedom, SketchDefinition,
};
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::session_data::SessionData;
use std::sync::{Arc, OnceLock};
use uuid::Uuid;
use viewport::ProjectState;

use super::{
    inference::ModelSnaps,
    plane_pick,
    sketch_mode::entity_strokes,
    sketch_regions::{RegionMesh, ShownRegions, SketchRegions},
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
    /// so finished sketches stay visible in the 3D view.
    pub idle_curves: Vec<Vec<glam::Vec3>>,
    /// Sketch step and entity of each idle curve.
    pub idle_curve_ids: Vec<(Uuid, Uuid)>,
    /// Whether each idle curve is a construction curve.
    pub idle_construction: Vec<bool>,
    /// Shaded regions of the idle sketches, drawn while hovered or picked.
    pub idle_regions: Vec<(Uuid, RegionMesh)>,
    /// World position of every idle sketch point, by sketch step and point.
    pub idle_points: Vec<(Uuid, Uuid, glam::Vec3)>,
    /// The idle sketch points no curve shows, by sketch step and point.
    pub idle_lone: Vec<(Uuid, Uuid)>,
    /// The idle sketch points a loft can take as a section, by sketch step and point.
    pub idle_sections: Vec<(Uuid, Uuid)>,
    /// Corner quads of visible datum planes.
    pub datum_planes: Vec<[glam::Vec3; 4]>,
    /// Both ends of every visible datum axis, by its step.
    pub datum_axes: Vec<(Uuid, [glam::Vec3; 2])>,
    /// The visible datum points, by their step.
    pub datum_points: Vec<(Uuid, glam::Vec3)>,
    /// Sketches whose curves cross too often to show their regions.
    pub regions_hidden: Vec<Uuid>,
    /// The regions found last, whose profiles picks read.
    pub regions: ShownRegions,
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
    /// The files `sketch` reads.
    pub files: HeldFiles,
    /// Projected entities and their points.
    pub projected: Vec<Uuid>,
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
    regions: &ShownRegions,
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

    // Finished sketches stay visible as world-space curves, unless the
    // user hid them from the tree.
    let mut idle_curves: Vec<Vec<glam::Vec3>> = Vec::new();
    let mut idle_curve_ids: Vec<(Uuid, Uuid)> = Vec::new();
    let mut idle_construction: Vec<bool> = Vec::new();
    let mut idle_regions: Vec<(Uuid, RegionMesh)> = Vec::new();
    let mut idle_points: Vec<(Uuid, Uuid, glam::Vec3)> = Vec::new();
    let mut idle_lone: Vec<(Uuid, Uuid)> = Vec::new();
    let mut idle_sections: Vec<(Uuid, Uuid)> = Vec::new();
    let mut regions_hidden: Vec<Uuid> = Vec::new();
    for (step_id, sk, frame) in idle_sketches(session, persistent.steps(), &model.0) {
        let sk = &sk;
        let files = HeldFiles::of(sk, &**project);
        if active_id.is_none() {
            match regions
                .of(step_id)
                .map(|regions| regions.drawn(sk, &files, frame))
            {
                Some(Some(meshes)) => {
                    idle_regions.extend(meshes.into_iter().map(|mesh| (step_id, mesh)));
                }
                Some(None) => regions_hidden.push(step_id),
                None => {}
            }
        }
        let closed = regions.of(step_id).is_some_and(SketchRegions::closed);
        let section = sk.section_point(closed.into());
        idle_sections.extend(section.map(|point| (step_id, point)));
        for (point_id, point) in sk.drawn_points() {
            idle_points.push((step_id, *point_id, lifted(frame, point.pos)));
        }
        idle_lone.extend(sk.lone_points().into_iter().map(|point| (step_id, point)));
        for (entity_id, _) in &sk.entities {
            for polyline in entity_strokes(sk, *entity_id, &[], &[], &files) {
                idle_curve_ids.push((step_id, *entity_id));
                idle_construction.push(sk.construction.contains(entity_id));
                idle_curves.push(polyline.iter().map(|p| lifted(frame, *p)).collect());
            }
        }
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
        idle_sections,
        regions_hidden,
        regions: regions.clone(),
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
    let active = ActiveSketchDraw::new(
        step, frame, sketch, &model.0, definition, regions, &**project,
    );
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
        regions: regions.clone(),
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

impl ActiveSketchDraw {
    fn new(
        step: &modeling_module::persistent_data::Step,
        frame: ResolvedFrame,
        stored: &Sketch,
        model: &BuiltModel,
        definition: &SketchDefinition,
        regions: &ShownRegions,
        inputs: &dyn ProjectInputs,
    ) -> Self {
        let step_id = step.id;
        let projected = stored
            .entities
            .iter()
            .filter(|(_, e)| matches!(e, SketchEntity::Projected { .. }))
            .flat_map(|(id, _)| std::iter::once(*id).chain(projection_points(*id)))
            .collect();
        let sketch = resolved_sketch(model, step, stored);
        let files = HeldFiles::of(&sketch, inputs);
        let regions = regions.of(step_id);
        Self {
            step_id,
            region_meshes: regions.map_or_else(
                || Some(Vec::new()),
                |regions| regions.drawn(&sketch, &files, &frame),
            ),
            region_time: regions.map_or_default(|regions| regions.took),
            definition: definition.clone(),
            freedom: Arc::default(),
            frame,
            sketch,
            files,
            projected,
        }
    }

    /// Where the free points slide and which of them move together.
    #[must_use]
    pub fn freedom(&self) -> &SketchFreedom {
        self.freedom.get_or_init(|| sketch_freedom(&self.sketch))
    }

    /// This sketch with the arm a drag pulls, which it stores at its release.
    #[must_use]
    pub fn with_arm(&self, drag: &super::point_drag::PointDrag) -> Self {
        Self {
            sketch: drag.with_arm(&self.sketch).into_owned(),
            ..self.clone()
        }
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

/// The sketches drawn beside the one being edited as the walk built them, without those the user hid.
pub(super) fn idle_sketches<'a>(
    session: &SessionData,
    steps: &'a [Step],
    model: &'a BuiltModel,
) -> impl Iterator<Item = (Uuid, Sketch, &'a ResolvedFrame)> {
    let hidden = session.hidden_steps(steps);
    let edited = [
        session.active_sketch,
        session.draft.as_ref().map(|d| d.item.id),
    ];
    steps.iter().filter_map(move |step| {
        if edited.contains(&Some(step.id)) || hidden.contains(&step.id) {
            return None;
        }
        let modeling_module::operation::ModelingOperation::Sketch(sketch) = &step.operation else {
            return None;
        };
        let (_, frame) = model.sketch_frames.iter().find(|(id, _)| *id == step.id)?;
        Some((step.id, resolved_sketch(model, step, sketch), frame))
    })
}

#[allow(clippy::cast_possible_truncation)]
pub(super) fn lifted(
    frame: &ResolvedFrame,
    p: modeling_module::operation::sketch::Point2D,
) -> glam::Vec3 {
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
