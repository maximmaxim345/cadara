//! What the view draws of the drafts others in a live session have open, and what it leaves alone.

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::session::{self, AssemblySession, DraftItem};
use assembly_module::{shared_data, AssemblyModule};
use computegraph::{ComputationCache, ComputationContext, ComputationOptions, ComputeGraph};
use iced::widget::shader::Program;
use iced::{mouse, Point, Rectangle};
use model_cache::ModelCache;
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, Step};
use modeling_module::placement::Placement;
use modeling_module::session_data::{Draft, DraftOrigin};
use modeling_module::shared_data::{OthersDraft, SharedChange};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::others_drafts::{OthersDraftsNode, OthersGhostNode};
use modeling_workspace::viewport::overlays::OthersGhost;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::{ModelingViewportPlugin, SharedCache};
use module::DataSection;
use project::{ChangeBuilder, DataId, Project, ProjectView, TrackedProjectView};
use std::sync::Arc;
use uuid::Uuid;
use viewport::ProjectState;

/// The outline of a square of `size` with its corner at (`x`, 0).
fn square(id: u128, x: f64, size: f64) -> ModelingOperation {
    let corners = [(x, 0.0), (x + size, 0.0), (x + size, size), (x, size)];
    let id = |n: usize| Uuid::from_u128(id * 100 + n as u128);
    let point = |(n, (x, y)): (usize, (f64, f64))| {
        let pos = Point2D::new(x, y);
        (id(n), SketchPoint { pos, fixed: false })
    };
    let line = |n: usize| {
        let (start, end) = (id(n), id((n + 1) % 4));
        (id(10 + n), SketchEntity::Line { start, end })
    };
    ModelingOperation::Sketch(Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners.into_iter().enumerate().map(point).collect(),
        entities: (0..4).map(line).collect(),
        ..Sketch::default()
    })
}

fn extrude(sketch: u128, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// A part with a block of 60 by 60 by 10 and the sketches 3 and 4 of squares beside it, in which
/// others have `drafts` open.
fn part(drafts: &[(u128, ModelingOperation)]) -> (Arc<ProjectView>, DataId) {
    let (project, id) = part_in_project(drafts);
    let view = project.create_view(&modules::registry()).unwrap();
    (Arc::new(view), id)
}

fn part_in_project(drafts: &[(u128, ModelingOperation)]) -> (Project, DataId) {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let mut doc = view.create_document::<ModelingModule>(&mut cb, "/part".try_into().unwrap());
    let id = doc.primary;
    let mut data = doc.primary_data::<ModelingModule>();
    let steps = [
        (1, square(1, 0.0, 60.0)),
        (2, extrude(1, 10.0)),
        (3, square(3, 100.0, 5.0)),
        (4, square(4, 200.0, 5.0)),
    ];
    for (id, operation) in steps {
        data.apply_persistent(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: format!("Step {id}"),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut step = view.open_data_by_id::<ModelingModule>(id).unwrap();
    let mut drafted = step.persistent.steps()[0].clone();
    let mut shown = std::collections::BTreeMap::new();
    for (n, operation) in drafts {
        drafted.id = Uuid::from_u128(*n);
        drafted.operation = operation.clone();
        shown.insert(drafted.id, others(drafted.clone()));
    }
    let mut cb = ChangeBuilder::from(&view);
    step = view.open_data_by_id::<ModelingModule>(id).unwrap();
    step.apply_shared(SharedChange::ShowDrafts(shown), &mut cb);
    project.apply_changes(cb, &reg).unwrap();
    (project, id)
}

/// An assembly with the block of [`part`] twice, the second one at x 100, which somebody else drags to x 300.
fn assembly() -> (Arc<ProjectView>, DataId) {
    let reg = modules::registry();
    let (mut project, source) = part_in_project(&[]);
    let instance = |id, x| Instance {
        id: Uuid::from_u128(id),
        source,
        target: InstanceTarget::Whole,
        name: String::new(),
        number: 1,
        placement: Placement {
            translation: [x, 0.0, 0.0],
            rotation_deg: [0.0; 3],
        },
        grounded: false,
        expressions: Default::default(),
        overrides: Default::default(),
        flexible: None,
        origin: None,
    };
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let mut doc = view.create_document::<AssemblyModule>(&mut cb, "/both".try_into().unwrap());
    let id = doc.primary;
    let mut data = doc.primary_data::<AssemblyModule>();
    for (n, x) in [(1, 0.0), (2, 100.0)] {
        data.apply_persistent(AssemblyTransaction::AddInstance(instance(n, x)));
    }
    let mut session = AssemblySession::default();
    let dragged = DraftItem::Instance(instance(2, 300.0));
    session.apply(session::SessionChange::Drag(vec![dragged]));
    let draft = shared_data::OthersDraft::of(&session).unwrap();
    let drafts = [(Uuid::from_u128(11), draft)].into();
    data.apply_shared(shared_data::SharedChange::ShowDrafts(drafts));
    project.apply_changes(cb, &reg).unwrap();
    (Arc::new(project.create_view(&reg).unwrap()), id)
}

fn others(item: Step) -> OthersDraft {
    OthersDraft::from(&Draft {
        item,
        origin: DraftOrigin::New(None),
        preview: true,
        history: vec![],
        redo: vec![],
    })
}

fn cache() -> SharedCache {
    SharedCache(Arc::new(ModelCache::new(modules::kinds())))
}

fn ghost(part: (Arc<ProjectView>, DataId)) -> OthersGhost {
    ghost_in(&cache(), part)
}

fn ghost_in(cache: &SharedCache, (view, data): (Arc<ProjectView>, DataId)) -> OthersGhost {
    let mut graph = ComputeGraph::new();
    let drafts = OthersDraftsNode {
        data_uuid: data,
        cache: cache.clone(),
    };
    let drafts = graph.add_node(drafts, "drafts".to_string()).unwrap();
    let ghost = OthersGhostNode {
        cache: cache.clone(),
    };
    let ghost = graph.add_node(ghost, "ghost".to_string()).unwrap();
    graph
        .connect(drafts.output(), ghost.input_drafts())
        .unwrap();
    let mut context = ComputationContext::new();
    context.set_fallback_generator(move |_| {
        let view = TrackedProjectView::new(Arc::clone(&view)).0;
        (ProjectState::new(view), 1)
    });
    let options = ComputationOptions {
        context: Some(&context),
    };
    let mut cache = ComputationCache::new();
    graph
        .compute_with(ghost.output(), &options, Some(&mut cache))
        .unwrap()
}

#[test]
fn every_draft_draws_where_it_is() {
    let drafts = [
        (11, extrude(3, 7.0)),
        (12, extrude(4, 3.0)),
        (13, square(13, 300.0, 5.0)),
    ];
    let ghost = ghost(part(&drafts)).0.unwrap();
    let (blocks, triangles) = (&ghost.mesh.vertices, &ghost.mesh.indices);
    assert_eq!(triangles.len(), 2 * 12 * 3);
    let mut tops = [0.0_f32; 2];
    for triangle in triangles.as_chunks::<3>().0 {
        let corners = triangle.map(|n| blocks[n as usize]);
        let of = usize::from(corners[0].x > 150.0);
        let left = [100.0, 200.0][of];
        for corner in corners {
            assert!((left - 1e-3..=left + 5.001).contains(&corner.x));
            tops[of] = tops[of].max(corner.z);
        }
    }
    assert!((tops[0] - 7.0).abs() < 1e-3 && (tops[1] - 3.0).abs() < 1e-3);

    // The curves of the sketch lie a little above its plane.
    let drawn = ghost.edges.iter();
    let sketched = drawn.filter(|edge| edge.iter().all(|p| p.x > 299.0));
    assert_eq!(sketched.count(), 4);
    assert_eq!(ghost.edges.len(), 2 * 12 + 4);
}

#[test]
fn a_draft_in_an_assembly_draws_the_part_it_moves_where_it_goes() {
    let ghost = ghost(assembly()).0.unwrap();
    assert_eq!(ghost.mesh.indices.len(), 12 * 3);
    assert_eq!(ghost.edges.len(), 12);
    let at = |x: f32| (299.999..=360.001).contains(&x);
    assert!(ghost.mesh.vertices.iter().all(|vertex| at(vertex.x)));
    assert!(ghost.edges.iter().flatten().all(|point| at(point.x)));
}

#[test]
fn no_draft_draws_nothing() {
    assert!(ghost(part(&[])).0.is_none());
}

#[test]
fn drafts_leave_the_meshes_of_the_user_s_own_models_alone() {
    let drafts: Vec<_> = (0..12).map(|n| (11 + n, extrude(3, 7.0))).collect();
    let (view, data) = part(&drafts);
    let cache = cache();
    let model = SharedModel(cache.0.built(&view, data).unwrap(), true);
    let own = || cache.0.attached::<MeshCache>().mesh(&model).mesh.id;
    let before = own();
    assert!(ghost_in(&cache, (view, data)).0.is_some());
    assert_eq!(own(), before);
}

const VIEW: Rectangle = Rectangle {
    x: 0.0,
    y: 0.0,
    width: 1200.0,
    height: 800.0,
};

fn feed(viewport: &viewport::Viewport, event: iced::Event, at: Point) {
    let cursor = mouse::Cursor::Available(at);
    let _ = viewport.program(()).update(&mut (), &event, VIEW, cursor);
}

/// The scene bounds, the camera a fit gives and what a click on the top of the block picks.
fn seen((view, data): (Arc<ProjectView>, DataId)) -> String {
    let mut viewport = viewport::Viewport::new(view);
    let plugin = ModelingViewportPlugin {
        data_uuid: data,
        cache: cache(),
        embedding: workspace::Embedding::default(),
    };
    let plugin = viewport::DynamicViewportPlugin::new(plugin.into()).unwrap();
    viewport.pipeline.add_dynamic_plugin(plugin).unwrap();
    let state = || {
        let state = viewport.state.plugin_state::<ModelingViewportState>();
        state.expect("the view has drawn")
    };
    let redraw = || {
        let now = iced::time::Instant::now();
        let event = iced::window::Event::RedrawRequested(now);
        feed(
            &viewport,
            iced::Event::Window(event),
            Point::new(-10.0, -10.0),
        );
    };
    redraw();
    viewport
        .state
        .with_plugin_state_mut(ModelingViewportState::fit_all);
    redraw();
    let camera = state().view.camera.clone();
    let at = camera.world_to_screen([30.0, 20.0, 10.0], VIEW).unwrap();
    for event in [
        mouse::Event::CursorMoved { position: at },
        mouse::Event::ButtonPressed(mouse::Button::Left),
        mouse::Event::ButtonReleased(mouse::Button::Left),
    ] {
        feed(&viewport, iced::Event::Mouse(event), at);
    }
    let state = state();
    assert_eq!(state.view.selected.len(), 1);
    format!(
        "{:?} {at:?} {:?}",
        state.view.scene_bounds, state.view.selected
    )
}

#[test]
fn a_draft_leaves_the_bounds_the_framing_and_picks_as_they_are() {
    // One over the block, where the click goes, and one far beside it.
    let over = ModelingOperation::clone(&extrude(1, 25.0));
    let drafts = [(11, over), (12, extrude(4, 80.0))];
    assert!(ghost(part(&drafts)).0.is_some());
    assert_eq!(seen(part(&drafts)), seen(part(&[])));
}
