use computegraph::{node, Background};
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use modeling_module::inputs::HeldFiles;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::topo::name::SubshapeKind;
use modeling_module::ModelingModule;
use viewport::{ErasedPrimitive, ProjectState, ViewportEvent};

use super::{
    box_select::{BoxDrag, BoxHold, BoxMode},
    dimension_layout,
    gesture::{Gesture, GestureKind, PointerKind},
    navigation::{
        end_orbit, fit_after_sketch, fit_if_covered, fit_new_body, navigate, orbit, pan, roll,
        touch_orbit_rate, update_pivot_dot, view_cube_gesture, zoom, ORBIT_RATE,
    },
    others_drafts::OthersGhost,
    outbox::ViewRequest,
    overlays::OverlayContent,
    part_picks::part_gesture,
    pattern_handles::{part_pattern_handles, pattern_handles},
    pick_list,
    reference_images::ImageDrawData,
    rendering::RenderPrimitive,
    selection_handle::selection_handle,
    sketch_input::{
        add_point_at, drag_to, handle_left_release, hover_at, lift_line, sketch_empty_at,
        start_drag, TOUCH_LIFT_PX,
    },
    sketch_mode::{drag_draws, entity_strokes, SketchPick, ToolState},
    sketch_overlay::{resolved_sketch, SketchDrawData},
    sketch_picks::visible_sketches,
    sketch_regions::SketchRegions,
    state::{DrawnPoints, ModelingViewportState, PickMode, Projectable, SelectedPick},
    value_handle::{
        offset_handle, value_handle, HandleShape, HandleTarget, SelectionTool, ValueHandle,
        RESPONSIVE_REGIONS,
    },
};
use modeling_module::operation::sketch::ResolvedFrame;
use modeling_module::operation::ModelingOperation;
use modeling_module::session_data::{ConstraintKind, SessionData, SketchTool};

pub use model_mesh::rich_mesh::{rich_mesh, RichMesh};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneBoundsNode {}

#[node(SceneBoundsNode)]
fn run(
    &self,
    mesh: &std::sync::Arc<RichMesh>,
    sketch: &SketchDrawData,
    images: &ImageDrawData,
) -> DrawnPoints {
    let mut points: Vec<glam::Vec3> = mesh.mesh.vertices.clone();
    points.extend(images.images.iter().flat_map(|image| image.corners));
    let start = points.len();
    if let Some(preview) = &mesh.preview {
        for ghost in [&preview.added, &preview.removed] {
            points.extend(&ghost.mesh.vertices);
        }
    }
    let changed = start..points.len();
    points.extend(sketch.idle_curves.iter().flatten());
    // Datum planes and axes take their size from the model, so only their middles count.
    points.extend(sketch.datum_planes.iter().map(|q| (q[0] + q[2]) / 2.0));
    points.extend(sketch.datum_axes.iter().map(|(_, [a, b])| (*a + *b) / 2.0));
    points.extend(sketch.datum_points.iter().map(|(_, at)| *at));
    if let Some(active) = &sketch.sketch {
        let curves = active.sketch.entities.iter().flat_map(|(entity_id, _)| {
            entity_strokes(&active.sketch, *entity_id, &[], &[], &active.files)
                .into_iter()
                .flatten()
        });
        // Values the user placed count too, so framing keeps them out from under the panels.
        let values = active
            .sketch
            .constraints
            .iter()
            .filter_map(|(id, constraint)| {
                let placement = active.sketch.dimension_label(*id)?;
                Some(super::ruler::of_stored(&active.sketch, *id, constraint)?.placed_at(placement))
            });
        for p in curves.chain(values) {
            let point = active.frame.lift(p);
            #[allow(clippy::cast_possible_truncation)]
            points.push(glam::Vec3::new(
                point.x() as f32,
                point.y() as f32,
                point.z() as f32,
            ));
        }
    }
    let bounds = points.first().map(|first| {
        points
            .iter()
            .fold((*first, *first), |(min, max), p| (min.min(*p), max.max(*p)))
    });
    DrawnPoints {
        points,
        bounds,
        changed,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelNode {
    pub data_uuid: project::DataId,
    pub cache: super::SharedCache,
    /// The instance edited in place in front of this model, which the model leaves out.
    pub hosting: Option<workspace::Hosting>,
    /// The instance this model is edited at, whose overrides it builds with.
    pub in_place: Option<workspace::InPlace>,
}

#[node(ModelNode)]
fn run(&self, project: &ProjectState) -> SharedModel {
    let shown = match (&self.hosting, &self.in_place) {
        (Some(hosting), _) => {
            self.cache
                .0
                .hosting_tracked(project, self.data_uuid, &hosting.way, hosting.source)
        }
        (None, Some(in_place)) => {
            self.cache
                .0
                .placed_tracked(project, self.data_uuid, placed(in_place))
        }
        (None, None) => self.cache.0.shown_tracked(project, self.data_uuid),
    };
    shown.map_or_else(
        || SharedModel(std::sync::Arc::new(PersistentData::default().build()), true),
        |(shown, settled)| SharedModel(std::sync::Arc::clone(shown.model()), settled),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshingNode {
    pub cache: super::SharedCache,
}

#[node(MeshingNode)]
fn run(&self, model: &SharedModel) -> Background<std::sync::Arc<RichMesh>> {
    let (cache, model) = (self.cache.clone(), model.clone());
    Background::new(move || {
        let mesh = cache.0.attached::<MeshCache>().mesh(&model);
        index_ahead(&mesh);
        mesh
    })
}

/// Makes the pick index of `mesh` with it, so the first hover doesn't wait for it.
///
/// On the web this would hold up the page for every pose of a drag, so there the first pick makes it.
fn index_ahead(mesh: &RichMesh) {
    if cfg!(not(target_arch = "wasm32")) {
        let _ = mesh.pick_index();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeforeDraftNode {
    pub data_uuid: project::DataId,
    pub cache: super::SharedCache,
    /// The instance this model is edited at, whose overrides it builds with.
    pub in_place: Option<workspace::InPlace>,
}

#[node(BeforeDraftNode)]
/// The model before a previewed Fillet, Chamfer, Flange, Convert to sheet, Hole, Sweep or Thread draft, whose edges or walls its field picks, once it is built.
fn run(&self, project: &ProjectState) -> Option<SharedModel> {
    let part = project.open_data_by_id::<ModelingModule>(self.data_uuid)?;
    let draft = part.session_data().draft.as_ref()?;
    let picks_before = matches!(
        draft.item.operation,
        ModelingOperation::Fillet(_)
            | ModelingOperation::Chamfer(_)
            | ModelingOperation::Flange(_)
            | ModelingOperation::ConvertToSheet(_)
            | ModelingOperation::Hole(_)
            | ModelingOperation::Sweep(_)
            | ModelingOperation::Thread(_)
    );
    // A Scale marks its bodies on that model, while its picks stay on the preview.
    let marks_before = matches!(draft.item.operation, ModelingOperation::Scale(_));
    if !draft.preview || !(picks_before || marks_before) {
        return None;
    }
    let model = self.cache.0.before_draft_placed_tracked(
        project,
        self.data_uuid,
        self.in_place.as_ref().map(placed),
    )?;
    picks_before.then_some(SharedModel(model, true))
}

/// Where the model cache finds the overrides of a part edited in place.
const fn placed(in_place: &workspace::InPlace) -> model_cache::Placed {
    model_cache::Placed {
        host: in_place.host,
        instance: in_place.instance,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeforeDraftMeshingNode {
    pub cache: super::SharedCache,
}

#[node(BeforeDraftMeshingNode)]
#[expect(clippy::ref_option, reason = "node inputs arrive by reference")]
fn run(&self, model: &Option<SharedModel>) -> Background<Option<std::sync::Arc<RichMesh>>> {
    let (cache, model) = (self.cache.clone(), model.clone());
    Background::new(move || {
        let mesh = cache.0.attached::<MeshCache>().mesh(&model?);
        index_ahead(&mesh);
        Some(mesh)
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeforeDraftMeshNode {}

#[node(BeforeDraftMeshNode)]
/// The mesh of the model before the draft, `None` while the mesh standing in was made from another model.
#[expect(clippy::ref_option, reason = "node inputs arrive by reference")]
fn run(
    &self,
    model: &Option<SharedModel>,
    mesh: &Option<std::sync::Arc<RichMesh>>,
) -> Option<std::sync::Arc<RichMesh>> {
    mesh.as_ref()
        .filter(|mesh| mesh.model.is_some() && mesh.model == *model)
        .cloned()
}

/// The geometry of the shown mesh, equal only to itself.
#[derive(Clone, Debug)]
pub struct SceneGeometry(pub std::sync::Arc<scene::Geometry>);

impl PartialEq for SceneGeometry {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The material slot of each body of a [`SceneGeometry`].
#[derive(Clone, Debug, PartialEq)]
pub struct SceneMaterials(pub std::sync::Arc<[Option<scene::Material>]>);

impl SceneMaterials {
    /// The slots to draw `mesh` with, those of `preview` when it is of the model shown.
    #[must_use]
    pub fn previewing<'a>(
        &'a self,
        preview: Option<&'a MaterialPreview>,
        mesh: &RichMesh,
    ) -> &'a std::sync::Arc<[Option<scene::Material>]> {
        preview
            .filter(|preview| {
                let drawn = mesh.model.as_ref();
                drawn.is_some_and(|m| std::sync::Arc::ptr_eq(&m.0, &preview.model.0))
                    && preview.slots.len() == self.0.len()
            })
            .map_or(&self.0, |preview| &preview.slots)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneGeometryNode {}

#[node(SceneGeometryNode)]
/// The occurrences and source meshes of the shown mesh.
#[must_use]
pub fn run(&self, mesh: &std::sync::Arc<RichMesh>) -> SceneGeometry {
    SceneGeometry(std::sync::Arc::new(scene::Geometry::of(mesh)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneMaterialsNode {
    pub data_uuid: project::DataId,
}

#[node(SceneMaterialsNode)]
/// The material each body of the shown mesh has in the project as it is now, also while the mesh
/// of an earlier model stands in.
#[must_use]
pub fn run(
    &self,
    project: &ProjectState,
    mesh: &std::sync::Arc<RichMesh>,
    geometry: &SceneGeometry,
) -> SceneMaterials {
    let mut slots = mesh.model.as_ref().map_or_else(Vec::new, |model| {
        material_slots(&**project, self.data_uuid, model)
    });
    slots.resize(geometry.0.body_count() as usize, None);
    SceneMaterials(slots.into())
}

/// The material slot of each body of `model`, the shown model of `data`, in the order its mesh
/// numbers them.
fn material_slots(
    source: &impl materials::Source,
    data: project::DataId,
    model: &SharedModel,
) -> Vec<Option<scene::Material>> {
    materials::of_bodies(source, data, &model.0)
        .into_iter()
        .map(|body| {
            let body = body?;
            let look = body.look()?.clamped();
            let (id, name) = body
                .material
                .as_ref()
                .map_or_else(Default::default, |m| (m.id, m.name.clone()));
            Some(scene::Material {
                id,
                name,
                look: scene::Look {
                    base_color: look.base_color,
                    base_metalness: look.base_metalness,
                    specular_roughness: look.specular_roughness,
                },
            })
        })
        .collect()
}

/// The materials an open dialog previews on the bodies of one model.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialPreview {
    model: SharedModel,
    slots: std::sync::Arc<[Option<scene::Material>]>,
}

impl MaterialPreview {
    /// The materials `source` gives the bodies of `model`, the shown model of `data`.
    #[must_use]
    pub fn of(source: &impl materials::Source, data: project::DataId, model: &SharedModel) -> Self {
        Self {
            model: model.clone(),
            slots: material_slots(source, data, model).into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackdropOutNode {}

#[node(BackdropOutNode)]
/// The geometry a host hands to the part edited in place in front of it.
#[must_use]
pub fn run(&self, geometry: &SceneGeometry) -> SceneGeometry {
    geometry.clone()
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostBackdropNode {
    /// Where this plugin's model sits in its host.
    pub placement: nalgebra::Isometry3<f64>,
}

#[node(HostBackdropNode)]
/// The geometry of the host, moved into this model's own frame, where everything this
/// plugin draws and picks lives.
#[must_use]
pub fn run(&self, backdrop: &viewport::Backdrop) -> Option<scene::Backdrop> {
    let geometry = backdrop.get::<SceneGeometry>()?;
    let into_part = self.placement.inverse();
    let rotation = into_part.rotation.into_inner().coords;
    let translation = into_part.translation.vector;
    Some(scene::Backdrop {
        geometry: std::sync::Arc::clone(&geometry.0),
        transform: glam::DAffine3::from_rotation_translation(
            glam::DQuat::from_xyzw(rotation.x, rotation.y, rotation.z, rotation.w),
            glam::DVec3::new(translation.x, translation.y, translation.z),
        ),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AroundClickNode;

#[node(AroundClickNode)]
/// Tells a click that hit only the assembly around the part edited in place from one on nothing.
#[must_use]
pub fn run(
    &self,
    state: &ModelingViewportState,
    backdrop: &Option<scene::Backdrop>,
) -> ModelingViewportState {
    let mut state = state.clone();
    let missed = state.outbox.take(|request| match request {
        ViewRequest::Missed(ray) => Some(*ray),
        _ => None,
    });
    let Some((ray, around)) = missed.last().zip(backdrop.as_ref()) else {
        return state;
    };
    let into = around.transform.inverse();
    let ray = super::picking::Ray {
        origin: into.transform_point3(ray.origin.as_dvec3()).as_vec3(),
        dir: into.transform_vector3(ray.dir.as_dvec3()).as_vec3(),
    };
    let hit = super::picking::face_hit(around.geometry.world(), &ray, scene::Clip::default());
    let way: Option<Vec<_>> = hit.map(|hit| hit.name.instances().collect());
    if let Some(way) = way.filter(|way| !way.is_empty()) {
        state.outbox.replace(ViewRequest::AroundClicked(way));
    }
    state
}

/// Whether `request` also comes from a click that picked nothing.
const fn answers_nothing(request: &ViewRequest) -> bool {
    matches!(
        request,
        ViewRequest::SketchClick
            | ViewRequest::SelectionReplaced
            | ViewRequest::PlaneMissed
            | ViewRequest::AroundClicked(_)
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct RenderNode {
    /// Where this plugin's model sits in its host, whose light it is lit by.
    pub placement: nalgebra::Isometry3<f64>,
}

#[node(RenderNode -> !)]
/// The frame to draw, sharing the parts of the view state and the meshes by reference count.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "every input port of the node is an argument"
)]
pub fn run(
    &self,
    state: &ModelingViewportState,
    geometry: &SceneGeometry,
    materials: &SceneMaterials,
    mesh: &std::sync::Arc<RichMesh>,
    before_draft: &Option<std::sync::Arc<RichMesh>>,
    sketch: &std::sync::Arc<SketchDrawData>,
    images: &ImageDrawData,
    others: &OthersGhost,
    backdrop: &Option<scene::Backdrop>,
) -> Box<dyn ErasedPrimitive> {
    let mut appearance = state.view.appearance.clone();
    let materials = materials.previewing(state.inbox.material_preview.as_ref(), mesh);
    // Give the sketch plane a clear background without changing the tab's preference.
    appearance.studio &= sketch.sketch.is_none();
    Box::new(RenderPrimitive {
        appearance,
        scene: scene::Scene {
            geometry: std::sync::Arc::clone(&geometry.0),
            materials: std::sync::Arc::clone(materials),
            clip: state.clip(mesh),
            view: state.view.camera.view(),
            backdrop: backdrop.clone(),
            light: {
                let turn = self.placement.rotation.into_inner().coords;
                glam::DQuat::from_xyzw(turn.x, turn.y, turn.z, turn.w)
            },
        },
        overlays: OverlayContent {
            state: state.clone(),
            mesh: std::sync::Arc::clone(mesh),
            before_draft: before_draft.clone(),
            sketch: std::sync::Arc::clone(sketch),
            images: (*images).clone(),
            others: others.clone(),
        },
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateStateNode {
    pub data_uuid: project::DataId,
}

#[node(UpdateStateNode)]
/// Applies one viewport event to the plugin state. Data of other modules
/// than parts shows no sketches, drafts or tools.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "dispatches every viewport event in one place"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "every input port of the node is an argument"
)]
pub fn run(
    &self,
    event: &ViewportEvent,
    state: &ModelingViewportState,
    project: &ProjectState,
    model: &SharedModel,
    mesh: &std::sync::Arc<RichMesh>,
    before_draft: &Option<std::sync::Arc<RichMesh>>,
    scene: &DrawnPoints,
    sketch: &SketchDrawData,
) -> ModelingViewportState {
    let mut state = (*state).clone();
    // A previewed draft's edge or wall field picks on the model before the draft.
    let picks: &RichMesh = before_draft.as_deref().unwrap_or(mesh);
    // Keep the pick camera on the aspect the renderer draws with.
    state
        .view
        .camera
        .set_aspect(event.bounds.width, event.bounds.height);
    let part = project.open_data_by_id::<ModelingModule>(self.data_uuid);
    let empty = PersistentData::default();
    let persistent = part.as_ref().map_or(&empty, |part| *part.persistent());
    let empty_session = SessionData::default();
    let session = part
        .as_ref()
        .map_or(&empty_session, |part| *part.session_data());
    if let Some(position) = passed(event).filter(|_| hovers_model(&state, session)) {
        state
            .view
            .recognizer
            .feed(&event.event, event.cursor, event.now);
        state.view.cursor_position = position;
        state.view.hover_behind = true;
        return state;
    }
    let flat = state.inbox.flat_pattern.clone();
    let flat_bounds = flat.as_ref().and_then(|flat| flat.bounds());
    state.view.scene_bounds = match (scene.bounds, flat_bounds) {
        (Some((low, high)), Some((flat_low, flat_high))) => {
            Some((low.min(flat_low), high.max(flat_high)))
        }
        (scene, flat) => scene.or(flat),
    };
    state.tools.regions_slow = sketch
        .sketch
        .as_ref()
        .is_some_and(|active| active.region_time > RESPONSIVE_REGIONS);
    state
        .outbox
        .regions_hidden
        .clone_from(&sketch.regions_hidden);
    state.outbox.closed_sketch = session
        .active_sketch
        .filter(|step| sketch.regions.of(*step).is_some_and(SketchRegions::closed));
    let shown: Vec<uuid::Uuid> = session.active_sketch.map_or_else(
        || {
            let mut steps: Vec<_> = sketch.idle_curve_ids.iter().map(|(id, _)| *id).collect();
            steps.dedup();
            steps
        },
        |active| vec![active],
    );
    let outlines = sketch.regions.outlines(|step| shown.contains(&step));
    if state.outbox.outlines != outlines {
        state.outbox.outlines = outlines;
    }
    let conflicts = sketch
        .sketch
        .as_ref()
        .map_or_default(|active| &active.definition.conflicts[..]);
    if state.outbox.sketch_conflicts != conflicts {
        state.outbox.sketch_conflicts = conflicts.to_vec();
    }
    let settled = mesh
        .model
        .as_ref()
        .is_none_or(|drawn| drawn == model && model.1);
    apply_session_transitions(&mut state, session, mesh, &model.0, settled);
    let before = before_draft.as_ref().and_then(|mesh| mesh.model.as_ref());
    if state.view.before_draft.as_ref() != before {
        state.view.before_draft = before.cloned();
    }
    let drawn = super::state::DrawnMesh::new(mesh);
    if state.view.mesh.as_ref() != Some(&drawn) {
        state.view.mesh = Some(drawn);
    }
    let named_shown = state.inbox.named.as_ref().is_some_and(|named| {
        model.0.errors.iter().any(|e| {
            session
                .step(persistent.steps(), e.step)
                .and_then(|step| step.named_edge(&e.error))
                == Some(named)
        })
    });
    if !named_shown {
        state.inbox.named = None;
    }
    let hidden = session.hidden_steps(persistent.steps());
    // The drafted datum shows while its fields pick but never picks itself.
    let draft = session.draft.as_ref().map(|d| d.item.id);
    state.view.hidden_datums = mesh
        .datum_frames
        .iter()
        .map(|(id, _)| *id)
        .chain(mesh.datum_axes.iter().map(|(id, _)| *id))
        .chain(mesh.datum_points.iter().map(|(id, _)| *id))
        .filter(|id| hidden.contains(id) || Some(*id) == draft)
        .collect();
    // A datum hidden, deleted or rolled back since it was picked drops out of the selection.
    let view = &mut *state.view;
    let hidden_datums = &view.hidden_datums;
    let shown = |id: &uuid::Uuid| {
        !hidden_datums.contains(id) && mesh.datum_frames.iter().any(|(d, _)| d == id)
    };
    view.selected_datums.retain(shown);
    if matches!(&view.plane_hover, Some(super::plane_pick::PlaneCandidate::Datum(id)) if !shown(id))
    {
        view.plane_hover = None;
    }
    mirror_walked_sketches(&mut state, session, persistent.steps(), &model.0);
    state.tools.projectable = match (session.active_sketch, &mesh.model) {
        (Some(sketch), Some(model)) => Some(
            state
                .tools
                .projectable
                .take()
                .filter(|p| p.is_for(model, sketch))
                .unwrap_or_else(|| Projectable::new(model.clone(), sketch)),
        ),
        _ => None,
    };
    let in_sketch_mode = session.active_sketch.is_some();
    // The sketch being edited plus its resolved frame, for tool gestures.
    let active_sketch = session.active_sketch.and_then(|step_id| {
        let frame = model
            .0
            .sketch_frames
            .iter()
            .find(|(id, _)| *id == step_id)
            .map(|(_, f)| f.clone())?;
        session
            .step(persistent.steps(), step_id)
            .and_then(|s| match &s.operation {
                modeling_module::operation::ModelingOperation::Sketch(sk) => {
                    Some((step_id, resolved_sketch(&model.0, s, sk), frame))
                }
                _ => None,
            })
    });
    let sketches = if in_sketch_mode {
        Vec::new()
    } else {
        visible_sketches(
            &hidden,
            persistent.steps(),
            &model.0,
            &sketch.regions,
            picks_now(&event.event) || state.inbox.pick_list_at.is_some(),
            &mut state.view.sketch_profiles,
            &**project,
        )
    };
    state.tools.sketch_files = active_sketch
        .as_ref()
        .map_or_default(|(_, sketch, _)| HeldFiles::of(sketch, &**project));
    let outer = session
        .draft
        .as_ref()
        .map_or_default(|_| model_cache::outer_parameters(project.untracked(), self.data_uuid));
    sync_value_handle(
        &mut state,
        session,
        persistent,
        &outer,
        mesh,
        &model.0,
        active_sketch.as_ref(),
    );
    sync_pattern_handles(&mut state, session, active_sketch.as_ref(), event.bounds);
    if let iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) = &event.event
    {
        state.view.modifiers = *modifiers;
    }
    if let iced::Event::Mouse(
        iced::mouse::Event::CursorMoved { .. } | iced::mouse::Event::CursorLeft,
    ) = &event.event
    {
        state.view.pointer_free = event.cursor.position_over(event.bounds).is_some();
        if state.view.pointer_free {
            state.inbox.named = None;
        }
    }
    // A menu or panel that went away under a resting mouse leaves it over the view.
    let uncovered = !state.view.pointer_free
        && !state.view.pointer_touch
        && event.cursor.position_over(event.bounds).is_some();
    if uncovered {
        state.view.pointer_free = true;
    }
    let now = event.now;
    if let Some(drag) = &mut state.tools.point_drag {
        drag.settle(now);
    }
    let gestures = state.view.recognizer.feed(&event.event, event.cursor, now);
    if let Some(at) = state.inbox.pick_list_at.take() {
        pick_list::open(&mut state, &sketches, picks, at, event.bounds);
    }
    if state.tools.pick_list.is_none() {
        state.forget_moved_view();
        navigate(&mut state, &event.event);
        fit_after_sketch(&mut state, &event.event, settled);
        // The flat pattern is framed with the scene.
        let with_flat = flat
            .filter(|_| state.inbox.fit_if_covered.is_some())
            .map(|flat| {
                let flat = flat.outline.iter().flatten();
                scene.points.iter().chain(flat).copied().collect::<Vec<_>>()
            });
        // Data of other modules shows its drafts in its own session, which the application waits for.
        fit_if_covered(
            &mut state,
            &event.event,
            settled,
            |step| part.is_none() || session.draft.as_ref().map(|d| d.item.id) == Some(step),
            with_flat.as_deref().unwrap_or(&scene.points),
            &scene.points[scene.changed.clone()],
            event.bounds,
        );
        super::sketch_follow::follow(
            &mut state,
            active_sketch.as_ref().map(|(id, sketch, _)| (*id, sketch)),
            &event.event,
            event.bounds,
            now,
        );
        super::keyboard_view::after_keyboard(
            &mut state,
            active_sketch.as_ref().map(|(id, sketch, _)| (*id, sketch)),
            settled,
            [&scene.points, &scene.points[scene.changed.clone()]],
            event.bounds,
            now,
        );
        state.note_left_view();
    }
    let tool = session.active_tool;
    let free_left = sketch.sketch.as_ref().is_some_and(|active| {
        let definition = &active.definition;
        definition.conflicts.is_empty()
            && (!definition.free_points.is_empty()
                || active.sketch.entities.iter().any(|(id, _)| {
                    !definition.defined.contains(id) && !active.projected.contains(id)
                }))
    });
    state.tools.show_free &= free_left
        && matches!(tool, SketchTool::Select | SketchTool::Constrain(_))
        && session.sketch_pattern.is_none()
        && session.sketch_polygon.is_none()
        && session.sketch_fillet.is_none()
        && session.sketch_transform.is_none()
        && session.sketch_text.is_none();
    // Box select gives way to an armed drawing tool.
    if in_sketch_mode && tool != SketchTool::Select {
        state.inbox.box_next = false;
    }
    for mut gesture in gestures {
        state.tools.tool_state.free = !state.snaps();
        state.tools.tool_state.touch = gesture.pointer == PointerKind::Touch;
        state.tools.tool_state.polygon_sides = state.inbox.polygon_sides;
        // The open pick list shows its hovered entry and takes no clicks.
        if state.tools.pick_list.is_some() {
            state.view.cursor_position = gesture.position;
            if matches!(gesture.kind, GestureKind::Tap | GestureKind::DragEnd) {
                pick_list::release(&mut state);
            }
            continue;
        }
        // Only plain selection opens or fits on a double tap, drawing and pick fields take two taps.
        if matches!(gesture.kind, GestureKind::DoubleTap { .. })
            && (in_sketch_mode || state.inbox.pick_mode != PickMode::Normal)
        {
            gesture.kind = GestureKind::Tap;
            let shape = active_sketch
                .as_ref()
                .filter(|_| {
                    tool == SketchTool::Select
                        && matches!(state.inbox.pick_mode, PickMode::Normal | PickMode::Off)
                })
                .zip(state.tools.sketch_hover)
                .and_then(|((_, sketch, _), pick)| {
                    let (SketchPick::Point(id) | SketchPick::Entity(id)) = pick;
                    sketch.shape_owning(id)
                });
            if let Some(shape) = shape {
                state.outbox.replace(ViewRequest::OpenShape(shape));
                continue;
            }
            // A field that picks regions or curves takes the two taps.
            let edits = tool == SketchTool::Select
                && state.inbox.pick_mode == PickMode::Normal
                && state.inbox.sketch_region_curves.is_none();
            if edits
                && add_point_at(
                    &mut state,
                    active_sketch.as_ref(),
                    gesture.position,
                    event.bounds,
                )
            {
                state.view.press_position = None;
                state.view.dragging = false;
                continue;
            }
        }
        let touch = gesture.pointer == PointerKind::Touch;
        state.view.pointer_touch = touch;
        // A finger on a value pill drags the value, and lifting it in place opens it like a click.
        if touch && state.tools.dimension_drag.is_some() {
            gesture.kind = match gesture.kind {
                GestureKind::Tap | GestureKind::DoubleTap { .. } | GestureKind::LongPress => {
                    GestureKind::DragEnd
                }
                GestureKind::DragStart { .. } => GestureKind::Drag,
                kind => kind,
            };
        }
        if touch
            && state.view.gesture_start.is_none()
            && matches!(
                gesture.kind,
                GestureKind::DragStart { .. }
                    | GestureKind::Orbit { .. }
                    | GestureKind::Pan { .. }
                    | GestureKind::Zoom { .. }
                    | GestureKind::Roll { .. }
            )
        {
            state.view.gesture_start = Some(state.view.camera.clone());
        }
        if touch
            && matches!(
                gesture.kind,
                GestureKind::Tap
                    | GestureKind::DoubleTap { .. }
                    | GestureKind::DragEnd
                    | GestureKind::Cancel
                    | GestureKind::DragCancel
                    | GestureKind::TwoFingerTap
            )
        {
            state.clear_hover();
        }
        if gesture.kind == GestureKind::Hover {
            state.view.hover_camera = Some(state.view.camera.clone());
            state.view.hover_behind = false;
        }
        if view_cube_gesture(&mut state, &gesture, event.bounds, in_sketch_mode) {
            continue;
        }
        if state.inbox.animating
            && matches!(
                gesture.kind,
                GestureKind::Tap
                    | GestureKind::DoubleTap { .. }
                    | GestureKind::LongPress
                    | GestureKind::TwoFingerTap
            )
        {
            state.inbox.animating = false;
            state.outbox.replace(ViewRequest::AnimationStopped);
            state.view.press_position = None;
            state.view.dragging = false;
            continue;
        }
        if part_gesture(&mut state, &gesture, picks, event.bounds, now) {
            continue;
        }
        let box_mode = BoxMode::of(&state, in_sketch_mode, tool);
        let active = active_sketch
            .as_ref()
            .map(|(_, sketch, frame)| (sketch, frame));
        if box_gesture(
            &mut state,
            &gesture,
            box_mode,
            picks,
            &sketches,
            active,
            event.bounds,
            now,
        ) {
            continue;
        }
        // A finger drawing places the point it drags above itself, so it never hides the snap,
        // and its press places the first point where it lands, like a tap.
        let lifts = touch && in_sketch_mode && drag_draws(tool);
        let lift = |p: iced::Point| {
            if lifts {
                p - iced::Vector::new(0.0, TOUCH_LIFT_PX)
            } else {
                p
            }
        };
        let finger = gesture.position;
        let at = match gesture.kind {
            GestureKind::DragStart { .. } | GestureKind::Drag | GestureKind::DragEnd => {
                lift(finger)
            }
            _ => finger,
        };
        state.tools.touch_lift = match gesture.kind {
            GestureKind::DragStart { .. } | GestureKind::Drag if lifts => {
                lift_line(&state, active_sketch.as_ref(), finger, at, event.bounds)
            }
            _ => None,
        };
        match gesture.kind {
            GestureKind::Hover => hover_at(
                &mut state,
                at,
                tool,
                active_sketch.as_ref(),
                &sketches,
                picks,
                event.bounds,
            ),
            GestureKind::DragStart { from } => {
                start_drag(
                    &mut state,
                    from,
                    gesture.modifiers,
                    touch,
                    in_sketch_mode,
                    tool,
                    active_sketch.as_ref(),
                    mesh,
                    event.bounds,
                );
                // The move dialog's handles are the only ones that drag geometry.
                if session.sketch_transform.is_some() {
                    state.tools.point_drag = None;
                    state.tools.curve_drag = None;
                }
                drag_to(
                    &mut state,
                    at,
                    gesture.modifiers,
                    tool,
                    active_sketch.as_ref(),
                    mesh,
                    event.bounds,
                    now,
                );
            }
            GestureKind::Drag => drag_to(
                &mut state,
                at,
                gesture.modifiers,
                tool,
                active_sketch.as_ref(),
                mesh,
                event.bounds,
                now,
            ),
            GestureKind::DragEnd => {
                end_orbit(&mut state, now);
                state.view.cursor_position = at;
                state.tools.manipulator_drag = None;
                state.tools.value_drag = None;
                state.tools.held_press = None;
                if let Some(drag) = state.tools.part_drag.take() {
                    state
                        .outbox
                        .replace(ViewRequest::PartDropped(Box::new(drag)));
                }
                if let Some(drag) = state.tools.dimension_drag.take() {
                    match (drag.at, active_sketch.as_ref()) {
                        (Some(at), Some((step_id, sketch, _))) => {
                            for change in dimension_layout::place(sketch, drag.id, at) {
                                state
                                    .outbox
                                    .push(ViewRequest::SketchChange(*step_id, change));
                            }
                        }
                        _ => state.outbox.replace(ViewRequest::DimensionClicked(drag.id)),
                    }
                }
                // Only the drag's own press releases it, a press the UI took never reaches the view.
                if state.view.press_position.take().is_some() {
                    handle_left_release(
                        &mut state,
                        session,
                        active_sketch.as_ref(),
                        &sketches,
                        picks,
                        event.bounds,
                        now,
                    );
                }
                state.view.dragging = false;
            }
            GestureKind::Tap => {
                state.view.cursor_position = at;
                state.view.dragging = false;
                state.tools.tool_drag = false;
                state.view.press_position = None;
                let selected = !state.tools.sketch_selection.is_empty();
                handle_left_release(
                    &mut state,
                    session,
                    active_sketch.as_ref(),
                    &sketches,
                    picks,
                    event.bounds,
                    now,
                );
                let ray = super::picking::screen_ray(&state.view.camera, at, event.bounds);
                if matches!(tool, SketchTool::Select | SketchTool::Project)
                    && !selected
                    && state.tools.sketch_selection.is_empty()
                    && state.inbox.pick_mode != super::state::PickMode::Calibrate
                    && state.outbox.iter().all(answers_nothing)
                    && pick_list::candidates(&state, &sketches, picks, at, event.bounds).is_empty()
                    && super::picking::face_hit(picks, &ray, state.clip(picks)).is_none()
                {
                    state.outbox.replace(ViewRequest::Missed(ray));
                }
            }
            GestureKind::LongPress => {
                // A press held on a handle drags it once it moves. A right click has come up
                // already, and the handles of a selected part must not hide its menu.
                let clicked = state.inbox.placed_menu && !state.view.recognizer.holding();
                if pick_list::offered(&state) && (clicked || clear_at(&state, at, event.bounds)) {
                    pick_list::open(&mut state, &sketches, picks, at, event.bounds);
                }
            }
            // Two fingers pan while a drawing tool draws with one, orbiting needs the view cube.
            GestureKind::Orbit { delta, .. } if touch && in_sketch_mode && drag_draws(tool) => {
                pan(&mut state, delta, event.bounds);
            }
            GestureKind::Orbit { delta, begins } => {
                orbit(
                    &mut state,
                    delta,
                    if touch {
                        touch_orbit_rate(event.bounds)
                    } else {
                        ORBIT_RATE
                    },
                    begins.then_some(at),
                    mesh,
                    event.bounds,
                    now,
                );
                if !touch {
                    state.view.cursor_position = at;
                }
            }
            GestureKind::Pan { delta } => {
                pan(&mut state, delta, event.bounds);
                if !touch {
                    state.view.cursor_position = at;
                }
            }
            GestureKind::Zoom { factor } => {
                zoom(&mut state, factor, at, mesh, event.bounds);
                if !touch {
                    state.view.cursor_position = at;
                }
            }
            GestureKind::Roll { angle } => roll(&mut state, angle, at, mesh, event.bounds),
            // The first tap picked what lies there, the second opens what made it.
            GestureKind::DoubleTap { first } => {
                let under = pick_list::candidates(&state, &sketches, picks, first, event.bounds);
                if under.is_empty() {
                    state.fit_all();
                } else if let Some(path) = pick_list::placed_under(&state, &under) {
                    // Two clicks that add to the selection stay two clicks.
                    if !gesture.modifiers.shift() && !gesture.modifiers.command() {
                        state.outbox.replace(ViewRequest::OpenPlaced(path));
                    }
                } else if let Some(step) = under.iter().find_map(pick_list::PickCandidate::step) {
                    state.outbox.replace(ViewRequest::OpenStep(step));
                } else {
                    state
                        .outbox
                        .withdraw(|r| matches!(r, ViewRequest::OpenStep(_)));
                }
            }
            GestureKind::Cancel => {
                end_orbit(&mut state, now);
                if let Some(camera) = state.view.gesture_start.take() {
                    state.view.camera = camera;
                }
                drop_drag(&mut state, part.is_none());
                state.tools.tool_state = ToolState::default();
            }
            GestureKind::DragCancel => drop_drag(&mut state, part.is_none()),
            GestureKind::TwoFingerTap => state.outbox.replace(ViewRequest::Undo),
        }
        if touch
            && !matches!(
                gesture.kind,
                GestureKind::Hover
                    | GestureKind::DragStart { .. }
                    | GestureKind::Drag
                    | GestureKind::Orbit { .. }
                    | GestureKind::Pan { .. }
                    | GestureKind::Zoom { .. }
                    | GestureKind::Roll { .. }
            )
        {
            state.view.gesture_start = None;
        }
    }
    if let Some((id, sketch, _)) = &active_sketch {
        state.follow_typed_placement(*id, sketch);
    }
    let boxes = BoxMode::of(&state, in_sketch_mode, tool).is_some();
    sync_box_hold(
        &mut state,
        boxes,
        &sketches,
        picks,
        active_sketch.as_ref(),
        event.bounds,
    );
    // A finger lights what it touches and nothing once it is gone, however the gesture ended.
    if state.view.pointer_touch
        && !state.view.recognizer.holding()
        && state.tools.pick_list.is_none()
    {
        state.clear_hover();
    }
    // The camera moved under a resting mouse, what covered it went, the regions under it were found
    // or its last move was skipped, so the hover names what lies under it now. A finger lights only
    // what it touches, so nothing lights where it was lifted.
    let behind = std::mem::take(&mut state.view.hover_behind);
    let found = state.view.hover_regions != sketch.regions;
    if found {
        state.view.hover_regions = sketch.regions.clone();
    }
    if !state.view.pointer_touch
        && (uncovered
            || behind
            || found
            || state
                .view
                .hover_camera
                .as_ref()
                .is_some_and(|camera| *camera != state.view.camera))
        && state.view.pointer_free
        && state.tools.pick_list.is_none()
        && state.tools.dimension_drag.is_none()
        && (behind || !state.view.recognizer.holding())
    {
        state.view.hover_camera = Some(state.view.camera.clone());
        let hover = Gesture {
            kind: GestureKind::Hover,
            position: state.view.cursor_position,
            pointer: PointerKind::Mouse,
            modifiers: state.view.modifiers,
        };
        if !view_cube_gesture(&mut state, &hover, event.bounds, in_sketch_mode) {
            hover_at(
                &mut state,
                hover.position,
                tool,
                active_sketch.as_ref(),
                &sketches,
                picks,
                event.bounds,
            );
        }
    }
    update_pivot_dot(&mut state, now);
    state.tools.dimension_spots = active_sketch
        .as_ref()
        .map_or_default(|(_, sketch, frame)| dimension_spots(&state, sketch, frame, event.bounds));
    state
}

/// Where `event` moved the pointer to, when it has moved on since: iced hands every event of a
/// batch the pointer's last position, so a later move of the batch hovers instead.
fn passed(event: &ViewportEvent) -> Option<iced::Point> {
    let iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) = &event.event else {
        return None;
    };
    let now = event.cursor.position()?;
    (now.distance(*position) > PASSED_PX).then_some(*position)
}

/// Whether `event` starts or ends a click, a box or a long press.
const fn picks_now(event: &iced::Event) -> bool {
    matches!(
        event,
        iced::Event::Mouse(
            iced::mouse::Event::ButtonPressed(_) | iced::mouse::Event::ButtonReleased(_)
        ) | iced::Event::Touch(
            iced::touch::Event::FingerPressed { .. } | iced::touch::Event::FingerLifted { .. }
        )
    )
}

/// How far apart a move and the pointer's last position count as two places.
const PASSED_PX: f32 = 0.1;

/// Whether a move only picks what lies under it. Drags and the sketch tools follow each move.
fn hovers_model(state: &ModelingViewportState, session: &SessionData) -> bool {
    !state.view.recognizer.holding()
        && session.active_sketch.is_none()
        && state.view.last_active_sketch.is_none()
        && state.tools.pick_list.is_none()
        && state.tools.dimension_drag.is_none()
        && state.tools.manipulator_drag.is_none()
        && state.tools.value_drag.is_none()
}

/// The automatic spots of the sketch's dimension values as the view shows them now.
fn dimension_spots(
    state: &ModelingViewportState,
    sketch: &modeling_module::operation::sketch::Sketch,
    frame: &modeling_module::operation::sketch::ResolvedFrame,
    bounds: iced::Rectangle,
) -> Vec<(uuid::Uuid, usize)> {
    let covered = dimension_layout::covered_on_plane(
        &state.view.camera,
        frame,
        &state.inbox.panel_covers,
        bounds,
    );
    dimension_layout::shown(
        state,
        sketch,
        f64::from(state.view.camera.world_per_pixel(bounds.height.max(1.0))),
        &covered,
    )
    .into_iter()
    .filter_map(|placed| Some((placed.id, placed.spot?)))
    .collect()
}

/// Starts, drags and releases a box, and keeps the selection on the lift of a finger held
/// long enough to draw one. `true` when the gesture went to the box.
#[allow(clippy::too_many_arguments)]
fn box_gesture(
    state: &mut ModelingViewportState,
    gesture: &Gesture,
    mode: Option<BoxMode>,
    mesh: &RichMesh,
    sketches: &[super::sketch_picks::VisibleSketch],
    active: Option<(&modeling_module::operation::sketch::Sketch, &ResolvedFrame)>,
    bounds: iced::Rectangle,
    now: iced::time::Instant,
) -> bool {
    let armed = state.tools.box_hold.is_some_and(|hold| hold.armed(now));
    match gesture.kind {
        GestureKind::DragStart { from } => {
            let hold = state.tools.box_hold.filter(|hold| hold.from == from);
            let anywhere = matches!(mode, Some(BoxMode::Field(_)));
            let starts = state.inbox.box_next
                || hold.is_some_and(|hold| {
                    hold.armed(now)
                        || (gesture.modifiers.command() && (hold.empty || (hold.clear && anywhere)))
                });
            let Some(mode) = mode.filter(|_| starts) else {
                return false;
            };
            state.tools.box_hold = None;
            state.clear_hover();
            let mut drag = BoxDrag::new(from, mode, state, mesh, sketches, active, bounds);
            drag.move_to(gesture.position);
            state.tools.box_drag = Some(drag);
            state.view.dragging = true;
            true
        }
        GestureKind::Drag => {
            let Some(drag) = &mut state.tools.box_drag else {
                return false;
            };
            drag.move_to(gesture.position);
            true
        }
        GestureKind::DragEnd => {
            let Some(drag) = state.tools.box_drag.take() else {
                return false;
            };
            drag.release(state, gesture.modifiers.shift());
            state.inbox.box_next = false;
            state.view.gesture_start = None;
            state.view.dragging = false;
            state.view.press_position = None;
            state.view.cursor_position = gesture.position;
            true
        }
        // A mouse press released in place clicks however long it was held, a box needs travel.
        GestureKind::Tap | GestureKind::DoubleTap { .. } => {
            armed && gesture.pointer == PointerKind::Touch
        }
        GestureKind::LongPress => armed,
        _ => false,
    }
}

/// Follows the press held in place, noting once whether it went down on empty space.
fn sync_box_hold(
    state: &mut ModelingViewportState,
    boxes: bool,
    sketches: &[super::sketch_picks::VisibleSketch],
    mesh: &RichMesh,
    active_sketch: Option<&(
        uuid::Uuid,
        modeling_module::operation::sketch::Sketch,
        ResolvedFrame,
    )>,
    bounds: iced::Rectangle,
) {
    let pressed = state.view.recognizer.hold().filter(|_| {
        boxes && state.tools.box_drag.is_none() && state.tools.dimension_drag.is_none()
    });
    state.tools.box_hold = pressed.map(|(from, since)| match state.tools.box_hold {
        Some(hold) if hold.from == from => BoxHold { since, ..hold },
        _ => {
            let clear = clear_at(state, from, bounds);
            BoxHold {
                from,
                since,
                empty: clear && empty_at(state, sketches, mesh, active_sketch, from, bounds),
                clear,
            }
        }
    });
}

/// Whether no handle and no view cube lies at `at`.
fn clear_at(state: &ModelingViewportState, at: iced::Point, bounds: iced::Rectangle) -> bool {
    let grab = state.grab_px(state.view.pointer_touch);
    let on_handle = state.inbox.manipulator.is_some_and(|m| {
        let scale = state.manipulator_scale(&m);
        super::manipulator::handle_at(&state.view.camera, bounds, &m, at, grab, scale).is_some()
    }) || state.inbox.joint_handles.is_some_and(|h| {
        h.handle_at(&state.view.camera, bounds, at, grab, state.handle_scale())
            .is_some()
    }) || state
        .tools
        .value_handle
        .iter()
        .chain(&state.tools.pattern_handles)
        .any(|h| h.grabs(&state.view.camera, bounds, at, grab));
    !on_handle && !state.view_cube_rect(bounds).contains(at)
}

/// Whether nothing a click picks lies at `at`.
fn empty_at(
    state: &ModelingViewportState,
    sketches: &[super::sketch_picks::VisibleSketch],
    mesh: &RichMesh,
    active_sketch: Option<&(
        uuid::Uuid,
        modeling_module::operation::sketch::Sketch,
        ResolvedFrame,
    )>,
    at: iced::Point,
    bounds: iced::Rectangle,
) -> bool {
    if active_sketch.is_some() {
        sketch_empty_at(state, active_sketch, at, bounds)
    } else {
        use super::plane_pick::PlaneCandidate;
        // A datum picks in plain selection, Measure and an end face field but still counts as room for a box.
        let datum = |candidate: &pick_list::PickCandidate| {
            matches!(
                state.inbox.pick_mode,
                PickMode::Normal | PickMode::Measure | PickMode::FacesOrDatums
            ) && matches!(
                candidate,
                pick_list::PickCandidate::Plane(PlaneCandidate::Datum(_))
            )
        };
        pick_list::candidates(state, sketches, mesh, at, bounds)
            .iter()
            .all(datum)
            && super::model_picks::model_hit(state, sketches, mesh, at, bounds)
                .is_none_or(|hit| matches!(hit, super::model_picks::ModelHit::Datum(_)))
    }
}

/// Drops the drag in progress without committing it: the first click of a drawn shape, the
/// moves of a point or curve drag, a grabbed handle or dimension.
fn drop_drag(state: &mut ModelingViewportState, assembly: bool) {
    if std::mem::take(&mut state.tools.tool_drag) {
        state.tools.tool_state = ToolState::default();
    }
    if state.tools.point_drag.take().is_some() || state.tools.curve_drag.take().is_some() {
        state.tools.drag_preview.clear();
        state.tools.drag_radii.clear();
    }
    state.view.dragging = false;
    state.view.press_position = None;
    if let Some(drag) = state.tools.manipulator_drag.take().filter(|_| assembly) {
        drag.drop_instance_move(state);
    }
    if state.tools.value_drag.take().is_some() {
        state.outbox.replace(ViewRequest::ValueDragDropped);
    }
    state.tools.part_drag = None;
    state.tools.held_press = None;
    state.tools.dimension_drag = None;
    state.view.view_cube_press = None;
    state.tools.box_drag = None;
}

/// Places the drag handle on the drafted step's number outside sketch mode, else on the selection whose tool is offered.
fn sync_value_handle(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    persistent: &modeling_module::persistent_data::PersistentData,
    outer: &[modeling_module::expression::Parameter],
    mesh: &RichMesh,
    model: &BuiltModel,
    active_sketch: Option<&(
        uuid::Uuid,
        modeling_module::operation::sketch::Sketch,
        ResolvedFrame,
    )>,
) {
    let drafted = session.draft.as_ref().map(|d| d.item.id);
    if let (Some(drag), Some(step)) = (&state.tools.value_drag, drafted) {
        if drag.handle.target == HandleTarget::Selection(SelectionTool::Edge)
            && state.tools.knob_draft.is_none()
        {
            state.tools.knob_draft = Some((step, drag.handle.shape.clone()));
        }
    }
    if state
        .tools
        .knob_draft
        .as_ref()
        .is_some_and(|(step, _)| Some(step) != drafted.as_ref())
    {
        state.tools.knob_draft = None;
    }
    let handle = if session.active_sketch.is_some() {
        session
            .sketch_pattern
            .as_ref()
            .zip(active_sketch)
            .and_then(|(draft, (_, sketch, frame))| offset_handle(draft, sketch, frame))
    } else if session.draft.is_some() {
        // Hole centers pick sketch points, which a handle or its value box could cover.
        session
            .draft
            .as_ref()
            .filter(|_| !matches!(state.inbox.pick_mode, PickMode::Points | PickMode::Center))
            .and_then(|draft| persistent.resolve(&draft.item, outer).ok())
            .and_then(|step| {
                knob_handle(state.tools.knob_draft.as_ref(), step.id, &step.operation)
                    .or_else(|| {
                        value_handle(step.id, &step.operation, mesh, state.inbox.handle_number)
                    })
                    .or_else(|| {
                        failed_build_handle(
                            state.tools.value_handle.clone(),
                            step.id,
                            &step.operation,
                            mesh,
                            state.inbox.handle_number,
                        )
                    })
            })
    } else {
        state
            .inbox
            .handle_offer
            .and_then(|tool| selection_handle(state, mesh, &model.sketch_frames, tool))
    };
    // A drag outlives a failed rebuild of its step, but not the step's dialog.
    if state
        .tools
        .value_drag
        .as_ref()
        .is_some_and(|d| matches!(d.handle.target, HandleTarget::Step(id) if Some(id) != drafted))
    {
        state.tools.value_drag = None;
    }
    if handle.is_none() {
        state.tools.value_handle_hover = false;
    }
    if state.tools.value_handle != handle {
        state.tools.value_handle = handle;
    }
}

/// Places the handles of the open pattern dialog, else the arrows the
/// application asks for, dropping a drag on them once none show.
fn sync_pattern_handles(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    active_sketch: Option<&(
        uuid::Uuid,
        modeling_module::operation::sketch::Sketch,
        ResolvedFrame,
    )>,
    bounds: iced::Rectangle,
) {
    let handles = session
        .sketch_pattern
        .as_ref()
        .zip(active_sketch)
        .map(|(edit, (_, sketch, frame))| {
            pattern_handles(
                &edit.pattern,
                sketch,
                frame,
                &state.view.camera,
                bounds.height,
            )
        })
        .or_else(|| {
            let (pattern, dragging) = state.inbox.part_pattern.as_ref()?;
            let mut handles = part_pattern_handles(pattern, &state.view.camera, bounds.height);
            handles.retain(
                |h| matches!(h.target, HandleTarget::Pattern(value) if dragging.contains(&value)),
            );
            Some(handles)
        })
        .unwrap_or_else(|| state.inbox.arrows.clone());
    if handles.is_empty() {
        state.tools.pattern_handle_hover = None;
        if state.tools.value_drag.as_ref().is_some_and(|d| {
            matches!(
                d.handle.target,
                HandleTarget::Pattern(_) | HandleTarget::Explode(_)
            )
        }) {
            state.tools.value_drag = None;
        }
    }
    if state.tools.pattern_handles != handles {
        state.tools.pattern_handles = handles;
    }
}

/// The edge knob that opened the drafted fillet or chamfer `step`, at its size on the fillet's side or the chamfer's.
fn knob_handle(
    knob: Option<&(uuid::Uuid, HandleShape)>,
    step: uuid::Uuid,
    operation: &modeling_module::operation::ModelingOperation,
) -> Option<ValueHandle> {
    let (_, shape) = knob.filter(|(id, _)| *id == step)?;
    let value = match operation {
        modeling_module::operation::ModelingOperation::Fillet(fillet) => fillet.radius,
        modeling_module::operation::ModelingOperation::Chamfer(chamfer) => -chamfer.distance,
        _ => return None,
    };
    Some(ValueHandle {
        target: HandleTarget::Step(step),
        number: modeling_module::number::Number::Radius,
        value,
        shape: shape.clone(),
    })
}

/// The handle `previous` of the drafted `step` at the value `operation` holds, while the mesh's build fails it.
fn failed_build_handle(
    previous: Option<ValueHandle>,
    step: uuid::Uuid,
    operation: &modeling_module::operation::ModelingOperation,
    mesh: &RichMesh,
    wanted: Option<modeling_module::number::Number>,
) -> Option<ValueHandle> {
    let previous = previous.filter(|h| h.target == HandleTarget::Step(step))?;
    if wanted.is_some_and(|w| w != previous.number && w.has_own_handle()) {
        return None;
    }
    if !mesh.errors.iter().any(|e| e.step == step) {
        return None;
    }
    Some(ValueHandle {
        value: previous.number.get(operation)?,
        ..previous
    })
}

/// Mirrors the sketches the walk solves, as stored and as walked, for the application.
fn mirror_walked_sketches(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    steps: &[modeling_module::persistent_data::Step],
    model: &BuiltModel,
) {
    let walked = model.sketches.iter().filter_map(|(id, walked)| {
        let step = session.step(steps, *id)?;
        match &step.operation {
            modeling_module::operation::ModelingOperation::Sketch(stored)
                if step.solves_in_walk() =>
            {
                Some((*id, stored, walked))
            }
            _ => None,
        }
    });
    if !walked.clone().eq(state
        .tools
        .walked_sketches
        .iter()
        .map(|(id, s, w)| (*id, s, w)))
    {
        state.tools.walked_sketches = walked
            .map(|(id, stored, walked)| (id, stored.clone(), walked.clone()))
            .collect::<Vec<_>>()
            .into();
    }
}

/// Flips the camera on sketch enter/leave and resets tools on switches.
fn apply_session_transitions(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    mesh: &RichMesh,
    model: &BuiltModel,
    settled: bool,
) {
    // The camera realigns whenever the edited sketch or its resolved plane
    // changes, so plane switches mid-edit keep clicks projectable.
    let frame = session.active_sketch.map(|step_id| {
        model
            .sketch_frames
            .iter()
            .find(|(id, _)| *id == step_id)
            .map_or_else(
                || ResolvedFrame::world(modeling_module::operation::sketch::Plane::XY),
                |(_, f)| f.clone(),
            )
    });
    if session.active_sketch != state.view.last_active_sketch {
        if state.view.last_active_sketch.is_none() {
            state.enter_sketch();
        }
        state.view.last_active_sketch = session.active_sketch;
        state.view.sketch_view_pending = frame.is_some();
        if frame.is_none() && settled {
            state.leave_sketch();
        } else if frame.is_none() {
            // The model on screen lacks the sketch just finished.
            state.turn_back();
            state.view.sketch_fit_pending = true;
        }
    } else if frame.is_some() && state.view.last_sketch_frame != frame {
        state.view.sketch_view_pending = true;
    }
    // The free frame is unknown while the sketch dialog waits for its size.
    if let Some(frame) = frame
        .as_ref()
        .filter(|_| state.view.sketch_view_pending && state.inbox.free_frame.is_some())
    {
        state.view.sketch_view_pending = false;
        state.align_to_sketch(frame);
    }
    state.view.last_sketch_frame = frame;
    fit_new_body(state, mesh, session.active_sketch.is_some());
    if session.active_tool != state.tools.last_tool {
        state.tools.tool_state = super::sketch_mode::ToolState::default();
        if !matches!(session.active_tool, SketchTool::Constrain(_)) {
            state.tools.constraint_picks.clear();
        }
        if session.active_tool != SketchTool::Constrain(ConstraintKind::Dimension) {
            state.inbox.dimension_from_selection = false;
        }
        state.tools.last_tool = session.active_tool;
    }
    // What the steps say follows the newest model, whose mesh may still be made.
    if state.outbox.step_errors != model.errors {
        state.outbox.step_errors.clone_from(&model.errors);
    }
    if state.outbox.step_warnings != model.warnings {
        state.outbox.step_warnings.clone_from(&model.warnings);
    }
    if state.outbox.step_notes != model.notes {
        state.outbox.step_notes.clone_from(&model.notes);
    }
    let first_faces = mesh.step_faces();
    let step_faces = || first_faces.iter().map(|face| &mesh.faces[*face]);
    let known = &state.outbox.step_faces;
    let same = known.len() == first_faces.len()
        && known.iter().zip(step_faces()).all(|(pick, face)| {
            pick.name == face.name
                && pick.fingerprint == face.fingerprint
                && pick.planar == face.planar
                && pick.adjacency == face.adjacency
        });
    if !same {
        let picks: Vec<_> = step_faces()
            .map(|face| SelectedPick {
                name: face.name.clone(),
                kind: SubshapeKind::Face,
                fingerprint: face.fingerprint,
                planar: face.planar,
                adjacency: face.adjacency.to_vec(),
                thread: None,
            })
            .collect();
        state.outbox.step_faces = picks.into();
    }
    if state.outbox.parts != mesh.parts {
        state.outbox.parts.clone_from(&mesh.parts);
    }
    if state.view.model != mesh.model {
        state.view.model.clone_from(&mesh.model);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitStateNode {}

#[node(InitStateNode)]
fn run(&self) -> ModelingViewportState {
    ModelingViewportState::default()
}
