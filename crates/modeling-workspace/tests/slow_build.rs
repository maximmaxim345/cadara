//! A build slower than a frame keeps the mesh the view shows until it lands.

use computegraph::{ComputationCache, ComputationContext, ComputationOptions, ComputeGraph};
use model_cache::{Background, ModelCache};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::scene_nodes::{
    MeshingNode, ModelNode, SceneGeometry, SceneGeometryNode,
};
use modeling_workspace::viewport::SharedCache;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView, TrackedProjectView};
use std::sync::{Arc, Mutex};
use uuid::Uuid;
use viewport::ProjectState;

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
            }),
            &mut cb,
        );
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
    settled: computegraph::OutputPort<model_mesh::mesh_cache::SharedModel>,
    cache: ComputationCache,
}

/// What a renderer keys its work on in one frame.
#[derive(Debug, PartialEq)]
struct Drawn {
    world: Uuid,
    source: Uuid,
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
        Self {
            graph,
            geometry: geometry.output(),
            settled: model.output(),
            cache: ComputationCache::new(),
        }
    }

    /// Computes a frame of `view` as the `version`th state of the project, and whether its model settled.
    fn frame(&mut self, view: &Arc<ProjectView>, version: u64) -> (Drawn, bool) {
        let mut context = ComputationContext::new();
        let view = Arc::clone(view);
        context.set_fallback_generator(move |_| {
            ProjectState::Valid(TrackedProjectView::new(Arc::clone(&view)).0, version)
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
        let scene = scene::Scene {
            geometry: Arc::clone(&geometry.geometry),
            materials: Arc::clone(&geometry.materials),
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
            world: geometry.geometry.id(),
            source: geometry.geometry.meshes()[0].id(),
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
