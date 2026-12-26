//! The regions of shown sketches: kept while their curves stay, found away from the drawing
//! thread, and drawn and picked meanwhile.

use computegraph::{
    ComputationCache, ComputationContext, ComputationOptions, ComputeGraph, OutputPort, Spawn,
};
use iced::widget::shader::Program;
use iced::{mouse, Point, Rectangle};
use model_cache::ModelCache;
use model_mesh::mesh_cache::SharedModel;
use modeling_module::inputs::NoProject;
use modeling_module::operation::sketch::{
    compute_regions, Plane, Point2D, ResolvedFrame, Sketch, SketchChange, SketchEntity,
    SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_solve::SketchDefinition;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::profile::shown_profile;
use modeling_module::session_data::{SessionChange, SketchTool};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::sketch_overlay::{SketchDrawData, SketchOverlayNode};
use modeling_workspace::viewport::sketch_regions::{
    Fill, RegionMesh, RegionSourcesNode, SketchRegionsNode,
};
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::{ModelingViewportPlugin, SharedCache};
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView, TrackedProjectView};
use std::sync::{Arc, Mutex};
use uuid::Uuid;
use viewport::ProjectState;

/// Holds the spawned work until the test lands it.
#[derive(Default)]
struct Held(Mutex<Vec<Box<dyn FnOnce() + Send>>>);

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Held")
    }
}

impl Spawn for Held {
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) {
        self.0.lock().unwrap().push(work);
    }
}

impl Held {
    fn land(&self) {
        let held = std::mem::take(&mut *self.0.lock().unwrap());
        for work in held {
            work();
        }
    }

    fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

/// A sketch on the XY plane, ids counted from the one it starts with.
struct Draw {
    sketch: Sketch,
    next: u128,
}

impl Draw {
    fn new(first: u128) -> Self {
        Self {
            sketch: Sketch {
                plane: SketchPlane::World(Plane::XY),
                ..Sketch::default()
            },
            next: first,
        }
    }

    fn id(&mut self) -> Uuid {
        self.next += 1;
        Uuid::from_u128(self.next)
    }

    fn point(&mut self, x: f64, y: f64) -> Uuid {
        let id = self.id();
        let pos = Point2D::new(x, y);
        self.sketch
            .points
            .push((id, SketchPoint { pos, fixed: false }));
        id
    }

    fn entity(&mut self, entity: SketchEntity) -> Uuid {
        let id = self.id();
        self.sketch.entities.push((id, entity));
        id
    }

    /// A rectangle as its corners, from the lower left one counterclockwise.
    fn rectangle(&mut self, x: f64, y: f64, width: f64, height: f64) -> [Uuid; 4] {
        let corners = [
            (x, y),
            (x + width, y),
            (x + width, y + height),
            (x, y + height),
        ]
        .map(|(x, y)| self.point(x, y));
        for i in 0..4 {
            self.entity(SketchEntity::Line {
                start: corners[i],
                end: corners[(i + 1) % 4],
            });
        }
        corners
    }

    /// A circle as its center and itself.
    fn circle(&mut self, x: f64, y: f64, radius: f64) -> (Uuid, Uuid) {
        let center = self.point(x, y);
        (center, self.entity(SketchEntity::Circle { center, radius }))
    }

    /// The upper half of a circle about (`x`, `y`) with the line under it.
    fn half_disc(&mut self, x: f64, y: f64, radius: f64) {
        let [center, start, end] = [x, x + radius, x - radius].map(|x| self.point(x, y));
        self.entity(SketchEntity::Arc { center, start, end });
        self.entity(SketchEntity::Line {
            start: end,
            end: start,
        });
    }
}

struct Part {
    reg: ModuleRegistry,
    project: Project,
    data: DataId,
    version: u64,
}

fn step(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

impl Part {
    /// A part of `sketches`, as steps numbered from 1.
    fn new(sketches: Vec<Sketch>) -> Self {
        let reg = modules::registry();
        let mut project = Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let data = view
            .create_document::<ModelingModule>(&mut cb, "/part".try_into().unwrap())
            .primary;
        project.apply_changes(cb, &reg).unwrap();
        let mut part = Self {
            reg,
            project,
            data,
            version: 0,
        };
        for (sketch, id) in sketches.into_iter().zip(1..) {
            part.persistent(ModelingTransaction::Create(Create {
                id: step(id),
                before: None,
                name: format!("Sketch {id}"),
                operation: ModelingOperation::Sketch(sketch),
                part_number: None,
                folder: None,
                joins_touching: false,
            }));
        }
        part
    }

    fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    fn persistent(&mut self, transaction: ModelingTransaction) {
        let view = self.view();
        let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let mut cb = ChangeBuilder::from(&part);
        part.apply_persistent(transaction, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
        self.version += 1;
    }

    fn session(&mut self, change: SessionChange) {
        let view = self.view();
        let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let mut cb = ChangeBuilder::from(&part);
        part.apply_session(change, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
        self.version += 1;
    }

    fn edit(&mut self, id: u128, change: SketchChange) {
        self.persistent(ModelingTransaction::Edit {
            step_id: step(id),
            change: ModelingChange::Sketch(change),
        });
    }

    fn move_point(&mut self, id: u128, point: Uuid, x: f64, y: f64) {
        self.edit(
            id,
            SketchChange::MovePoint {
                id: point,
                pos: Point2D::new(x, y),
            },
        );
    }

    fn sketch(&self, id: u128) -> Sketch {
        let view = self.view();
        let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let found = part
            .persistent
            .steps()
            .iter()
            .find(|s| s.id == step(id))
            .expect("the step exists");
        let ModelingOperation::Sketch(sketch) = &found.operation else {
            panic!("step {id} is a sketch");
        };
        sketch.clone()
    }
}

/// The sketch nodes of a part's view, computed frame by frame, with the work of its regions held.
struct Frames {
    graph: ComputeGraph,
    drawn: OutputPort<SketchDrawData>,
    models: ModelCache,
    cache: ComputationCache,
    held: Arc<Held>,
}

impl Frames {
    fn new(data: DataId) -> Self {
        let cache = SharedCache(Arc::new(ModelCache::new(modules::kinds())));
        let mut graph = ComputeGraph::new();
        let sources = graph
            .add_node(RegionSourcesNode { data_uuid: data }, "sources".into())
            .unwrap();
        let regions = graph
            .add_node(
                SketchRegionsNode {
                    data_uuid: data,
                    cache,
                },
                "regions".into(),
            )
            .unwrap();
        let overlay = graph
            .add_node(SketchOverlayNode { data_uuid: data }, "overlay".into())
            .unwrap();
        graph
            .connect(sources.output(), regions.input_sources())
            .unwrap();
        graph
            .connect(regions.output(), overlay.input_regions())
            .unwrap();
        Self {
            graph,
            drawn: overlay.output(),
            models: ModelCache::new(modules::kinds()),
            cache: ComputationCache::new(),
            held: Arc::default(),
        }
    }

    fn frame(&mut self, part: &Part) -> SketchDrawData {
        let view = part.view();
        let shown = self.models.shown(&view, part.data).expect("a part builds");
        let model = SharedModel(Arc::clone(shown.model()), true);
        let mesh = Arc::new(modeling_workspace::viewport::scene_nodes::rich_mesh(
            &model.0,
        ));
        let version = part.version;
        let mut context = ComputationContext::new();
        context.set_fallback(model);
        context.set_fallback(mesh);
        context.set_fallback(SketchDefinition::default());
        context.set_fallback_generator(move |_| {
            (
                ProjectState::new(TrackedProjectView::new(Arc::clone(&view)).0),
                version,
            )
        });
        context.set_spawner(Arc::clone(&self.held) as Arc<dyn Spawn>);
        self.graph
            .compute_with(
                self.drawn.clone(),
                &ComputationOptions {
                    context: Some(&context),
                },
                Some(&mut self.cache),
            )
            .unwrap()
    }

    /// The frame drawn once every region is found.
    fn settled(&mut self, part: &Part) -> SketchDrawData {
        self.frame(part);
        self.held.land();
        self.frame(part)
    }
}

fn idle(drawn: &SketchDrawData, id: u128) -> Vec<RegionMesh> {
    drawn
        .idle_regions
        .iter()
        .filter(|(sketch, _)| *sketch == step(id))
        .map(|(_, mesh)| mesh.clone())
        .collect()
}

fn active(drawn: &SketchDrawData) -> Vec<RegionMesh> {
    let sketch = drawn.sketch.as_ref().expect("a sketch is edited");
    sketch.region_meshes.clone().expect("the sketch is simple")
}

fn area(fill: &Fill) -> f32 {
    fill.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| fill.vertices[i as usize]);
            (b - a).cross(c - a).length() / 2.0
        })
        .sum()
}

/// The box around a fill on the XY plane.
fn extent(fill: &Fill) -> [f32; 4] {
    let start = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    fill.vertices.iter().fold(start, |[x0, y0, x1, y1], p| {
        [x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)]
    })
}

fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-4)
}

/// Shapes that split, nest and cross: a plate with holes, a divided box, crossing circles, half discs.
fn shapes() -> Sketch {
    let mut draw = Draw::new(0x1000);
    draw.rectangle(0.0, 0.0, 40.0, 30.0);
    draw.circle(10.0, 10.0, 4.0);
    draw.half_disc(25.0, 10.0, 6.0);
    let [a, _, c, _] = draw.rectangle(50.0, 0.0, 20.0, 10.0);
    draw.entity(SketchEntity::Line { start: a, end: c });
    draw.circle(60.0, 30.0, 8.0);
    draw.circle(68.0, 32.0, 7.0);
    draw.sketch
}

#[test]
fn fills_are_the_triangles_of_the_faces_an_extrude_builds_from() {
    let part = Part::new(vec![shapes()]);
    let drawn = Frames::new(part.data).settled(&part);

    let sketch = part.sketch(1);
    let regions = compute_regions(
        step(1),
        &sketch,
        &ResolvedFrame::world(Plane::XY),
        &NoProject,
    )
    .unwrap();
    let fills = idle(&drawn, 1);
    assert!(regions.len() >= 8, "found {} regions", regions.len());
    assert_eq!(fills.len(), regions.len());
    for (mesh, region) in fills.iter().zip(regions) {
        assert_eq!(mesh.boundary, region.key.boundary);
        let mapped = occara::shape::Shape::from_face(&region.face)
            .mesh_mapped(0.05)
            .unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let vertices: Vec<glam::Vec3> = mapped
            .vertices()
            .iter()
            .map(|p| glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32))
            .collect();
        let indices: Vec<usize> = mesh.fill.indices.iter().map(|i| *i as usize).collect();
        assert_eq!(mesh.fill.vertices, vertices);
        assert_eq!(indices, mapped.indices());
    }
}

#[test]
fn opening_a_part_waits_for_no_region() {
    let part = Part::new(vec![shapes()]);
    let mut frames = Frames::new(part.data);
    assert!(idle(&frames.frame(&part), 1).is_empty());
    assert_eq!(frames.held.len(), 1, "the regions are found away");
    frames.held.land();
    assert!(!idle(&frames.frame(&part), 1).is_empty());
}

#[test]
fn an_edit_finds_only_the_regions_whose_curves_it_moved() {
    let mut draw = Draw::new(0x1000);
    draw.rectangle(0.0, 0.0, 10.0, 10.0);
    let moved = draw.rectangle(20.0, 0.0, 10.0, 10.0)[2];
    let mut part = Part::new(vec![draw.sketch, shapes()]);
    let mut frames = Frames::new(part.data);
    let before = frames.settled(&part);

    part.move_point(1, moved, 35.0, 15.0);
    let after = frames.settled(&part);
    let kept = |id: u128| {
        idle(&after, id)
            .iter()
            .map(|now| {
                idle(&before, id)
                    .iter()
                    .any(|was| Arc::ptr_eq(&was.fill, &now.fill))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(kept(1).iter().filter(|kept| **kept).count(), 1);
    assert!(kept(2).iter().all(|kept| *kept), "the other sketch stayed");
}

#[test]
fn a_change_that_moves_no_curve_starts_no_work() {
    let mut part = Part::new(vec![shapes(), shapes()]);
    let mut frames = Frames::new(part.data);
    part.session(SessionChange::EnterSketch(step(1)));
    let before = active(&frames.settled(&part));

    part.session(SessionChange::SetTool(SketchTool::Line));
    let line = part.sketch(1).entities[0].0;
    part.edit(
        1,
        SketchChange::AddConstraint {
            id: step(0x9000),
            constraint: modeling_module::operation::sketch::SketchConstraint::Horizontal { line },
        },
    );
    let after = active(&frames.frame(&part));
    assert_eq!(frames.held.len(), 0);
    assert_eq!(after, before);

    part.session(SessionChange::LeaveSketch);
    let finished = idle(&frames.settled(&part), 1);
    assert!(
        finished
            .iter()
            .zip(&before)
            .all(|(now, was)| Arc::ptr_eq(&now.fill, &was.fill)),
        "leaving the sketch keeps the regions found while it was edited"
    );
}

#[test]
fn a_fill_follows_its_curves_until_its_region_is_found() {
    let mut draw = Draw::new(0x1000);
    let [a, b, c, d] = draw.rectangle(0.0, 0.0, 10.0, 10.0);
    let (center, circle) = draw.circle(30.0, 0.0, 5.0);
    let mut part = Part::new(vec![draw.sketch]);
    part.session(SessionChange::EnterSketch(step(1)));
    let mut frames = Frames::new(part.data);
    let still = active(&frames.settled(&part));

    for (corner, x, y) in [
        (a, 2.0, 3.0),
        (b, 22.0, 3.0),
        (c, 22.0, 33.0),
        (d, 2.0, 33.0),
    ] {
        part.move_point(1, corner, x, y);
    }
    part.move_point(1, center, 50.0, 8.0);
    part.edit(
        1,
        SketchChange::SetCircleRadius {
            id: circle,
            radius: 7.0,
        },
    );
    let moving = active(&frames.frame(&part));
    assert_eq!(frames.held.len(), 1, "the regions are found away");
    assert_eq!(moving.len(), still.len());
    assert!(has(&moving, [2.0, 3.0, 22.0, 33.0]));
    let disc = moving
        .iter()
        .find(|m| extent(&m.fill)[0] > 40.0)
        .expect("the disc is drawn");
    for vertex in &disc.fill.vertices {
        let radius = vertex.distance(glam::Vec3::new(50.0, 8.0, 0.0));
        assert!((radius - 7.0).abs() < 1e-4, "{vertex} lies off the circle");
    }

    let landed = active(&frames.settled(&part));
    let total = |meshes: &[RegionMesh]| meshes.iter().map(|m| area(&m.fill)).sum::<f32>();
    assert!(has(&landed, [2.0, 3.0, 22.0, 33.0]));
    assert!((total(&landed) - total(&moving)).abs() < 1.0);
}

/// A part with `sketch` open and its regions found.
fn editing(sketch: Sketch) -> (Part, Frames) {
    let mut part = Part::new(vec![sketch]);
    part.session(SessionChange::EnterSketch(step(1)));
    let mut frames = Frames::new(part.data);
    frames.settled(&part);
    (part, frames)
}

fn has(meshes: &[RegionMesh], at: [f32; 4]) -> bool {
    meshes.iter().any(|mesh| near(extent(&mesh.fill), at))
}

/// `angle` in degrees on the circle of radius 20 about the origin.
fn on_circle(angle: f64) -> (f64, f64) {
    let (sin, cos) = angle.to_radians().sin_cos();
    (20.0 * cos, 20.0 * sin)
}

#[test]
fn a_fill_on_a_piece_of_a_curve_stays_when_the_curve_gets_longer() {
    let mut draw = Draw::new(0x1000);
    let (end_x, end_y) = on_circle(200.0);
    let [center, start, end] =
        [(0.0, 0.0), (20.0, 0.0), (end_x, end_y)].map(|(x, y)| draw.point(x, y));
    draw.entity(SketchEntity::Arc { center, start, end });
    let [left, right] = [-30.0, 30.0].map(|x| draw.point(x, 10.0));
    draw.entity(SketchEntity::Line {
        start: left,
        end: right,
    });
    let far = draw.rectangle(60.0, 0.0, 10.0, 10.0)[2];
    let (mut part, mut frames) = editing(draw.sketch);
    let half = 300.0_f32.sqrt();
    let cap = |drawn: &SketchDrawData| {
        let meshes = active(drawn);
        let cap = meshes.iter().find(|m| extent(&m.fill)[0] < 50.0);
        let [x0, y0, x1, y1] = extent(&cap.expect("the cap is drawn").fill);
        assert!((y0 - 10.0).abs() < 1e-3 && (y1 - 20.0).abs() < 0.1);
        assert!((x0 + half).abs() < 1e-3 && (x1 - half).abs() < 1e-3);
    };
    cap(&frames.frame(&part));

    let (x, y) = on_circle(300.0);
    part.move_point(1, end, x, y);
    cap(&frames.frame(&part));
    assert_eq!(frames.held.len(), 1, "the regions are found away");
    cap(&frames.settled(&part));

    part.move_point(1, far, 75.0, 15.0);
    cap(&frames.frame(&part));
    assert_eq!(frames.held.len(), 1, "the regions are found away");
}

#[test]
fn a_fill_follows_the_crossings_at_its_corners() {
    let mut draw = Draw::new(0x1000);
    draw.rectangle(0.0, 0.0, 20.0, 10.0);
    let [low, high] = [-5.0, 25.0].map(|y| draw.point(10.0, y));
    draw.entity(SketchEntity::Line {
        start: low,
        end: high,
    });
    let (center, _) = draw.circle(40.0, 0.0, 5.0);
    let [left, right] = [30.0, 60.0].map(|x| draw.point(x, 0.0));
    draw.entity(SketchEntity::Line {
        start: left,
        end: right,
    });
    let (mut part, mut frames) = editing(draw.sketch);
    part.move_point(1, low, 14.0, -5.0);
    part.move_point(1, high, 14.0, 30.0);
    part.move_point(1, center, 43.0, 3.0);

    let moving = active(&frames.frame(&part));
    assert_eq!(frames.held.len(), 1, "the regions are found away");
    assert!(has(&moving, [0.0, 0.0, 14.0, 10.0]));
    assert!(has(&moving, [14.0, 0.0, 20.0, 10.0]));
    let landed = active(&frames.settled(&part));
    assert_eq!(moving.len(), landed.len());
    for now in &landed {
        let same = |was: &&RegionMesh| {
            let off = extent(&was.fill).into_iter().zip(extent(&now.fill));
            off.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max) < 0.1
                && (area(&was.fill) - area(&now.fill)).abs() < 1.0
        };
        assert!(moving.iter().any(|was| same(&was)));
    }
}

#[test]
fn a_fill_that_cannot_follow_its_curves_waits_for_its_region() {
    let mut draw = Draw::new(0x1000);
    draw.rectangle(0.0, 0.0, 20.0, 20.0);
    let (_, circle) = draw.circle(10.0, 10.0, 5.0);
    let (mut part, mut frames) = editing(draw.sketch);
    part.edit(
        1,
        SketchChange::SetCircleRadius {
            id: circle,
            radius: 12.0,
        },
    );
    let moving = active(&frames.frame(&part));
    assert_eq!(moving.len(), 1, "the plate around the circle is gone");
    assert!((area(&moving[0].fill) - 12.0 * 12.0 * std::f32::consts::PI).abs() < 5.0);
    assert!(active(&frames.settled(&part)).len() > 2);
}

#[test]
fn a_fill_goes_with_the_first_of_its_curves() {
    let mut draw = Draw::new(0x1000);
    draw.rectangle(0.0, 0.0, 10.0, 10.0);
    let side = draw.sketch.entities[0].0;
    let (_, circle) = draw.circle(30.0, 0.0, 5.0);
    let (mut part, mut frames) = editing(draw.sketch);
    assert_eq!(active(&frames.frame(&part)).len(), 2);

    part.edit(1, SketchChange::DeleteEntity { id: circle });
    let left = active(&frames.frame(&part));
    assert_eq!(left.len(), 1);
    assert!(has(&left, [0.0, 0.0, 10.0, 10.0]));

    part.edit(1, SketchChange::DeleteEntity { id: side });
    assert!(active(&frames.frame(&part)).is_empty());
}

const VIEW: Rectangle = Rectangle {
    x: 0.0,
    y: 0.0,
    width: 1200.0,
    height: 800.0,
};

/// The whole view of a part as a tab shows it, with its background work held.
struct Tab {
    viewport: viewport::Viewport,
    held: Arc<Held>,
}

impl Tab {
    fn new(part: &Part) -> Self {
        let mut viewport = viewport::Viewport::new(part.view());
        viewport
            .pipeline
            .add_dynamic_plugin(
                viewport::DynamicViewportPlugin::new(
                    ModelingViewportPlugin {
                        data_uuid: part.data,
                        cache: SharedCache(Arc::new(ModelCache::new(modules::kinds()))),
                        embedding: workspace::Embedding::default(),
                    }
                    .into(),
                )
                .expect("the modeling plugin is a viewport plugin"),
            )
            .expect("a fresh pipeline takes one plugin");
        let held = Arc::<Held>::default();
        viewport
            .state
            .set_spawner(Arc::clone(&held) as Arc<dyn Spawn>);
        let tab = Self { viewport, held };
        tab.redraw();
        tab.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::fit_all);
        tab.redraw();
        tab.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view.view_animation = None);
        tab
    }

    fn feed(&self, event: iced::Event, at: Point) {
        self.viewport
            .program(())
            .update(&mut (), &event, VIEW, mouse::Cursor::Available(at));
    }

    fn redraw(&self) {
        self.draw(Point::new(-10.0, -10.0));
    }

    /// Draws a frame while the pointer rests at (`x`, `y`).
    fn redraw_at(&self, x: f64, y: f64) {
        self.draw(self.at(x, y));
    }

    fn draw(&self, pointer: Point) {
        self.feed(
            iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            )),
            pointer,
        );
    }

    /// Draws until every region is found.
    fn settle(&self) {
        self.redraw();
        while self.held.len() > 0 {
            self.held.land();
            self.redraw();
        }
    }

    fn hover(&self, x: f64, y: f64) -> bool {
        let at = self.at(x, y);
        self.feed(
            iced::Event::Mouse(mouse::Event::CursorMoved { position: at }),
            at,
        );
        self.state().view.hovered_region.is_some()
    }

    fn click(&self, x: f64, y: f64) {
        let at = self.at(x, y);
        for event in [
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ] {
            self.feed(iced::Event::Mouse(event), at);
        }
    }

    fn at(&self, x: f64, y: f64) -> Point {
        self.state()
            .view
            .camera
            .world_to_screen([x, y, 0.0], VIEW)
            .expect("the point is in view")
    }

    fn state(&self) -> Arc<ModelingViewportState> {
        self.viewport.state.plugin_state().expect("the view drew")
    }
}

/// A box the test shrinks from 30 to 10 wide, with a far circle that keeps the view framed.
fn shrinking() -> (Part, [Uuid; 4]) {
    let mut draw = Draw::new(0x1000);
    let corners = draw.rectangle(0.0, 0.0, 30.0, 10.0);
    draw.circle(50.0, 20.0, 5.0);
    (Part::new(vec![draw.sketch]), corners)
}

fn shrink(part: &mut Part, corners: [Uuid; 4]) {
    part.move_point(1, corners[1], 10.0, 0.0);
    part.move_point(1, corners[2], 10.0, 10.0);
}

#[test]
fn hover_takes_no_region_that_is_gone() {
    let (mut part, corners) = shrinking();
    let mut tab = Tab::new(&part);
    tab.settle();
    assert!(tab.hover(20.0, 5.0));

    shrink(&mut part, corners);
    tab.viewport.update(part.view());
    assert!(!tab.hover(20.0, 5.0), "the box left this spot");
    assert!(tab.held.len() > 0, "its regions are still being found");

    tab.settle();
    assert!(tab.hover(5.0, 5.0));
    assert!(!tab.hover(20.0, 5.0));
}

#[test]
fn a_resting_pointer_lights_the_region_once_it_is_found() {
    let (part, _) = shrinking();
    let tab = Tab::new(&part);
    assert!(!tab.hover(5.0, 5.0));
    while tab.held.len() > 0 {
        tab.held.land();
        tab.redraw_at(5.0, 5.0);
    }
    assert!(tab.state().view.hovered_region.is_some());
}

#[test]
fn a_click_before_the_regions_are_found_takes_the_region_that_is_there() {
    let (mut part, corners) = shrinking();
    let mut tab = Tab::new(&part);
    tab.settle();
    shrink(&mut part, corners);
    tab.viewport.update(part.view());

    tab.click(20.0, 5.0);
    assert!(tab.state().view.picked_regions.is_empty());
    tab.click(5.0, 5.0);
    assert!(tab.held.len() > 0, "the regions are still being found");
    let picked = tab.state().view.picked_regions.clone();
    let profile = shown_profile(step(1), &part.sketch(1), &NoProject).unwrap();
    let [(sketch, region)] = &picked[..] else {
        panic!("the click picked {} regions", picked.len());
    };
    assert_eq!(*sketch, step(1));
    assert!(profile.regions.iter().any(|r| r.key == region.key));
}
