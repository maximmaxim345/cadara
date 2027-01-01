//! The modeling view driven through a real `viewport::Viewport`, as iced feeds the shader widget.

use iced::touch::{Event as Touch, Finger};
use iced::widget::shader::Program;
use iced::{mouse, Point, Rectangle};
use model_cache::ModelCache;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::joint_handle::{JointHandles, SLIDE_FROM_PX};
use modeling_workspace::viewport::part_drag::PartMotion;
use modeling_workspace::viewport::picking::work;
use modeling_workspace::viewport::reference_images::ImageDrawData;
use modeling_workspace::viewport::scene_nodes::{
    rich_mesh, RenderNode, SceneGeometryNode, SceneMaterials,
};
use modeling_workspace::viewport::sketch_overlay::SketchDrawData;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode, SelectedPick};
use modeling_workspace::viewport::{ModelingViewportPlugin, SharedCache};
use project::{ChangeBuilder, Project};
use std::cell::Cell;
use std::sync::Arc;
use uuid::Uuid;

/// Counts the bytes each thread allocates, so a test can see what one call copies.
struct Counting;

thread_local! {
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call forwards to the system allocator with the arguments it was given.
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        ALLOCATED.with(|a| a.set(a.get() + layout.size()));
        unsafe { std::alloc::System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, size: usize) -> *mut u8 {
        ALLOCATED.with(|a| a.set(a.get() + size));
        unsafe { std::alloc::System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// The bytes `f` allocates on this thread.
fn allocated<T>(f: impl FnOnce() -> T) -> usize {
    let before = ALLOCATED.with(Cell::get);
    let value = f();
    let bytes = ALLOCATED.with(Cell::get) - before;
    drop(value);
    bytes
}

const VIEW: Rectangle = Rectangle {
    x: 0.0,
    y: 0.0,
    width: 1200.0,
    height: 800.0,
};

/// A 60 by 60 plate, 10 thick, with a 3 by 3 grid of holes, and beside it a shown sketch of
/// `shown_circles` circles when there are any.
fn plate(shown_circles: u32) -> (Project, project::DataId) {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).expect("an empty project replays");
    let mut cb = ChangeBuilder::from(&view);
    let mut doc = view.create_document::<ModelingModule>(&mut cb, "/plate".try_into().unwrap());
    let id = doc.primary;
    let mut data = doc.primary_data::<ModelingModule>();
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..Sketch::default()
    };
    let mut next = 0u128;
    let mut point = |sketch: &mut Sketch, x: f64, y: f64| {
        next += 1;
        let id = Uuid::from_u128(0x5000_0000 + next);
        sketch.points.push((
            id,
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        ));
        id
    };
    let corners =
        [(0.0, 0.0), (60.0, 0.0), (60.0, 60.0), (0.0, 60.0)].map(|(x, y)| point(&mut sketch, x, y));
    let mut entities = Vec::new();
    for i in 0..4 {
        entities.push(SketchEntity::Line {
            start: corners[i],
            end: corners[(i + 1) % 4],
        });
    }
    for i in 0..3 {
        for j in 0..3 {
            let center = point(
                &mut sketch,
                f64::from(i).mul_add(20.0, 10.0),
                f64::from(j).mul_add(20.0, 10.0),
            );
            entities.push(SketchEntity::Circle {
                center,
                radius: 3.0,
            });
        }
    }
    for (i, entity) in entities.into_iter().enumerate() {
        sketch
            .entities
            .push((Uuid::from_u128(0x6000_0000 + i as u128), entity));
    }
    let mut circles = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..Sketch::default()
    };
    for i in 0..shown_circles {
        let center = point(
            &mut circles,
            f64::from(i % 20).mul_add(6.0, 80.0),
            f64::from(i / 20).mul_add(6.0, 0.0),
        );
        circles.entities.push((
            Uuid::from_u128(0x7000_0000 + u128::from(i)),
            SketchEntity::Circle {
                center,
                radius: 2.0,
            },
        ));
    }
    let mut steps = vec![
        (1, "Sketch 1", ModelingOperation::Sketch(sketch)),
        (
            2,
            "Extrude 1",
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(1),
                extent: ExtrudeExtent::Blind { depth: 10.0 },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ];
    if shown_circles > 0 {
        steps.push((3, "Sketch 2", ModelingOperation::Sketch(circles)));
    }
    for (id, name, operation) in steps {
        data.apply_persistent(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: name.to_string(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    project.apply_changes(cb, &reg).expect("the plate applies");
    (project, id)
}

/// A viewport of the plate as a tab shows it, framed.
fn framed_plate() -> viewport::Viewport {
    framed(plate(0))
}

/// A viewport of `part` as a tab shows it, framed.
fn framed((project, data): (Project, project::DataId)) -> viewport::Viewport {
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());
    let mut viewport = viewport::Viewport::new(view);
    viewport
        .pipeline
        .add_dynamic_plugin(
            viewport::DynamicViewportPlugin::new(
                ModelingViewportPlugin {
                    data_uuid: data,
                    cache: SharedCache(Arc::new(ModelCache::new(modules::kinds()))),
                    embedding: workspace::Embedding::default(),
                }
                .into(),
            )
            .expect("the modeling plugin is a viewport plugin"),
        )
        .expect("a fresh pipeline takes one plugin");
    redraw(&viewport);
    viewport
        .state
        .with_plugin_state_mut(ModelingViewportState::fit_all);
    redraw(&viewport);
    viewport
}

/// Feeds `event` with the pointer at `at`, returning whether the view published a change.
fn feed(viewport: &viewport::Viewport, event: iced::Event, at: Point) -> bool {
    viewport
        .program(())
        .update(&mut (), &event, VIEW, mouse::Cursor::Available(at))
        .and_then(|action| action.into_inner().0)
        .is_some()
}

fn redraw(viewport: &viewport::Viewport) -> bool {
    feed(
        viewport,
        iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        )),
        Point::new(-10.0, -10.0),
    )
}

fn moved(viewport: &viewport::Viewport, at: Point) -> bool {
    feed(
        viewport,
        iced::Event::Mouse(mouse::Event::CursorMoved { position: at }),
        at,
    )
}

fn state(viewport: &viewport::Viewport) -> Arc<ModelingViewportState> {
    viewport.state.plugin_state().expect("the view has drawn")
}

/// The screen point of the plate's top face between holes.
fn on_top(viewport: &viewport::Viewport) -> Point {
    state(viewport)
        .view
        .camera
        .world_to_screen([30.0, 20.0, 10.0], VIEW)
        .expect("the top face is in view")
}

#[test]
fn only_events_that_change_the_view_publish() {
    let viewport = framed_plate();
    assert!(
        !redraw(&viewport),
        "a frame with nothing moving changes nothing"
    );
    let top = on_top(&viewport);
    assert!(moved(&viewport, top), "moving onto the plate hovers it");
    assert!(state(&viewport).view.hovered.is_some());
    assert!(
        !moved(&viewport, top),
        "the pointer resting changes nothing"
    );
    assert!(!redraw(&viewport));
}

#[test]
fn a_click_publishes_its_pick_to_readers() {
    let viewport = framed_plate();
    let top = on_top(&viewport);
    moved(&viewport, top);
    let press = iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let release = iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    feed(&viewport, press, top);
    assert!(feed(&viewport, release, top));
    assert_eq!(state(&viewport).view.selected.len(), 1);
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view.selected.clear());
    assert!(
        state(&viewport).view.selected.is_empty(),
        "reads see the application's write"
    );
}

#[test]
fn the_drawing_tool_knows_whether_a_finger_or_the_mouse_draws() {
    use iced::touch::Event::{FingerLifted, FingerPressed};
    use iced::touch::Finger;
    let viewport = framed_plate();
    let position = on_top(&viewport);
    moved(&viewport, position);
    assert!(!state(&viewport).tools.tool_state.touch);
    let id = Finger(1);
    for event in [
        FingerPressed { id, position },
        FingerLifted { id, position },
    ] {
        feed(&viewport, iced::Event::Touch(event), position);
    }
    assert!(state(&viewport).tools.tool_state.touch);
    moved(&viewport, Point::new(position.x + 5.0, position.y));
    assert!(!state(&viewport).tools.tool_state.touch);
}

#[test]
fn pointer_events_keep_the_drawn_model() {
    let viewport = framed_plate();
    let model = state(&viewport)
        .view
        .model
        .clone()
        .expect("the plate built");
    let top = on_top(&viewport);
    moved(&viewport, top);
    moved(&viewport, Point::new(top.x + 40.0, top.y + 25.0));
    redraw(&viewport);
    let after = state(&viewport)
        .view
        .model
        .clone()
        .expect("the plate stays built");
    assert!(
        Arc::ptr_eq(&model.0, &after.0),
        "the model node is not run again for pointer events"
    );
}

/// The bytes a hover, a frame, a read of the state and the render node allocate.
fn event_costs(viewport: &viewport::Viewport, from: Point, to: Point) -> [usize; 4] {
    moved(viewport, from);
    state(viewport);
    let hover = allocated(|| moved(viewport, to));
    let read = allocated(|| state(viewport));
    let frame = allocated(|| redraw(viewport));
    let shown = state(viewport);
    let mesh = Arc::new(rich_mesh(
        &shown.view.model.as_ref().expect("the plate built").0,
    ));
    let (sketch, images) = (
        Arc::new(SketchDrawData::default()),
        ImageDrawData::default(),
    );
    let geometry = SceneGeometryNode {}.run(&mesh);
    let materials = SceneMaterials(Arc::new([]));
    let others = modeling_workspace::viewport::overlays::OthersGhost::default();
    let render = allocated(|| {
        RenderNode {
            placement: nalgebra::Isometry3::identity(),
        }
        .run(
            &shown, &geometry, &materials, &mesh, &None, &sketch, &images, &others, &None,
        )
    });
    [hover, read, frame, render]
}

#[test]
fn events_and_frames_share_the_selection_instead_of_copying_it() {
    let viewport = framed_plate();
    let top = on_top(&viewport);
    let aside = Point::new(top.x + 30.0, top.y + 20.0);
    let without = event_costs(&viewport, top, aside);
    let press = iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let release = iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    feed(&viewport, press, top);
    feed(&viewport, release, top);
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            let pick = s.view.selected.first().expect("the click picked").clone();
            s.view.selected = (1..=100)
                .map(|n| SelectedPick {
                    thread: None,
                    adjacency: vec![pick.name.clone(); n],
                    ..pick.clone()
                })
                .collect();
        });
    let with = event_costs(&viewport, top, aside);
    for (what, (with, without)) in ["hover", "read", "frame", "render"]
        .into_iter()
        .zip(with.into_iter().zip(without))
    {
        assert!(
            with < without + 4096,
            "a {what} with 100 picks selected allocates {with} bytes, {without} without"
        );
    }
}

#[test]
fn events_and_frames_keep_the_profiles_of_a_shown_sketch() {
    let viewport = framed(plate(200));
    let profiles = |viewport: &viewport::Viewport| {
        let state = state(viewport);
        assert_eq!(state.view.sketch_profiles.len(), 1, "the circles show");
        std::ptr::from_ref(&*state.view.sketch_profiles)
    };
    let before = profiles(&viewport);
    let top = on_top(&viewport);
    moved(&viewport, top);
    redraw(&viewport);
    moved(&viewport, Point::new(top.x + 30.0, top.y + 20.0));
    redraw(&viewport);
    assert_eq!(
        profiles(&viewport),
        before,
        "a hover or a frame shares the profiles instead of copying them"
    );
}

/// Feeds the finger event `event` with the cursor on the finger, as iced does.
fn finger(viewport: &viewport::Viewport, id: u64, at: Point, event: fn(Finger, Point) -> Touch) {
    feed(viewport, iced::Event::Touch(event(Finger(id), at)), at);
}

fn down(id: Finger, position: Point) -> Touch {
    Touch::FingerPressed { id, position }
}

fn to(id: Finger, position: Point) -> Touch {
    Touch::FingerMoved { id, position }
}

fn up(id: Finger, position: Point) -> Touch {
    Touch::FingerLifted { id, position }
}

/// A frame with the cursor still at `at`.
fn redraw_at(viewport: &viewport::Viewport, at: Point) {
    let now = iced::window::Event::RedrawRequested(iced::time::Instant::now());
    feed(viewport, iced::Event::Window(now), at);
}

fn turn(viewport: &viewport::Viewport) {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view.camera.rotate(0.05, 0.03));
}

#[test]
fn more_fingers_cancel_a_sketch_drag_then_restore_the_view() {
    use modeling_module::session_data::SessionChange;
    use modeling_workspace::viewport::outbox::ViewRequest;

    let (mut project, id) = plate(0);
    let reg = modules::registry();
    let view = project.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(id).unwrap();
    let mut cb = ChangeBuilder::from(&data);
    data.apply_session(SessionChange::EnterSketch(Uuid::from_u128(1)), &mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let viewport = framed((project, id));
    let corner = state(&viewport)
        .view
        .camera
        .world_to_screen([60.0, 60.0, 0.0], VIEW)
        .unwrap();
    let moved = Point::new(corner.x - 50.0, corner.y + 35.0);
    finger(&viewport, 1, corner, down);
    finger(&viewport, 1, moved, to);
    let dragging = state(&viewport);
    assert!(dragging.tools.point_drag.is_some());
    assert!(dragging.tools.drag_preview.iter().any(|(point, at)| {
        *point == Uuid::from_u128(0x5000_0003) && *at != Point2D::new(60.0, 60.0)
    }));

    let second = Point::new(moved.x - 80.0, moved.y);
    finger(&viewport, 2, second, down);
    let cancelled = state(&viewport);
    assert!(cancelled.tools.point_drag.is_none());
    assert!(cancelled.tools.drag_preview.is_empty());
    let start = &cancelled.view.camera;
    let spread = Point::new(second.x - 90.0, second.y + 40.0);
    // A two-finger frame starts once both fingers have reported their moves.
    let moved = Point::new(moved.x + 20.0, moved.y);
    finger(&viewport, 1, moved, to);
    finger(&viewport, 2, spread, to);
    let pinched = state(&viewport);
    assert!(pinched.view.camera.view_height() < start.view_height());
    assert_ne!(pinched.view.camera.pos, start.pos);

    let third = Point::new(moved.x, moved.y + 60.0);
    finger(&viewport, 3, third, down);
    for (id, at) in [(1, moved), (2, spread), (3, third)] {
        finger(&viewport, id, at, up);
    }
    let end = state(&viewport);
    assert_eq!(&end.view.camera, start);
    assert!(end.tools.drag_preview.is_empty());
    assert!(!end
        .outbox
        .iter()
        .any(|request| matches!(request, ViewRequest::SketchChange(..) | ViewRequest::Undo)));
}

#[test]
fn a_wheel_turn_moves_the_pointer_the_next_hover_reads() {
    let viewport = framed_plate();
    let top = on_top(&viewport);
    moved(&viewport, Point::new(20.0, 20.0));
    let delta = mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 };
    let wheel = iced::Event::Mouse(mouse::Event::WheelScrolled { delta });
    feed(&viewport, wheel, top);
    assert_eq!(state(&viewport).view.cursor_position, top);
}

#[test]
fn cancelling_a_pinch_keeps_the_completed_cube_turn() {
    let viewport = framed_plate();
    let camera = || state(&viewport).view.camera.clone();
    let before = camera();
    let cube = state(&viewport).view_cube_rect(VIEW).center();
    let turned = Point::new(cube.x - 60.0, cube.y + 20.0);
    finger(&viewport, 1, cube, down);
    finger(&viewport, 1, turned, to);
    finger(&viewport, 1, turned, up);
    let after_turn = camera();
    assert_ne!(before, after_turn);

    finger(&viewport, 1, Point::new(500.0, 400.0), down);
    finger(&viewport, 2, Point::new(700.0, 400.0), down);
    finger(&viewport, 1, Point::new(450.0, 400.0), to);
    finger(&viewport, 2, Point::new(750.0, 400.0), to);
    assert_ne!(camera(), after_turn);
    finger(&viewport, 3, Point::new(600.0, 500.0), down);
    assert_eq!(camera(), after_turn);
}

#[test]
fn nothing_stays_lit_once_the_last_finger_is_gone() {
    let viewport = framed_plate();
    let top = on_top(&viewport);
    let beside = Point::new(top.x + 60.0, top.y + 40.0);
    let lit = || state(&viewport).view.hovered.is_some();
    finger(&viewport, 1, top, down);
    assert!(lit(), "a finger lights what it touches");
    finger(&viewport, 2, beside, down);
    finger(&viewport, 2, Point::new(beside.x + 40.0, beside.y), to);
    finger(&viewport, 1, top, up);
    finger(&viewport, 2, beside, up);
    assert!(!lit(), "after a pinch");
    turn(&viewport);
    redraw_at(&viewport, top);
    assert!(!lit(), "after the camera moved");
}

#[test]
fn a_finger_on_a_button_over_the_view_lights_nothing_under_it() {
    let viewport = framed_plate();
    let top = on_top(&viewport);
    let lit = || state(&viewport).view.hovered.is_some();
    moved(&viewport, top);
    assert!(lit());
    turn(&viewport);
    redraw_at(&viewport, top);
    assert!(lit(), "a resting mouse lights what comes under it");
    // The button keeps the finger from the view, the application passes on that there was one.
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view.pointer_touch = true);
    turn(&viewport);
    redraw_at(&viewport, top);
    assert!(!lit());

    let viewport = framed_plate();
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view.pointer_touch = true);
    redraw_at(&viewport, top);
    assert!(
        state(&viewport).view.hovered.is_none(),
        "a view just opened"
    );
}

/// How often the edges near the pointer were searched while `f` ran.
fn picks(f: impl FnOnce()) -> u64 {
    let before = work().picks;
    f();
    work().picks - before
}

/// Moves to `at` while the pointer already is at `now`, as iced hands on a batch of queued moves.
fn moved_behind(viewport: &viewport::Viewport, at: Point, now: Point) {
    let event = iced::Event::Mouse(mouse::Event::CursorMoved { position: at });
    feed(viewport, event, now);
}

/// 200 moves from beside the plate to the spot on its top.
fn path_to(top: Point) -> impl Iterator<Item = Point> {
    (0..200_u16).map(move |step| {
        let left = f32::from(199 - step);
        Point::new(top.x - 2.0 * left, top.y - left)
    })
}

#[test]
fn moves_queued_in_one_batch_hover_once() {
    let one_by_one = framed_plate();
    let top = on_top(&one_by_one);
    path_to(top).for_each(|at| {
        moved(&one_by_one, at);
    });
    let batch = framed_plate();
    let hovers = picks(|| path_to(top).for_each(|at| moved_behind(&batch, at, top)));
    let direct = framed_plate();
    let hover = picks(|| assert!(moved(&direct, top)));
    assert_eq!(hovers, hover, "only the last move picks");
    let seen = |viewport: &viewport::Viewport| {
        let view = state(viewport).view.clone();
        (
            view.hovered.clone(),
            view.hover_camera.clone(),
            view.cursor_position,
            view.recognizer.clone(),
        )
    };
    assert!(state(&batch).view.hovered.is_some());
    assert_eq!(seen(&batch), seen(&one_by_one));
}

#[test]
fn a_press_after_a_skipped_move_sees_what_that_move_hovered() {
    let viewport = framed_plate();
    let top = on_top(&viewport);
    let away = Point::new(5.0, 5.0);
    let press = iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    moved(&viewport, away);
    moved_behind(&viewport, top, Point::new(top.x + 1.0, top.y));
    assert!(state(&viewport).view.hovered.is_none(), "not picked yet");
    feed(&viewport, press, top);
    assert!(state(&viewport).view.hovered.is_some());
}

#[test]
fn a_drag_follows_every_queued_move() {
    let turned = |now: &dyn Fn(Point) -> Point| {
        let viewport = framed_plate();
        let top = on_top(&viewport);
        let button = mouse::Button::Right;
        moved(&viewport, top);
        feed(
            &viewport,
            iced::Event::Mouse(mouse::Event::ButtonPressed(button)),
            top,
        );
        for step in 1..=20_u16 {
            let at = Point::new(top.x + 3.0 * f32::from(step), top.y);
            moved_behind(&viewport, at, now(at));
        }
        state(&viewport).view.camera.clone()
    };
    let end = Point::new(900.0, 300.0);
    assert_eq!(turned(&|_| end), turned(&|at| at));
}

/// The plate drilled through by `side` by `side` holes.
fn drilled_plate(side: u32) -> (Project, project::DataId) {
    let reg = modules::registry();
    let (mut project, id) = plate(0);
    let view = project.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(id).unwrap();
    let mut cb = ChangeBuilder::from(&data);
    let at = |i: u32| (f64::from(i) + 0.5) * 60.0 / f64::from(side);
    data.apply_persistent(
        ModelingTransaction::Create(Create {
            id: Uuid::from_u128(4),
            before: None,
            name: "Hole 1".to_string(),
            operation: ModelingOperation::Hole(Hole {
                centers: (0..side * side)
                    .map(|i| Point2D::new(at(i % side), at(i / side)))
                    .collect(),
                kind: HoleKind::Simple { diameter: 2.0 },
                extent: ExtrudeExtent::ThroughAll,
                drill: None,
                ..Hole::default()
            }),
            part_number: None,
            folder: None,
            joins_touching: true,
        }),
        &mut cb,
    );
    project.apply_changes(cb, &reg).unwrap();
    (project, id)
}

#[test]
fn a_joint_pick_on_a_face_copies_no_names_for_the_snaps_it_passes_over() {
    let hover = |side: u32| {
        let viewport = framed(drilled_plate(side));
        // The plate and its mesh may land some frames later, and frame the view anew.
        let ready = (0..2000).any(|_| {
            viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.pick_mode = PickMode::Snaps;
                    s.fit_all();
                });
            redraw(&viewport);
            let top = on_top(&viewport);
            moved(&viewport, Point::new(top.x + 1.0, top.y));
            let offered = state(&viewport).view.snap_candidates.len();
            offered > (side * side) as usize || {
                std::thread::sleep(std::time::Duration::from_millis(5));
                false
            }
        });
        assert!(ready, "each hole offers a snap");
        allocated(|| moved(&viewport, on_top(&viewport)))
    };
    let (few, many) = (hover(4), hover(16));
    assert!(
        many < 5 * few,
        "a move over 16 times the holes takes {many} bytes instead of {few}"
    );
}

#[test]
fn the_handle_of_a_joint_goes_dark_with_the_finger() {
    let viewport = framed_plate();
    let motion = PartMotion::Joint {
        joint: Uuid::nil(),
        axis: nalgebra::Isometry3::translation(30.0, 20.0, 10.0),
        turns: true,
        slides: false,
        angle_deg: 0.0,
        offset: 0.0,
        angle_range: [f64::NEG_INFINITY, f64::INFINITY],
        offset_range: [f64::NEG_INFINITY, f64::INFINITY],
        across: None,
        ball: None,
    };
    let handles = JointHandles {
        instance: Uuid::nil(),
        motion,
        slide_from_px: SLIDE_FROM_PX,
    };
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.inbox.joint_handles = Some(handles);
        });
    let camera = state(&viewport).view.camera.clone();
    let turn = handles.turn_arc(&camera, VIEW, state(&viewport).handle_scale(), 0.0);
    let knob = turn.expect("the joint turns").knob;
    let knob = camera
        .world_to_screen([knob.x.into(), knob.y.into(), knob.z.into()], VIEW)
        .expect("the knob is in view");
    let lit = || state(&viewport).tools.joint_handle_hover.is_some();
    finger(&viewport, 1, knob, down);
    finger(&viewport, 1, Point::new(knob.x + 1.0, knob.y), to);
    assert!(lit(), "a finger lights the handle it touches");
    finger(&viewport, 1, knob, up);
    assert!(!lit());
}
