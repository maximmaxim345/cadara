use computegraph::node;
use modeling_module::body::PartId;
use modeling_module::persistent_data::{BuiltModel, JointGrounding, StepError, StepProblem};
use modeling_module::topo::name::{Fingerprint, NameTag, SubshapeKind, TopoName};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use project::TrackedDataView;
use viewport::{ErasedPrimitive, ProjectState, ViewportEvent};

use super::camera::Projection;
use super::{
    constrain, manipulator,
    picking::{face_hit, pick, screen_ray},
    plane_pick,
    rendering::{MeshData, RenderPrimitive, Vertex},
    sketch_mode::{
        cursor_on_plane, drag_release_changes, drag_solve, pick_at, snap, tessellate_entity,
        tool_click, tool_hover, SketchPick, Snap,
    },
    sketch_picks::{curve_hit, near_cursor, point_hit, region_hit, to_screen, VisibleSketch},
    state::{
        ModelingViewportState, PickMode, PointPick, SceneBounds, SelectedPick, SharedModel,
        SnapKind, SnapPick, SnapPoint,
    },
};
use modeling_module::operation::sketch::{
    compute_regions, projected_point_ids, ResolvedFrame, Sketch, SketchEntity,
};
use modeling_module::operation::sketch_solve::{sketch_definition, SketchDefinition};
use modeling_module::session_data::SketchTool;
use modeling_module::topo::name::CurveFragmentKey;
use uuid::Uuid;

/// Cursor distance in logical pixels within which a snap marker fills.
const SNAP_MARKER_PX: f32 = 16.0;

/// Overlay data for the sketch being edited, `None` outside sketch mode.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SketchDrawData {
    pub sketch: Option<ActiveSketchDraw>,
    /// World-space polylines of every sketch that is not being edited,
    /// so finished sketches stay visible in the 3D view.
    pub idle_curves: Vec<Vec<glam::Vec3>>,
    /// Sketch step and entity of each idle curve.
    pub idle_curve_ids: Vec<(Uuid, Uuid)>,
    /// Shaded regions of the idle sketches, drawn while hovered or picked.
    pub idle_regions: Vec<(Uuid, RegionMesh)>,
    /// World position of every idle sketch point, by sketch step and point.
    pub idle_points: Vec<(Uuid, Uuid, glam::Vec3)>,
    /// Corner quads of visible datum planes.
    pub datum_planes: Vec<[glam::Vec3; 4]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveSketchDraw {
    pub step_id: uuid::Uuid,
    /// Resolved world frame the sketch lives on.
    pub frame: ResolvedFrame,
    /// Cloned sketch data for render-time tessellation.
    pub sketch: Sketch,
    /// Shaded triangles per enclosed region.
    pub region_meshes: Vec<RegionMesh>,
    /// Which curves the constraints hold, for their colors.
    pub definition: SketchDefinition,
    /// Projected entities and their points.
    pub projected: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegionMesh {
    pub vertices: Vec<glam::Vec3>,
    pub indices: Vec<u32>,
    pub boundary: Vec<CurveFragmentKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SketchOverlayNode {
    pub data_uuid: project::DataId,
}

#[node(SketchOverlayNode)]
fn run(&self, project: &ProjectState, mesh: &RichMesh) -> SketchDrawData {
    let data_view: TrackedDataView<modeling_module::ModelingModule> =
        project.open_data_by_id(self.data_uuid).unwrap();
    let session = data_view.session_data();
    let active_id = session.active_sketch;
    let hidden = session.hidden_steps.clone();
    let persistent = data_view.persistent();

    // Finished sketches stay visible as world-space curves, unless the
    // user hid them from the tree.
    let mut idle_curves: Vec<Vec<glam::Vec3>> = Vec::new();
    let mut idle_curve_ids: Vec<(Uuid, Uuid)> = Vec::new();
    let mut idle_regions: Vec<(Uuid, RegionMesh)> = Vec::new();
    let mut idle_points: Vec<(Uuid, Uuid, glam::Vec3)> = Vec::new();
    for step in persistent.steps() {
        let drafted = session.draft.as_ref().is_some_and(|d| d.step.id == step.id);
        if Some(step.id) == active_id || drafted || hidden.contains(&step.id) {
            continue;
        }
        let modeling_module::operation::ModelingOperation::Sketch(sk) = &step.operation else {
            continue;
        };
        let sk = &resolved_sketch(mesh, step.id, sk);
        let Some(frame) = mesh.sketch_frames.iter().find(|(id, _)| *id == step.id) else {
            continue;
        };
        idle_regions.extend(
            region_meshes(step.id, sk, &frame.1)
                .into_iter()
                .map(|mesh| (step.id, mesh)),
        );
        for (point_id, point) in &sk.points {
            let p = frame.1.lift(point.pos);
            #[allow(clippy::cast_possible_truncation)]
            idle_points.push((
                step.id,
                *point_id,
                glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32),
            ));
        }
        for (entity_id, _) in &sk.entities {
            if let Some(polyline) = tessellate_entity(sk, *entity_id, &[], &[]) {
                idle_curve_ids.push((step.id, *entity_id));
                idle_curves.push(
                    polyline
                        .iter()
                        .map(|p| {
                            let point = frame.1.lift(*p);
                            #[allow(clippy::cast_possible_truncation)]
                            glam::Vec3::new(point.x() as f32, point.y() as f32, point.z() as f32)
                        })
                        .collect(),
                );
            }
        }
    }
    // Datum planes render as fixed-size quads on their resolved frame.
    let mut datum_planes: Vec<[glam::Vec3; 4]> = Vec::new();
    for (id, frame) in &mesh.datum_frames {
        if hidden.contains(id) {
            continue;
        }
        datum_planes.push(plane_pick::quad(frame, plane_pick::DATUM_HALF));
    }
    let datum_for_idle = datum_planes.clone();
    let idle = move |idle_curves: Vec<Vec<glam::Vec3>>| SketchDrawData {
        sketch: None,
        idle_curves,
        idle_curve_ids,
        idle_regions,
        idle_points,
        datum_planes: datum_for_idle,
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
    let Some(frame) = mesh
        .sketch_frames
        .iter()
        .find(|(id, _)| *id == step_id)
        .map(|(_, f)| f.clone())
    else {
        return idle(idle_curves);
    };
    SketchDrawData {
        sketch: Some(ActiveSketchDraw::new(step_id, frame, sketch, mesh)),
        idle_curves,
        idle_curve_ids: Vec::new(),
        idle_regions: Vec::new(),
        idle_points: Vec::new(),
        datum_planes,
    }
}

impl ActiveSketchDraw {
    fn new(step_id: Uuid, frame: ResolvedFrame, stored: &Sketch, mesh: &RichMesh) -> Self {
        let projected = stored
            .entities
            .iter()
            .filter(|(_, e)| matches!(e, SketchEntity::ProjectedEdge { .. }))
            .flat_map(|(id, _)| std::iter::once(*id).chain(projected_point_ids(*id)))
            .collect();
        let sketch = resolved_sketch(mesh, step_id, stored);
        Self {
            step_id,
            region_meshes: region_meshes(step_id, &sketch, &frame),
            definition: sketch_definition(&sketch),
            frame,
            sketch,
            projected,
        }
    }
}

/// The stored sketch as the walk built it when projected edges need resolving.
fn resolved_sketch(mesh: &RichMesh, step_id: Uuid, stored: &Sketch) -> Sketch {
    if !stored.has_projections() {
        return stored.clone();
    }
    mesh.sketches
        .iter()
        .find(|(id, _)| *id == step_id)
        .map_or_else(|| stored.clone(), |(_, walked)| walked.clone())
}

/// Shaded triangles of every enclosed region, none for a broken sketch.
fn region_meshes(step_id: Uuid, sketch: &Sketch, frame: &ResolvedFrame) -> Vec<RegionMesh> {
    compute_regions(step_id, sketch, frame)
        .unwrap_or_default()
        .into_iter()
        .map(|region| {
            let shape = occara::shape::Shape::from_face(&region.face);
            let mapped = shape.mesh_mapped(0.05);
            RegionMesh {
                vertices: mapped
                    .vertices()
                    .iter()
                    .map(|p| glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32))
                    .collect(),
                indices: mapped.indices().iter().map(|i| *i as u32).collect(),
                boundary: region.boundary,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneBoundsNode {}

#[node(SceneBoundsNode)]
fn run(&self, mesh: &RichMesh, sketch: &SketchDrawData) -> SceneBounds {
    let mut points: Vec<glam::Vec3> = mesh.mesh.vertices.iter().map(|v| v.pos).collect();
    points.extend(sketch.idle_curves.iter().flatten());
    // Datum quads have a fixed display size, so only their centers count.
    points.extend(sketch.datum_planes.iter().map(|q| (q[0] + q[2]) / 2.0));
    if let Some(active) = &sketch.sketch {
        for (entity_id, _) in &active.sketch.entities {
            for p in tessellate_entity(&active.sketch, *entity_id, &[], &[]).unwrap_or_default() {
                let point = active.frame.lift(p);
                #[allow(clippy::cast_possible_truncation)]
                points.push(glam::Vec3::new(
                    point.x() as f32,
                    point.y() as f32,
                    point.z() as f32,
                ));
            }
        }
    }
    let first = *points.first()?;
    Some(
        points
            .iter()
            .fold((first, first), |(min, max), p| (min.min(*p), max.max(*p))),
    )
}

/// A tessellated model whose triangles and polylines carry topological names.
#[derive(Debug, Clone, PartialEq)]
pub struct RichMesh {
    pub mesh: MeshData,
    /// Triangle index spans per face.
    pub faces: Vec<PickableFace>,
    pub edges: Vec<PickableEdge>,
    /// Subshapes that had no semantic name and are therefore not pickable.
    /// Zero for supported feature chains.
    pub unnamed: usize,
    /// Steps the walk skipped, surfaced to the feature tree.
    pub errors: Vec<StepError>,
    /// Steps that applied but likely not as meant.
    pub warnings: Vec<StepError>,
    /// The same failures with repairability context, for the panels.
    pub problems: Vec<StepProblem>,
    /// Resolved world frame of every sketch step.
    pub sketch_frames: Vec<(uuid::Uuid, ResolvedFrame)>,
    /// Every walked sketch, projected edges resolved.
    pub sketches: Vec<(uuid::Uuid, Sketch)>,
    /// Resolved world frame of every datum plane step.
    pub datum_frames: Vec<(uuid::Uuid, ResolvedFrame)>,
    pub joint_grounding: Vec<JointGrounding>,
    /// Every part, hidden ones included, with the creation number of bodies.
    pub parts: Vec<(PartId, u32)>,
    /// The model the mesh shows, `None` for a mesh built outside the scene graph.
    pub model: Option<SharedModel>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PickableFace {
    pub name: TopoName,
    pub fingerprint: Fingerprint,
    /// Planar faces can host sketch planes.
    pub planar: bool,
    pub snap: Option<SnapPoint>,
    /// Named edges bounding the face, whose snaps it offers too.
    pub edges: Vec<TopoName>,
    /// Range into `mesh.indices`, length is a multiple of 3.
    pub start: usize,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PickableEdge {
    pub name: TopoName,
    pub fingerprint: Fingerprint,
    pub polyline: Vec<glam::Vec3>,
    pub snaps: Vec<SnapPoint>,
}

#[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
fn vec3(p: &occara::geom::Point) -> glam::Vec3 {
    glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32)
}

fn edge_snaps(edge: &occara::shape::Edge) -> Vec<SnapPoint> {
    if let Some(axis) = edge.circle_axis() {
        return vec![SnapPoint {
            kind: SnapKind::CircleCenter,
            at: vec3(&axis.location()),
        }];
    }
    if !edge.is_line() {
        return Vec::new();
    }
    let (first, last) = edge.endpoints();
    let (a, b) = (vec3(&first.point()), vec3(&last.point()));
    vec![
        SnapPoint {
            kind: SnapKind::EdgeMidpoint,
            at: a.midpoint(b),
        },
        SnapPoint {
            kind: SnapKind::EdgeEnd(0),
            at: a,
        },
        SnapPoint {
            kind: SnapKind::EdgeEnd(1),
            at: b,
        },
    ]
}

fn semantic_name(names: &NameRegistry, sub: &Shape) -> Option<TopoName> {
    names
        .name_of(sub)
        .filter(|n| !matches!(n.tag, NameTag::UnnamedDiagnostic { .. }))
        .cloned()
}

/// Meshes a built model and attributes every triangle span and polyline to
/// its topological name.
#[must_use]
pub fn rich_mesh(built: &BuiltModel) -> RichMesh {
    let mapped = built.shape.mesh_mapped(0.01);
    let vertices: Vec<Vertex> = mapped
        .vertices()
        .iter()
        .map(|p| Vertex {
            pos: glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32),
        })
        .collect();
    let indices: Vec<u32> = mapped.indices().iter().map(|i| *i as u32).collect();

    let mut unnamed = 0;
    let mut faces = Vec::new();
    for (span, face) in mapped.face_spans().iter().zip(built.shape.faces()) {
        let sub = Shape::from_face(&face);
        if let Some(name) = semantic_name(&built.names, &sub) {
            let planar = face.surface().as_plane().is_some();
            faces.push(PickableFace {
                name,
                fingerprint: NameRegistry::fingerprint(&sub),
                planar,
                snap: planar.then(|| SnapPoint {
                    kind: SnapKind::FaceCenter,
                    at: vec3(&face.centroid()),
                }),
                edges: face
                    .edges()
                    .filter_map(|e| semantic_name(&built.names, &Shape::from_edge(&e)))
                    .collect(),
                start: span.start,
                count: span.count,
            });
        } else {
            unnamed += 1;
        }
    }
    let mut edges = Vec::new();
    for (polyline, edge) in mapped.edge_polylines().iter().zip(built.shape.edges()) {
        if polyline.len() < 2 {
            // Degenerate edges have no geometry and are never pickable.
            continue;
        }
        let sub = Shape::from_edge(&edge);
        if let Some(name) = semantic_name(&built.names, &sub) {
            edges.push(PickableEdge {
                name,
                fingerprint: NameRegistry::fingerprint(&sub),
                polyline: polyline
                    .iter()
                    .map(|p| glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32))
                    .collect(),
                snaps: edge_snaps(&edge),
            });
        } else {
            unnamed += 1;
        }
    }
    RichMesh {
        mesh: MeshData {
            vertices,
            indices,
            id: uuid::Uuid::new_v4(),
        },
        faces,
        edges,
        unnamed,
        errors: built.errors.clone(),
        warnings: built.warnings.clone(),
        problems: built.problems.clone(),
        sketch_frames: built.sketch_frames.clone(),
        sketches: built.sketches.clone(),
        datum_frames: built.datum_frames.clone(),
        joint_grounding: built.joint_grounding.clone(),
        parts: built
            .bodies
            .iter()
            .map(|b| (PartId::Body(b.id.clone()), b.number))
            .chain(
                built
                    .occurrences
                    .iter()
                    .map(|o| (PartId::Insert(o.step), 0)),
            )
            .collect(),
        model: None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelNode {
    pub data_uuid: project::DataId,
    pub document: project::DocumentId,
}

#[node(ModelNode -> !)]
fn run(&self, project: &ProjectState) -> std::sync::Arc<BuiltModel> {
    let data_view: TrackedDataView<modeling_module::ModelingModule> =
        project.open_data_by_id(self.data_uuid).unwrap();
    let inserts = crate::inserts::ProjectInserts::of_tracked(project, self.document);
    std::sync::Arc::new(
        data_view
            .persistent()
            .build_session_with(data_view.session_data(), &inserts),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshingNode {}

#[node(MeshingNode)]
fn run(&self, model: &std::sync::Arc<BuiltModel>) -> RichMesh {
    RichMesh {
        model: Some(SharedModel(std::sync::Arc::clone(model))),
        ..rich_mesh(model)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderNode {}

#[node(RenderNode -> !)]
fn run(
    &self,
    state: &ModelingViewportState,
    mesh: &RichMesh,
    sketch: &SketchDrawData,
) -> Box<dyn ErasedPrimitive> {
    // TODO: remove cloning to reduce overhead once computegraph allows that
    Box::new(RenderPrimitive {
        state: (*state).clone(),
        mesh: (*mesh).clone(),
        sketch: (*sketch).clone(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateStateNode {
    pub data_uuid: project::DataId,
}

#[node(UpdateStateNode)]
/// Applies one viewport event to the plugin state.
///
/// # Panics
/// Panics when the project no longer contains the plugin's data id.
#[must_use]
pub fn run(
    &self,
    event: &ViewportEvent,
    state: &ModelingViewportState,
    project: &ProjectState,
    mesh: &RichMesh,
    scene_bounds: &SceneBounds,
) -> ModelingViewportState {
    let mut state = (*state).clone();
    // Keep the pick camera on the aspect the renderer draws with.
    state
        .camera
        .set_aspect(event.bounds.width, event.bounds.height);
    let data_view: TrackedDataView<modeling_module::ModelingModule> =
        project.open_data_by_id(self.data_uuid).unwrap();
    let session = (*data_view.session_data()).clone();
    state.scene_bounds = *scene_bounds;
    state.section_lost = state
        .section
        .as_ref()
        .is_some_and(|s| s.clip(mesh).is_none());
    apply_session_transitions(&mut state, &session, mesh, event.bounds);
    mirror_walked_sketches(&mut state, &session, data_view.persistent().steps(), mesh);
    let in_sketch_mode = session.active_sketch.is_some();
    // The sketch being edited plus its resolved frame, for tool gestures.
    let active_sketch = session.active_sketch.and_then(|step_id| {
        let frame = mesh
            .sketch_frames
            .iter()
            .find(|(id, _)| *id == step_id)
            .map(|(_, f)| f.clone())?;
        session
            .step(data_view.persistent().steps(), step_id)
            .and_then(|s| match &s.operation {
                modeling_module::operation::ModelingOperation::Sketch(sk) => {
                    Some((step_id, resolved_sketch(mesh, step_id, sk), frame))
                }
                _ => None,
            })
    });
    let sketch_snap = |state: &ModelingViewportState, position: iced::Point| {
        sketch_snap_at(state, active_sketch.as_ref(), position, event.bounds)
    };
    let sketches = visible_sketches(&session, &data_view, mesh);
    if let iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) = &event.event
    {
        state.modifiers = *modifiers;
    }
    if is_fit_key(&event.event) {
        state.fit_all();
    }
    if let iced::Event::Mouse(m) = &event.event {
        match m {
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)
                if !in_sketch_mode && grab_manipulator(&mut state, event.bounds) =>
            {
                state.l_button_pressed = true;
            }
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left) => {
                state.l_button_pressed = true;
                state.dragging = false;
                state.tool_drag = false;
                state.press_position = Some(state.cursor_position);
                if in_sketch_mode && session.active_tool == SketchTool::Select {
                    state.drag_point = match sketch_snap(&state, state.cursor_position) {
                        Some((_, Snap::Point(id, _))) => Some(id),
                        _ => None,
                    };
                }
            }
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left) => {
                state.l_button_pressed = false;
                state.manipulator_drag = None;
                // A press captured by the UI never reaches the viewport, so
                // its release must not click either.
                if state.press_position.take().is_some() {
                    handle_left_release(
                        &mut state,
                        &session,
                        active_sketch.as_ref(),
                        &sketches,
                        mesh,
                        event.bounds,
                    );
                }
            }
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Right) => {
                state.r_button_pressed = true;
            }
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Right) => {
                state.r_button_pressed = false;
            }
            iced::mouse::Event::CursorMoved { position } => {
                handle_cursor_moved(
                    &mut state,
                    *position,
                    session.active_tool,
                    active_sketch.as_ref(),
                    &sketches,
                    mesh,
                    event.bounds,
                );
            }
            iced::mouse::Event::WheelScrolled { delta } => {
                wheel_zoom(&mut state, *delta, mesh, event.bounds);
                state.camera.clip_to(state.scene_bounds);
            }
            _ => {}
        }
    }
    state
}

/// Starts a manipulator drag when the press hits one of its handles.
fn grab_manipulator(state: &mut ModelingViewportState, bounds: iced::Rectangle) -> bool {
    let Some(manipulator) = state.manipulator else {
        return false;
    };
    let cursor = state.cursor_position;
    let Some(handle) = manipulator::handle_at(&state.camera, bounds, &manipulator, cursor) else {
        return false;
    };
    state.manipulator_drag = Some(manipulator::Drag::new(
        handle,
        manipulator.placement,
        &state.camera,
        bounds,
        cursor,
    ));
    // The press belongs to the manipulator, so its release neither picks nor pans.
    state.press_position = None;
    state.dragging = false;
    true
}

/// Moves the dragged handle to `position`, or updates which handle is hovered.
/// Returns whether the manipulator took the move.
fn drag_manipulator(
    state: &mut ModelingViewportState,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> bool {
    let Some(manipulator) = state.manipulator else {
        state.manipulator_hover = None;
        state.manipulator_drag = None;
        return false;
    };
    if let Some(mut drag) = state.manipulator_drag.take() {
        let fine = state.modifiers.shift();
        if let Some(moved) = drag.update(
            &state.camera,
            bounds,
            position,
            fine,
            manipulator.step,
            state.manipulator_moved,
        ) {
            state.manipulator_moved = Some(moved);
        }
        state.manipulator_hover = Some(drag.handle);
        state.manipulator_drag = Some(drag);
        return true;
    }
    state.manipulator_hover = if state.l_button_pressed || state.r_button_pressed {
        None
    } else {
        manipulator::handle_at(&state.camera, bounds, &manipulator, position)
    };
    false
}

/// A plain `F` press frames the scene. Focused text fields capture it
/// before it reaches the viewport.
pub(super) fn is_fit_key(event: &iced::Event) -> bool {
    matches!(
        event,
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. })
            if modifiers.is_empty() && *key == iced::keyboard::Key::Character("f".into())
    )
}

/// Frames the first body to appear in an empty scene. A step still being
/// edited in its dialog waits for its final size, and every fit waits
/// until the application reports the free part of the view.
pub(super) fn fit_new_body(state: &mut ModelingViewportState, mesh: &RichMesh, in_sketch: bool) {
    if state.preview.is_some() || state.free_frame.is_none() {
        return;
    }
    let has_body = !mesh.mesh.indices.is_empty();
    if has_body && !state.had_body && !in_sketch {
        state.fit_all();
    }
    state.had_body = has_body;
}

/// Frames the scene once the dialog requesting it shows in `session`, if the scene reaches under the dialog.
fn fit_if_covered(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    bounds: iced::Rectangle,
) {
    let Some((step, cover)) = state.fit_if_covered else {
        return;
    };
    if session.draft.as_ref().map(|d| d.step.id) != Some(step) {
        return;
    }
    state.fit_if_covered = None;
    let Some((min, max)) = state.scene_bounds else {
        return;
    };
    let corners = (0..8).filter_map(|i| {
        let corner = glam::Vec3::select(
            glam::BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0),
            max,
            min,
        );
        state
            .camera
            .world_to_screen(corner.to_array().map(f64::from), bounds)
    });
    let Some(screen) = corners
        .map(|p| iced::Rectangle::new(p, iced::Size::ZERO))
        .reduce(|a, b| a.union(&b))
    else {
        return;
    };
    let cover = iced::Rectangle {
        x: cover.x.mul_add(bounds.width, bounds.x),
        y: cover.y.mul_add(bounds.height, bounds.y),
        width: cover.width * bounds.width,
        height: cover.height * bounds.height,
    };
    if screen.intersects(&cover) {
        state.fit_all();
    }
}

/// Zooms toward the model point under the cursor, or toward the focal
/// plane where the cursor misses the model.
pub(super) fn wheel_zoom(
    state: &mut ModelingViewportState,
    delta: iced::mouse::ScrollDelta,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    let clip = state.section.as_ref().and_then(|s| s.clip(mesh));
    let cursor = state.cursor_position;
    let camera = &mut state.camera;
    let (y, per_step) = match delta {
        iced::mouse::ScrollDelta::Lines { x: _, y } => (y, 0.15),
        iced::mouse::ScrollDelta::Pixels { x: _, y } => (y, 0.005),
    };
    let ray = screen_ray(camera, cursor, bounds);
    let point = pick(mesh, camera, cursor, bounds, clip).map_or_else(
        || camera.focal_point(ray.origin, ray.dir),
        |hit| ray.origin + ray.dir * hit.t,
    );
    camera.zoom_at((-y * per_step).exp(), point);
}

/// Tools whose shape can be dragged out in one press-move-release.
const fn drag_draws(tool: SketchTool) -> bool {
    matches!(
        tool,
        SketchTool::Line | SketchTool::Rectangle | SketchTool::Circle | SketchTool::Arc
    )
}

/// Cursor movement: camera drags past the click threshold, live point
/// drags, and hover updates.
fn handle_cursor_moved(
    state: &mut ModelingViewportState,
    position: iced::Point,
    active_tool: SketchTool,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    let in_sketch_mode = active_sketch.is_some() || state.last_active_sketch.is_some();
    if drag_manipulator(state, position, bounds) {
        state.cursor_position = position;
        return;
    }
    // Touchpads wiggle the cursor during a click: below this travel a
    // press stays a click instead of becoming a drag.
    let past_threshold = state.dragging
        || state
            .press_position
            .is_some_and(|p| p.distance(position) >= 4.0);
    if state.l_button_pressed && !past_threshold {
    } else if state.l_button_pressed && state.drag_point.is_some() {
        // Live drag: solve toward the cursor, keep the last converged
        // preview on inconsistent intermediate states.
        state.dragging = true;
        if let (Some((_, sketch, _)), Some(point)) = (active_sketch, state.drag_point) {
            if let Some((
                _,
                Snap::Free(target) | Snap::Point(_, target) | Snap::OnEntity(_, target),
            )) = sketch_snap_at(state, active_sketch, position, bounds)
            {
                if let Some((positions, radii)) = drag_solve(sketch, point, target) {
                    state.drag_preview = positions;
                    state.drag_radii = radii;
                }
            }
        }
    } else if state.l_button_pressed
        && in_sketch_mode
        && state.pick_mode == PickMode::Normal
        && drag_draws(active_tool)
    {
        // Drag-to-draw: the press point is the shape's first click and the
        // release will be the second, like dragging a rectangle out in any
        // drawing app. Panning stays on the Select tool.
        let engaged = state.tool_drag
            || state
                .press_position
                .is_some_and(|p| p.distance(position) >= 8.0);
        if engaged {
            state.dragging = true;
            if !state.tool_drag {
                state.tool_drag = true;
                if state.tool_state.pending.is_empty() {
                    let press_hit = state
                        .press_position
                        .and_then(|press| sketch_snap_at(state, active_sketch, press, bounds));
                    if let (Some((sid, hit)), Some((_, sketch, _))) = (press_hit, active_sketch) {
                        let output = tool_click(active_tool, &mut state.tool_state, hit, sketch);
                        state
                            .pending_changes
                            .extend(output.changes.into_iter().map(|c| (sid, c)));
                    }
                }
            }
        }
        if let Some((_, hit)) = sketch_snap_at(state, active_sketch, position, bounds) {
            tool_hover(active_tool, &mut state.tool_state, &hit);
        }
    } else if state.l_button_pressed && state.modifiers.shift() && !in_sketch_mode {
        // Shift-drag orbits, the touchpad-friendly rotate.
        let c = position - state.cursor_position;
        state.camera.rotate(-c.x * 0.003, c.y * 0.003);
        state.dragging = true;
    } else if state.l_button_pressed {
        state
            .camera
            .drag_pan(position - state.cursor_position, bounds.height);
        state.dragging = true;
    } else if state.r_button_pressed && !in_sketch_mode {
        // Rotation is locked while sketching on a plane.
        let c = position - state.cursor_position;
        state.camera.rotate(-c.x * 0.003, c.y * 0.003);
        state.dragging = true;
    } else if in_sketch_mode && active_tool == SketchTool::Project {
        state.hovered = project_hit(state, mesh, position, bounds).map(|hit| hit.name);
        state.sketch_hover = None;
    } else if in_sketch_mode {
        state.hovered = None;
        if let Some((_, hit)) = sketch_snap_at(state, active_sketch, position, bounds) {
            state.sketch_cursor = Some(hit.pos());
            let ray = screen_ray(&state.camera, position, bounds);
            let pick = active_sketch
                .and_then(|(_, _, frame)| cursor_on_plane(&ray, frame))
                .and_then(|cursor| pick_at(&hit, cursor, px_per_world(state, bounds)));
            state.sketch_hover = match (pick, active_tool) {
                (Some(pick), SketchTool::Select) => Some(pick),
                (Some(pick), SketchTool::Constrain(kind)) => active_sketch
                    .filter(|(_, sketch, _)| {
                        constrain::accepts(kind, sketch, &state.constraint_picks, pick)
                    })
                    .map(|_| pick),
                _ => None,
            };
            tool_hover(active_tool, &mut state.tool_state, &hit);
        } else {
            state.sketch_hover = None;
        }
    } else if state.pick_mode == PickMode::Plane {
        state.plane_hover = plane_pick::plane_at(state, mesh, position, bounds);
        state.hovered = match &state.plane_hover {
            Some(plane_pick::PlaneCandidate::Face(face)) => Some(face.name.clone()),
            _ => None,
        };
    } else {
        model_hover(state, sketches, mesh, position, bounds);
    }
    state.cursor_position = position;
}

/// Mirrors sketches with projected edges, as stored and as walked, for the application.
fn mirror_walked_sketches(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    steps: &[modeling_module::persistent_data::Step],
    mesh: &RichMesh,
) {
    let walked = mesh.sketches.iter().filter_map(|(id, walked)| {
        match &session.step(steps, *id)?.operation {
            modeling_module::operation::ModelingOperation::Sketch(stored)
                if stored.has_projections() =>
            {
                Some((*id, stored, walked))
            }
            _ => None,
        }
    });
    if !walked
        .clone()
        .eq(state.walked_sketches.iter().map(|(id, s, w)| (*id, s, w)))
    {
        state.walked_sketches = walked
            .map(|(id, stored, walked)| (id, stored.clone(), walked.clone()))
            .collect();
    }
}

/// Flips the camera on sketch enter/leave and resets tools on switches.
fn apply_session_transitions(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    // The camera realigns whenever the edited sketch or its resolved plane
    // changes, so plane switches mid-edit keep clicks projectable.
    let frame = session.active_sketch.map(|step_id| {
        mesh.sketch_frames
            .iter()
            .find(|(id, _)| *id == step_id)
            .map_or_else(
                || ResolvedFrame::world(modeling_module::operation::sketch::Plane::XY),
                |(_, f)| f.clone(),
            )
    });
    if session.active_sketch != state.last_active_sketch {
        match &frame {
            Some(frame) => {
                state.camera.align_to(frame, state.scene_bounds);
                state.fit_all();
            }
            None => state.fit_default_view(),
        }
        state.last_active_sketch = session.active_sketch;
    } else if let Some(frame) = &frame {
        if state.last_sketch_frame.as_ref() != Some(frame) {
            state.camera.align_to(frame, state.scene_bounds);
            state.fit_all();
        }
    }
    state.last_sketch_frame = frame;
    fit_new_body(state, mesh, session.active_sketch.is_some());
    fit_if_covered(state, session, bounds);
    if session.active_tool != state.last_tool {
        state.tool_state = super::sketch_mode::ToolState::default();
        if !matches!(session.active_tool, SketchTool::Constrain(_)) {
            state.constraint_picks.clear();
        }
        state.last_tool = session.active_tool;
    }
    if state.step_errors != mesh.errors {
        state.step_errors.clone_from(&mesh.errors);
    }
    if state.step_warnings != mesh.warnings {
        state.step_warnings.clone_from(&mesh.warnings);
    }
    let mut step_faces: Vec<SelectedPick> = Vec::new();
    for face in &mesh.faces {
        if step_faces.iter().all(|f| f.name.step != face.name.step) {
            step_faces.push(SelectedPick {
                name: face.name.clone(),
                kind: SubshapeKind::Face,
                fingerprint: face.fingerprint,
                planar: face.planar,
            });
        }
    }
    if state.step_faces != step_faces {
        state.step_faces = step_faces;
    }
    if state.step_problems != mesh.problems {
        state.step_problems.clone_from(&mesh.problems);
    }
    if state.joint_grounding != mesh.joint_grounding {
        state.joint_grounding.clone_from(&mesh.joint_grounding);
    }
    if state.parts != mesh.parts {
        state.parts.clone_from(&mesh.parts);
    }
    if state.model != mesh.model {
        state.model.clone_from(&mesh.model);
    }
}

/// Cursor mapped onto the active sketch plane with snapping.
fn sketch_snap_at(
    state: &ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<(Uuid, Snap)> {
    let (step_id, sketch, frame) = active_sketch?;
    let ray = screen_ray(&state.camera, position, bounds);
    let cursor = cursor_on_plane(&ray, frame)?;
    Some((*step_id, snap(sketch, cursor, px_per_world(state, bounds))))
}

/// What a selecting or constraining click on `hit` picks.
fn sketch_pick_at(
    state: &ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    hit: &Snap,
    bounds: iced::Rectangle,
) -> Option<SketchPick> {
    let (_, _, frame) = active_sketch?;
    let ray = screen_ray(&state.camera, state.cursor_position, bounds);
    let cursor = cursor_on_plane(&ray, frame)?;
    pick_at(hit, cursor, px_per_world(state, bounds))
}

/// Screen pixels per sketch unit, for pixel-sized snap radii.
fn px_per_world(state: &ModelingViewportState, bounds: iced::Rectangle) -> f64 {
    match state.camera.projection {
        Projection::Orthographic { height } => f64::from(bounds.height / height),
        Projection::Perspective { .. } => 100.0,
    }
}

/// Sketches drawn in the 3D view, pickable while modeling.
fn visible_sketches(
    session: &modeling_module::session_data::SessionData,
    data_view: &TrackedDataView<modeling_module::ModelingModule>,
    mesh: &RichMesh,
) -> Vec<VisibleSketch> {
    if session.active_sketch.is_some() {
        return Vec::new();
    }
    data_view
        .persistent()
        .steps()
        .iter()
        .filter(|s| !session.hidden_steps.contains(&s.id))
        .filter_map(|s| match &s.operation {
            modeling_module::operation::ModelingOperation::Sketch(sk) => {
                let frame = mesh
                    .sketch_frames
                    .iter()
                    .find(|(id, _)| *id == s.id)
                    .map(|(_, f)| f.clone())?;
                Some(VisibleSketch {
                    step_id: s.id,
                    sketch: resolved_sketch(mesh, s.id, sk),
                    frame,
                })
            }
            _ => None,
        })
        .collect()
}

/// Left release: finish a point drag, apply a tool click, or toggle a pick.
fn handle_left_release(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    if state.dragging {
        if state.tool_drag {
            // The drag's release is the shape's second click. One drag
            // draws one segment, so a line chain ends here.
            state.tool_drag = false;
            if let Some((_, sketch, _)) = active_sketch {
                if let Some((sid, hit)) =
                    sketch_snap_at(state, active_sketch, state.cursor_position, bounds)
                {
                    let output =
                        tool_click(session.active_tool, &mut state.tool_state, hit, sketch);
                    state.tool_done |= output.finished
                        || (output.committed && session.active_tool == SketchTool::Line);
                    state
                        .pending_changes
                        .extend(output.changes.into_iter().map(|c| (sid, c)));
                }
            }
            if session.active_tool == SketchTool::Line {
                state.tool_state = super::sketch_mode::ToolState::default();
            }
        }
        // A completed point drag commits one MovePoint batch.
        if let (Some((step_id, sketch, _)), Some(_)) = (active_sketch, state.drag_point) {
            let changes = drag_release_changes(sketch, &state.drag_preview);
            state
                .pending_changes
                .extend(changes.into_iter().map(|c| (*step_id, c)));
            state.drag_preview.clear();
            state.drag_radii.clear();
        }
    } else if session.active_sketch.is_some() && session.active_tool == SketchTool::Project {
        if let Some(hit) = project_hit(state, mesh, state.cursor_position, bounds) {
            state.pending_projections.push(selected_pick(hit));
        }
    } else if session.active_sketch.is_some() {
        state.sketch_clicks = state.sketch_clicks.wrapping_add(1);
        if let Some((step_id, hit)) =
            sketch_snap_at(state, active_sketch, state.cursor_position, bounds)
        {
            if let Some((_, sketch, _)) = active_sketch {
                if let SketchTool::Constrain(kind) = session.active_tool {
                    let pick = sketch_pick_at(state, active_sketch, &hit, bounds);
                    match constrain::click(kind, sketch, &mut state.constraint_picks, pick) {
                        constrain::Click::Complete(constraints) => {
                            state.pending_constraints = constraints;
                            state.tool_done = true;
                        }
                        constrain::Click::Place(constraints) => {
                            state.dimension_placed = Some((constraints, hit.pos()));
                            state.tool_done = true;
                        }
                        constrain::Click::Rejected => state.pick_rejected = true,
                        constrain::Click::Ignored | constrain::Click::Changed => {}
                    }
                } else if session.active_tool == SketchTool::Select {
                    let pick = sketch_pick_at(state, active_sketch, &hit, bounds);
                    toggle_sketch_pick(state, pick);
                } else {
                    let output =
                        tool_click(session.active_tool, &mut state.tool_state, hit, sketch);
                    state.tool_done |= output.finished;
                    state
                        .pending_changes
                        .extend(output.changes.into_iter().map(|c| (step_id, c)));
                }
            }
        }
    } else if state.pick_mode == PickMode::Plane {
        state.plane_picked = plane_pick::plane_at(state, mesh, state.cursor_position, bounds);
    } else {
        toggle_model_pick(state, sketches, mesh, bounds);
    }
    state.drag_point = None;
}

/// A Select-tool click toggles the snapped element, a miss clears.
fn toggle_sketch_pick(state: &mut ModelingViewportState, pick: Option<SketchPick>) {
    match pick {
        Some(pick) => {
            if let Some(index) = state.sketch_selection.iter().position(|p| *p == pick) {
                state.sketch_selection.remove(index);
            } else {
                state.sketch_selection.push(pick);
            }
        }
        None => state.sketch_selection.clear(),
    }
}

/// The model pick under the cursor that the pick mode accepts, regions
/// winning over faces they are not behind.
enum ModelHit {
    Pick(super::picking::PickHit),
    Region(Uuid, modeling_module::profile::RegionRef),
    Curve(Uuid, Uuid),
    Point(PointPick),
    Snap(SnapPick),
}

#[allow(clippy::too_many_lines)]
fn model_hit(
    state: &ModelingViewportState,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<ModelHit> {
    use modeling_module::topo::name::SubshapeKind;
    let camera = &state.camera;
    let clip = state.section.as_ref().and_then(|s| s.clip(mesh));
    let topo = || pick(mesh, camera, position, bounds, clip);
    let hit = match state.pick_mode {
        PickMode::Off | PickMode::Plane => None,
        PickMode::Edges => topo()
            .filter(|h| h.kind == SubshapeKind::Edge)
            .map(ModelHit::Pick),
        // Near a circular edge its curved face wins unless a flat face is under
        // the cursor, so small holes and bosses stay pickable through their opening.
        PickMode::Faces => match topo() {
            Some(edge) if edge.kind == SubshapeKind::Edge => {
                let under = face_hit(mesh, &screen_ray(camera, position, bounds), clip);
                under
                    .clone()
                    .filter(|face| face.planar)
                    .or_else(|| {
                        mesh.edges
                            .iter()
                            .find(|e| e.name == edge.name && e.fingerprint == edge.fingerprint)
                            .filter(|e| e.snaps.iter().any(|s| s.kind == SnapKind::CircleCenter))?;
                        mesh.faces
                            .iter()
                            .find(|f| !f.planar && f.edges.contains(&edge.name))
                            .map(|face| super::picking::PickHit {
                                name: face.name.clone(),
                                kind: SubshapeKind::Face,
                                fingerprint: face.fingerprint,
                                planar: false,
                                t: edge.t,
                            })
                    })
                    .or(under)
            }
            hit => hit,
        }
        .map(ModelHit::Pick),
        PickMode::Directions => topo()
            .filter(|h| h.kind == SubshapeKind::Edge || h.planar)
            .map(ModelHit::Pick),
        PickMode::Regions => region_hit(sketches, camera, position, bounds)
            .map(|(_, sketch, region)| ModelHit::Region(sketch, region)),
        PickMode::Curves => curve_hit(sketches, camera, position, bounds)
            .map(|(sketch, entity)| ModelHit::Curve(sketch, entity)),
        PickMode::Points => {
            if let Some((sketch, point)) = point_hit(sketches, camera, position, bounds) {
                return Some(ModelHit::Point(PointPick::Sketch { sketch, point }));
            }
            let hit = topo().filter(|h| h.kind == SubshapeKind::Face && h.planar)?;
            let ray = screen_ray(camera, position, bounds);
            let at = ray.origin + ray.dir * hit.t;
            Some(ModelHit::Point(PointPick::Face {
                at: [f64::from(at.x), f64::from(at.y), f64::from(at.z)],
                face: selected_pick(hit),
            }))
        }
        PickMode::Snaps => {
            // Joints place inserted parts, so snaps skip the filter below.
            let near = |at: glam::Vec3| {
                to_screen(camera, bounds, at).map_or(f32::INFINITY, |p| {
                    p.distance(glam::Vec2::new(position.x, position.y))
                })
            };
            return snap_at(mesh, camera, position, bounds, clip, near).map(ModelHit::Snap);
        }
        PickMode::Measure => {
            let hit = topo()?;
            let near = |at: glam::Vec3| {
                to_screen(camera, bounds, at).map_or(f32::INFINITY, |p| {
                    p.distance(glam::Vec2::new(position.x, position.y))
                })
            };
            return Some(
                snap_of(mesh, &hit, near)
                    .filter(|snap| near(snap.point.at) <= SNAP_MARKER_PX)
                    .map_or(ModelHit::Pick(hit), ModelHit::Snap),
            );
        }
        PickMode::Normal | PickMode::Profiles => {
            let profiles = state.pick_mode == PickMode::Profiles;
            let hit = topo();
            // Profiles take faces only, so an edge under the cursor yields its face.
            let hit = if profiles {
                hit.filter(|h| h.kind == SubshapeKind::Face)
                    .or_else(|| face_hit(mesh, &screen_ray(camera, position, bounds), clip))
            } else {
                hit
            };
            match region_hit(sketches, camera, position, bounds) {
                Some((t, sketch, region))
                    if hit.as_ref().is_none_or(|h| {
                        h.kind == SubshapeKind::Face && t <= 1e-3f32.mul_add(h.t.max(1.0), h.t)
                    }) =>
                {
                    Some(ModelHit::Region(sketch, region))
                }
                _ => hit.filter(|h| !profiles || h.planar).map(ModelHit::Pick),
            }
        }
    };
    // Features only take the own body, so inserted documents block picks without being
    // picked, except in plain selection where a picked insert can be moved.
    if state.pick_mode == PickMode::Normal && state.last_active_sketch.is_none() {
        return hit;
    }
    hit.filter(|hit| match hit {
        ModelHit::Pick(pick) => pick.name.tag != NameTag::Inserted,
        ModelHit::Point(PointPick::Face { face, .. }) => face.name.tag != NameTag::Inserted,
        _ => true,
    })
}

/// The snap of the face under the cursor, else of the nearest edge off the model.
fn snap_at(
    mesh: &RichMesh,
    camera: &super::camera::Camera,
    position: iced::Point,
    bounds: iced::Rectangle,
    clip: Option<super::section::ClipPlane>,
    near: impl Fn(glam::Vec3) -> f32,
) -> Option<SnapPick> {
    use modeling_module::topo::name::SubshapeKind;
    let Some(hit) = face_hit(mesh, &screen_ray(camera, position, bounds), clip) else {
        let hit =
            pick(mesh, camera, position, bounds, clip).filter(|h| h.kind == SubshapeKind::Edge)?;
        return snap_of(mesh, &hit, near);
    };
    let face = mesh
        .faces
        .iter()
        .find(|f| f.name == hit.name && f.fingerprint == hit.fingerprint)?;
    face_snaps(mesh, face)
        .into_iter()
        .min_by(|a, b| near(a.point.at).total_cmp(&near(b.point.at)))
        .filter(|s| near(s.point.at) <= SNAP_MARKER_PX)
        .or_else(|| snap_of(mesh, &hit, &near))
}

/// The snap of the picked edge nearest the cursor, as `near` measures it,
/// or the center of the picked face.
fn snap_of(
    mesh: &RichMesh,
    hit: &super::picking::PickHit,
    near: impl Fn(glam::Vec3) -> f32,
) -> Option<SnapPick> {
    use modeling_module::topo::name::SubshapeKind;
    let nearest = |snaps: Vec<SnapPick>| {
        snaps
            .into_iter()
            .min_by(|a, b| near(a.point.at).total_cmp(&near(b.point.at)))
    };
    if hit.kind == SubshapeKind::Edge {
        let edge = mesh
            .edges
            .iter()
            .find(|e| e.name == hit.name && e.fingerprint == hit.fingerprint)?;
        return nearest(edge_snaps_of(edge, None));
    }
    let face = mesh
        .faces
        .iter()
        .find(|f| f.name == hit.name && f.fingerprint == hit.fingerprint)?;
    let snaps = face_snaps(mesh, face);
    snaps
        .iter()
        .find(|s| s.point.kind == SnapKind::FaceCenter)
        .cloned()
        .or_else(|| nearest(snaps))
}

/// Snaps a face offers, only its circle centers when it is curved.
fn face_snaps(mesh: &RichMesh, face: &PickableFace) -> Vec<SnapPick> {
    use modeling_module::topo::name::SubshapeKind;
    let pick = SelectedPick {
        name: face.name.clone(),
        kind: SubshapeKind::Face,
        fingerprint: face.fingerprint,
        planar: face.planar,
    };
    let on = face.planar.then(|| pick.clone());
    face.snap
        .map(|point| SnapPick {
            pick,
            point,
            on: None,
        })
        .into_iter()
        .chain(
            mesh.edges
                .iter()
                .filter(|e| face.edges.contains(&e.name))
                .flat_map(|e| edge_snaps_of(e, on.as_ref())),
        )
        .filter(|s| face.planar || s.point.kind == SnapKind::CircleCenter)
        .collect()
}

fn edge_snaps_of(edge: &PickableEdge, on: Option<&SelectedPick>) -> Vec<SnapPick> {
    use modeling_module::topo::name::SubshapeKind;
    edge.snaps
        .iter()
        .map(|&point| SnapPick {
            pick: SelectedPick {
                name: edge.name.clone(),
                kind: SubshapeKind::Edge,
                fingerprint: edge.fingerprint,
                planar: true,
            },
            point,
            on: on.cloned(),
        })
        .collect()
}

/// The model edge or planar face the Project tool would project.
fn project_hit(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<super::picking::PickHit> {
    let clip = state.section.as_ref().and_then(|s| s.clip(mesh));
    pick(mesh, &state.camera, position, bounds, clip).filter(|hit| hit.planar)
}

fn selected_pick(hit: super::picking::PickHit) -> SelectedPick {
    SelectedPick {
        name: hit.name,
        kind: hit.kind,
        fingerprint: hit.fingerprint,
        planar: hit.planar,
    }
}

/// Model-mode hover: what a click would pick right now.
fn model_hover(
    state: &mut ModelingViewportState,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) {
    state.hovered = None;
    state.hovered_region = None;
    state.hovered_curve = None;
    state.hovered_snap = None;
    state.snap_candidates = if state.pick_mode == PickMode::Snaps {
        let clip = state.section.as_ref().and_then(|s| s.clip(mesh));
        face_hit(mesh, &screen_ray(&state.camera, position, bounds), clip)
            .and_then(|hit| {
                mesh.faces
                    .iter()
                    .find(|f| f.name == hit.name && f.fingerprint == hit.fingerprint)
            })
            .map(|face| face_snaps(mesh, face).iter().map(|s| s.point.at).collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    match model_hit(state, sketches, mesh, position, bounds) {
        Some(ModelHit::Pick(hit)) => state.hovered = Some(hit.name),
        Some(ModelHit::Region(sketch, region)) => {
            state.hovered_region = Some((sketch, region.boundary));
        }
        Some(ModelHit::Curve(sketch, entity)) => state.hovered_curve = Some((sketch, entity)),
        Some(ModelHit::Point(PointPick::Face { face, .. })) => state.hovered = Some(face.name),
        Some(ModelHit::Snap(SnapPick { pick, point, .. })) => {
            let near = to_screen(&state.camera, bounds, point.at).is_some_and(|p| {
                p.distance(glam::Vec2::new(position.x, position.y)) <= SNAP_MARKER_PX
            });
            state.hovered = Some(pick.name);
            state.hovered_snap = Some((point, near));
        }
        Some(ModelHit::Point(PointPick::Sketch { .. })) | None => {}
    }
}

/// A stationary model-mode click toggles the pick under the cursor, and a
/// miss clears the selection outside a pick mode.
fn toggle_model_pick(
    state: &mut ModelingViewportState,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    match model_hit(state, sketches, mesh, state.cursor_position, bounds) {
        Some(ModelHit::Pick(hit)) if state.part_click_target(&hit.name).is_some() => {
            state.selected.clear();
            state.selected_part = Some(hit.name.step);
        }
        Some(ModelHit::Pick(hit)) => {
            state.selected_part = None;
            // Picks seeded from stored references differ in details, the
            // name identifies them.
            let entry = selected_pick(hit);
            if let Some(existing) = state
                .selected
                .iter()
                .find(|p| p.name == entry.name)
                .cloned()
            {
                state.selected.remove(&existing);
            } else {
                state.selected.insert(entry);
            }
        }
        Some(ModelHit::Region(sketch, region)) => {
            if let Some(index) = state
                .picked_regions
                .iter()
                .position(|(s, r)| *s == sketch && r.key == region.key)
            {
                state.picked_regions.remove(index);
            } else {
                state.picked_regions.push((sketch, region));
            }
        }
        Some(ModelHit::Curve(sketch, entity)) => {
            if let Some(index) = state
                .picked_curves
                .iter()
                .position(|c| *c == (sketch, entity))
            {
                state.picked_curves.remove(index);
            } else {
                state.picked_curves.push((sketch, entity));
            }
        }
        Some(ModelHit::Snap(snap)) => {
            if let Some(index) = state
                .picked_snaps
                .iter()
                .position(|s| s.pick.name == snap.pick.name && s.point.kind == snap.point.kind)
            {
                state.picked_snaps.remove(index);
            } else {
                state.picked_snaps.push(snap);
            }
        }
        Some(ModelHit::Point(point)) => {
            let (camera, cursor) = (&state.camera, state.cursor_position);
            let same = |p: &PointPick| match (p, &point) {
                (PointPick::Sketch { point: a, .. }, PointPick::Sketch { point: b, .. }) => a == b,
                (PointPick::Face { at, .. }, PointPick::Face { .. }) => {
                    near_cursor(camera, bounds, cursor, *at)
                }
                _ => false,
            };
            if let Some(index) = state.picked_points.iter().position(same) {
                state.picked_points.remove(index);
            } else {
                state.picked_points.push(point);
            }
        }
        None => {
            if state.pick_mode == PickMode::Normal {
                state.selected.clear();
                state.selected_part = None;
                state.picked_regions.clear();
            } else if state.pick_mode == PickMode::Measure {
                state.selected.clear();
                state.picked_snaps.clear();
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitStateNode {}

#[node(InitStateNode)]
fn run(&self) -> ModelingViewportState {
    ModelingViewportState::default()
}
