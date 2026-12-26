//! A build slower than a frame keeps the mesh the view shows until it lands.

use computegraph::{ComputationCache, ComputationContext, ComputationOptions, ComputeGraph};
use iced::widget::shader::Program;
use iced::{mouse, Point, Rectangle};
use materials::{Choice, MaterialDraft, Previewed};
use model_cache::{Background, ModelCache};
use model_mesh::mesh_cache::SharedModel;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::import::{FileFormat, Import};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, SetBodyMaterial};
use modeling_module::session_data::SessionChange;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::scene_nodes::{
    rich_mesh, MaterialPreview, MeshingNode, ModelNode, RichMesh, SceneGeometry, SceneGeometryNode,
    SceneMaterials, SceneMaterialsNode,
};
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::{ModelingViewportPlugin, SharedCache};
use project::{
    Attachment, ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView, TrackedProjectView,
};
use std::sync::{Arc, Mutex};
use uuid::Uuid;
use viewport::ProjectState;

#[path = "../../occara/tests/common/styled.rs"]
mod styled;
use styled::Styled;

/// Holds the builds it is given until the test runs them.
#[derive(Default)]
struct Queue(Mutex<Vec<Box<dyn FnOnce() + Send>>>);

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

impl Background for Queue {
    fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
        self.0.lock().unwrap().push(build);
    }

    fn landed(&self) {}
}

impl Queue {
    fn run(&self) {
        while let Some(build) = self.0.lock().unwrap().pop() {
            build();
        }
    }
}

struct Part {
    reg: ModuleRegistry,
    project: Project,
    data: DataId,
}

impl Part {
    fn new() -> Self {
        let reg = modules::registry();
        let mut project = Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let data = view
            .create_document::<ModelingModule>(&mut cb, "/part".try_into().unwrap())
            .primary;
        project.apply_changes(cb, &reg).unwrap();
        Self { reg, project, data }
    }

    fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    fn write(&mut self, plan: impl FnOnce(&ProjectView, &mut ChangeBuilder)) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&*view);
        plan(&view, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// Changes `material` of the project's library.
    fn edit(&mut self, material: Uuid, change: materials::MaterialChange) {
        let library = materials::library_id(&self.project);
        self.write(|view, cb| {
            materials::plan_edit(view, library, material, change, cb).unwrap();
        });
    }

    fn step(&mut self, id: u128, operation: ModelingOperation) {
        let view = self.view();
        let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let mut cb = ChangeBuilder::from(&part);
        part.apply_persistent(
            ModelingTransaction::Create(Create {
                id: Uuid::from_u128(id),
                before: None,
                name: format!("Step {id}"),
                operation,
                part_number: None,
                joins_touching: true,
                folder: None,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn session(&mut self, change: SessionChange) {
        let view = self.view();
        let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let mut cb = ChangeBuilder::from(&part);
        part.apply_session(change, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// Adds a unit cube with its corner at (`x0`, 0, 0) as steps `step` and `step + 1`.
    fn cube(&mut self, x0: f64, step: u128) {
        let ids = step * 100;
        let corners = [(x0, 0.0), (x0 + 1.0, 0.0), (x0 + 1.0, 1.0), (x0, 1.0)];
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: (0..4u128)
                .map(|i| {
                    let (x, y) = corners[i as usize];
                    let pos = Point2D::new(x, y);
                    (Uuid::from_u128(ids + i), SketchPoint { pos, fixed: false })
                })
                .collect(),
            entities: (0..4u128)
                .map(|i| {
                    let start = Uuid::from_u128(ids + i);
                    let end = Uuid::from_u128(ids + (i + 1) % 4);
                    (
                        Uuid::from_u128(ids + 10 + i),
                        SketchEntity::Line { start, end },
                    )
                })
                .collect(),
            ..Sketch::default()
        };
        self.step(step, ModelingOperation::Sketch(sketch));
        self.step(
            step + 1,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(step),
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        );
    }
}

/// The model, meshing and geometry nodes of a part's view, computed frame by frame.
struct View {
    graph: ComputeGraph,
    geometry: computegraph::OutputPort<SceneGeometry>,
    materials: computegraph::OutputPort<SceneMaterials>,
    settled: computegraph::OutputPort<SharedModel>,
    cache: ComputationCache,
}

/// What a renderer keys its work on in one frame.
#[derive(Debug, PartialEq)]
struct Drawn {
    world: Uuid,
    source: Uuid,
    /// The base color of each body, `None` for the default look.
    colors: Vec<Option<[f64; 3]>>,
    revision: scene::Revision,
}

impl View {
    fn new(data: DataId, models: &Arc<ModelCache>) -> Self {
        let mut graph = ComputeGraph::new();
        let cache = SharedCache(Arc::clone(models));
        let model = graph
            .add_node(
                ModelNode {
                    data_uuid: data,
                    cache: cache.clone(),
                    hosting: None,
                    in_place: None,
                },
                "model".to_string(),
            )
            .unwrap();
        let meshing = graph
            .add_node(MeshingNode { cache }, "meshing".to_string())
            .unwrap();
        let geometry = graph
            .add_node(SceneGeometryNode {}, "geometry".to_string())
            .unwrap();
        graph
            .connect(model.output(), meshing.input_model())
            .unwrap();
        graph
            .connect(meshing.output(), geometry.input_mesh())
            .unwrap();
        let materials = graph
            .add_node(
                SceneMaterialsNode { data_uuid: data },
                "materials".to_string(),
            )
            .unwrap();
        graph
            .connect(meshing.output(), materials.input_mesh())
            .unwrap();
        graph
            .connect(geometry.output(), materials.input_geometry())
            .unwrap();
        Self {
            graph,
            geometry: geometry.output(),
            materials: materials.output(),
            settled: model.output(),
            cache: ComputationCache::new(),
        }
    }

    /// Computes a frame of `view` as the `version`th state of the project, and whether its model settled.
    fn frame(&mut self, view: &Arc<ProjectView>, version: u64) -> (Drawn, bool) {
        let mut context = ComputationContext::new();
        let view = Arc::clone(view);
        context.set_fallback_generator(move |_| {
            let view = TrackedProjectView::new(Arc::clone(&view)).0;
            (ProjectState::new(view), version)
        });
        let options = ComputationOptions {
            context: Some(&context),
        };
        let settled = self
            .graph
            .compute_with(self.settled.clone(), &options, Some(&mut self.cache))
            .unwrap()
            .1;
        let geometry = self
            .graph
            .compute_with(self.geometry.clone(), &options, Some(&mut self.cache))
            .unwrap();
        let materials = self
            .graph
            .compute_with(self.materials.clone(), &options, Some(&mut self.cache))
            .unwrap();
        let scene = scene::Scene {
            geometry: Arc::clone(&geometry.0),
            materials: Arc::clone(&materials.0),
            clip: scene::Clip::default(),
            view: scene::View {
                eye: glam::Vec3::new(10.0, -10.0, 10.0),
                front: glam::Vec3::new(-1.0, 1.0, -1.0).normalize(),
                up: glam::Vec3::new(-1.0, 1.0, 2.0).normalize(),
                projection: scene::Projection::Perspective { fov: 0.8 },
                near: 0.1,
                far: 100.0,
                lens_shift: glam::Vec2::ZERO,
            },
            backdrop: None,
            light: glam::DQuat::IDENTITY,
        };
        let drawn = Drawn {
            world: geometry.0.id(),
            source: geometry.0.meshes()[0].id(),
            colors: scene
                .materials
                .iter()
                .map(|slot| slot.as_ref().map(|m| m.look.base_color))
                .collect(),
            revision: scene.revision(),
        };
        (drawn, settled)
    }
}

#[test]
fn a_slow_build_keeps_the_shown_mesh_until_its_model_lands() {
    let mut part = Part::new();
    part.cube(0.0, 1);
    let queue = Arc::new(Queue::default());
    let models = Arc::new(ModelCache::in_background(modules::kinds(), queue.clone()));
    let mut view = View::new(part.data, &models);

    let (before, settled) = view.frame(&part.view(), 1);
    assert!(settled, "the first build runs at once");

    part.cube(3.0, 3);
    let edited = part.view();
    let (building, settled) = view.frame(&edited, 2);
    assert!(!settled, "the build of the edit runs away");
    assert_eq!(
        building, before,
        "the model standing in keeps its mesh, source mesh and revision"
    );

    queue.run();
    let (landed, settled) = view.frame(&edited, 3);
    assert!(settled, "the build of the edit landed");
    assert_ne!(landed.world, before.world, "the landed model is meshed");
    assert_ne!(landed.source, before.source);
    assert_ne!(landed.revision, before.revision);

    let (again, _) = view.frame(&edited, 4);
    assert_eq!(again, landed, "a settled model is meshed once");
}

/// Item 5 of the acceptance in `docs/specs/materials.md` for the view.
#[test]
fn a_material_changes_the_colors_at_once_and_meshes_nothing() {
    let mut part = Part::new();
    part.cube(0.0, 1);
    let queue = Arc::new(Queue::default());
    let models = Arc::new(ModelCache::in_background(modules::kinds(), queue.clone()));
    let mut view = View::new(part.data, &models);
    let (plain, _) = view.frame(&part.view(), 1);
    assert_eq!(plain.colors, [None]);

    let data = part.data;
    let body = models.built(&part.view(), data).unwrap().bodies[0]
        .id
        .clone();
    let pla = materials::built_in_named("PLA").unwrap();
    let library = materials::library_id(&part.project);
    part.write(|view, cb| {
        materials::plan_use(view, library, pla.id, cb).unwrap();
        view.open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .apply_persistent(
                ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
                    id: body,
                    material: Some(pla.id),
                }),
                cb,
            );
    });
    let (assigned, settled) = view.frame(&part.view(), 2);
    assert!(settled && queue.0.lock().unwrap().is_empty());
    assert_eq!(assigned.colors, [Some(pla.base_color)]);
    assert_eq!(
        (assigned.world, assigned.source),
        (plain.world, plain.source)
    );
    assert_ne!(assigned.revision, plain.revision);

    let density = materials::MaterialChange::SetDensity(Some(1000.0));
    part.edit(pla.id, density);
    assert_eq!(view.frame(&part.view(), 3).0, assigned);

    part.cube(3.0, 3);
    let red = [1.0, 0.0, 0.0];
    part.edit(pla.id, materials::MaterialChange::SetBaseColor(red));
    let edited = part.view();
    let (building, settled) = view.frame(&edited, 4);
    assert!(!settled);
    assert_eq!(
        building.colors,
        [Some(red)],
        "the mesh standing in recolors"
    );
    assert_eq!(building.world, plain.world);
    queue.run();
    let (landed, _) = view.frame(&edited, 5);
    assert_eq!(landed.colors, [Some(red), None]);
}

#[test]
fn a_previewed_material_draws_on_the_model_it_was_made_for_alone() {
    let mut part = Part::new();
    part.cube(0.0, 1);
    let models = ModelCache::new(modules::kinds());
    let shown = SharedModel(models.built(&part.view(), part.data).unwrap(), true);
    let mut draft = MaterialDraft::of(vec![shown.0.bodies[0].id.clone()]);
    let pla = materials::built_in_named("PLA").unwrap();
    draft.choose(Choice::Material(pla.id));
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data).unwrap();
    let preview = draft.preview(None, part.data, data.persistent, &shown.0);
    let source = Previewed {
        source: &*view,
        preview: Some(&preview),
    };
    let preview = MaterialPreview::of(&source, part.data, &shown);
    let mesh_of = |model: &SharedModel| RichMesh {
        model: Some(model.clone()),
        ..rich_mesh(&model.0)
    };
    let stored = SceneMaterials(vec![None].into());
    let drawn = stored.previewing(Some(&preview), &mesh_of(&shown));
    let colors: Vec<_> = drawn
        .iter()
        .map(|slot| slot.as_ref().map(|m| m.look.base_color))
        .collect();
    assert_eq!(colors, [Some(pla.base_color)]);
    assert_eq!(stored.previewing(None, &mesh_of(&shown)), &stored.0);

    part.cube(3.0, 3);
    let rebuilt = SharedModel(models.built(&part.view(), part.data).unwrap(), true);
    let stored = SceneMaterials(vec![None, None].into());
    let drawn = stored.previewing(Some(&preview), &mesh_of(&rebuilt));
    assert_eq!(drawn, &stored.0);
}

/// The colors of an imported file reach the slots both renderers draw from
/// (`docs/specs/materials.md` section 1, Import).
#[test]
fn the_slots_of_imported_bodies_hold_the_color_of_their_file() {
    const GREEN: [u8; 3] = [0, 160, 80];
    let mut file = Styled::new(include_bytes!("../../occara/tests/data/bracket.step").to_vec());
    let plate = file.all("MANIFOLD_SOLID_BREP").remove(0);
    file.color(&plate, GREEN);
    let mut part = Part::new();
    let data = part.data;
    part.write(|view, cb| {
        let attachment = cb.add_shared_attachment(Arc::new(Attachment::new(file.text.into())));
        let import = Import {
            attachment,
            file_name: "bracket.step".into(),
            placed_as_written: true,
            part: None,
            format: FileFormat::Step,
            names: None,
        };
        let step = Create {
            id: Uuid::from_u128(1),
            before: None,
            folder: None,
            name: "bracket.step".into(),
            operation: ModelingOperation::Import(import),
            part_number: None,
            joins_touching: true,
        };
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        part.apply_persistent(ModelingTransaction::Create(step), cb);
    });
    let models = Arc::new(ModelCache::new(modules::kinds()));
    let mut shown = View::new(data, &models);
    let (drawn, _) = shown.frame(&part.view(), 1);
    let codes: Vec<_> = drawn
        .colors
        .iter()
        .map(|color| color.map(materials::srgb8))
        .collect();
    assert_eq!(codes, [Some(GREEN), None, None], "the pins have no color");
}

const WINDOW: Rectangle = Rectangle {
    x: 0.0,
    y: 0.0,
    width: 1200.0,
    height: 800.0,
};

fn feed(viewport: &viewport::Viewport, event: &iced::Event) {
    let cursor = mouse::Cursor::Available(Point::new(600.0, 400.0));
    let _ = viewport.program(()).update(&mut (), event, WINDOW, cursor);
}

/// Draws a few seconds of frames, so a moving camera arrives.
fn redraw(viewport: &viewport::Viewport) {
    let start = iced::time::Instant::now();
    for second in 0..4 {
        let at = start + std::time::Duration::from_secs(second);
        feed(
            viewport,
            &iced::Event::Window(iced::window::Event::RedrawRequested(at)),
        );
    }
}

/// Whether the camera shows the point (`x`, 0, 0).
fn shows(viewport: &viewport::Viewport, x: f64) -> bool {
    let state: Arc<ModelingViewportState> = viewport.state.plugin_state().expect("the view drew");
    assert!(state.view.view_animation.is_none(), "the camera arrived");
    state
        .view
        .camera
        .world_to_screen([x, 0.0, 0.0], WINDOW)
        .is_some_and(|at| WINDOW.contains(at))
}

/// The view of a part whose new sketch 200 mm beside its cube was just finished, with the build
/// of that sketch waiting in the queue.
fn finished_a_far_sketch() -> (Part, viewport::Viewport, Arc<Queue>) {
    let mut part = Part::new();
    part.cube(0.0, 1);
    let queue = Arc::new(Queue::default());
    let models = Arc::new(ModelCache::in_background(modules::kinds(), queue.clone()));
    let mut viewport = viewport::Viewport::new(part.view());
    let plugin = ModelingViewportPlugin {
        data_uuid: part.data,
        cache: SharedCache(models),
        embedding: workspace::Embedding::default(),
    };
    viewport
        .pipeline
        .add_dynamic_plugin(viewport::DynamicViewportPlugin::new(plugin.into()).unwrap())
        .unwrap();
    redraw(&viewport);
    viewport
        .state
        .with_plugin_state_mut(ModelingViewportState::fit_all);
    part.session(SessionChange::EnterSketch(Uuid::from_u128(1)));
    viewport.update(part.view());
    redraw(&viewport);

    part.cube(200.0, 3);
    part.session(SessionChange::LeaveSketch);
    viewport.update(part.view());
    redraw(&viewport);
    assert!(!queue.0.lock().unwrap().is_empty(), "the sketch builds");
    (part, viewport, queue)
}

/// Runs the builds and refreshes the view, as the app does when one lands.
fn land(part: &Part, viewport: &mut viewport::Viewport, queue: &Queue) {
    queue.run();
    viewport.update(part.view());
    redraw(viewport);
}

#[test]
fn finishing_a_sketch_frames_it_once_its_model_lands() {
    let (part, mut viewport, queue) = finished_a_far_sketch();
    assert!(!shows(&viewport, 200.0), "nothing to frame yet");
    land(&part, &mut viewport, &queue);
    assert!(shows(&viewport, 0.0));
    assert!(shows(&viewport, 200.0));
}

#[test]
fn a_scroll_before_the_model_of_a_finished_sketch_lands_keeps_the_view() {
    let (part, mut viewport, queue) = finished_a_far_sketch();
    let delta = mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 };
    feed(
        &viewport,
        &iced::Event::Mouse(mouse::Event::WheelScrolled { delta }),
    );
    land(&part, &mut viewport, &queue);
    assert!(!shows(&viewport, 200.0));
}
