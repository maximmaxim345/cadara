mod common;

use glam::Vec3;
use iced::keyboard::Modifiers;
use iced::mouse::{Button, Event as Mouse};
use iced::time::Instant;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{CapSide, NameTag, SubshapeKind};
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::gesture::BOX_HOLD;
use modeling_workspace::viewport::scene_nodes::{RichMesh, UpdateStateNode};
use modeling_workspace::viewport::sketch_overlay::SketchDrawData;
use modeling_workspace::viewport::state::{
    DrawnPoints, ModelingViewportState, PickMode, PointPick,
};
use module::DataSection;
use std::sync::Arc;
use uuid::Uuid;
use viewport::{ProjectState, ViewportEvent};

const BOUNDS: iced::Rectangle = iced::Rectangle {
    x: 0.0,
    y: 0.0,
    width: 800.0,
    height: 800.0,
};

/// A unit square extruded 0.3 seen from the default corner, and an empty part document the view reads.
struct View {
    bounds: iced::Rectangle,
    project: ProjectState,
    data: project::DataId,
    mesh: Arc<RichMesh>,
    camera: Camera,
}

impl View {
    fn new() -> Self {
        Self::of(slab(), BOUNDS)
    }

    /// `steps` seen like the slab in a view of `bounds`.
    fn of(steps: PersistentData, bounds: iced::Rectangle) -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<modeling_module::ModelingModule>();
        let mut proj = project::Project::new();
        let view = proj.create_view(&reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        let data = view
            .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap())
            .primary;
        proj.apply_changes(cb, &reg).unwrap();
        let (tracked, _recorder) =
            project::TrackedProjectView::new(Arc::new(proj.create_view(&reg).unwrap()));
        let mut camera = Camera {
            aspect: bounds.width / bounds.height,
            ..Camera::default()
        };
        camera.default_perspective();
        camera.fit(
            Vec3::ZERO,
            Vec3::new(1.0, 1.0, 0.3),
            iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(1.0, 1.0)),
        );
        Self {
            bounds,
            project: ProjectState::new(tracked),
            data,
            mesh: common::drawn(steps.build()),
            camera,
        }
    }

    fn screen(&self, p: Vec3) -> iced::Point {
        let ndc = self.camera.view_projection_matrix().project_point3(p);
        iced::Point::new(
            (ndc.x + 1.0) / 2.0 * self.bounds.width,
            (1.0 - ndc.y) / 2.0 * self.bounds.height,
        )
    }

    /// The corners of the screen box around the slab, `margin` px outside it.
    fn around(&self, margin: f32) -> (iced::Point, iced::Point) {
        let corners: Vec<iced::Point> = (0..8)
            .map(|i| {
                self.screen(Vec3::new(
                    (i & 1) as f32,
                    ((i >> 1) & 1) as f32,
                    0.3 * ((i >> 2) & 1) as f32,
                ))
            })
            .collect();
        let min = corners
            .iter()
            .fold(iced::Point::new(f32::MAX, f32::MAX), |m, p| {
                iced::Point::new(m.x.min(p.x), m.y.min(p.y))
            });
        let max = corners
            .iter()
            .fold(iced::Point::new(f32::MIN, f32::MIN), |m, p| {
                iced::Point::new(m.x.max(p.x), m.y.max(p.y))
            });
        (
            iced::Point::new(min.x - margin, min.y - margin),
            iced::Point::new(max.x + margin, max.y + margin),
        )
    }

    /// Runs `events`, each with where the pointer is, from `state`.
    fn run(
        &self,
        mut state: ModelingViewportState,
        events: &[(iced::Event, iced::Point)],
    ) -> ModelingViewportState {
        for (event, at) in events {
            state = UpdateStateNode {
                data_uuid: self.data,
            }
            .run(
                &ViewportEvent::new(
                    event.clone(),
                    self.bounds,
                    iced::advanced::mouse::Cursor::Available(*at),
                ),
                &state,
                &self.project,
                &common::shown(&self.mesh),
                &self.mesh,
                &None,
                &DrawnPoints::default(),
                &SketchDrawData::default(),
            );
        }
        state
    }

    fn state(&self) -> ModelingViewportState {
        ModelingViewportState {
            view: modeling_workspace::viewport::state::ViewState {
                camera: self.camera.clone(),
                ..Default::default()
            }
            .into(),
            ..ModelingViewportState::default()
        }
    }
}

fn slab() -> PersistentData {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(1 + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(11 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(1 + i),
                        end: Uuid::from_u128(1 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    for (id, operation) in [
        (100, ModelingOperation::Sketch(sketch)),
        (
            101,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(100),
                extent: ExtrudeExtent::Blind { depth: 0.3 },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: format!("Step {id}"),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    pd
}

fn mouse(event: Mouse) -> iced::Event {
    iced::Event::Mouse(event)
}

fn moved(to: iced::Point) -> (iced::Event, iced::Point) {
    (mouse(Mouse::CursorMoved { position: to }), to)
}

/// A press at `from` held for the box hold, then a drag to `to` and its release.
fn held_drag(from: iced::Point, to: iced::Point) -> Vec<(iced::Event, iced::Point)> {
    let start = Instant::now()
        .checked_sub(BOX_HOLD)
        .expect("the clock runs past the hold");
    vec![
        moved(from),
        (mouse(Mouse::ButtonPressed(Button::Left)), from),
        (
            iced::Event::Window(iced::window::Event::RedrawRequested(start)),
            from,
        ),
        (
            iced::Event::Window(iced::window::Event::RedrawRequested(start + BOX_HOLD)),
            from,
        ),
        moved(to),
        (mouse(Mouse::ButtonReleased(Button::Left)), to),
    ]
}

/// A drag from `from` to `to` with Cmd (Ctrl off macOS) held.
fn command_drag(from: iced::Point, to: iced::Point) -> Vec<(iced::Event, iced::Point)> {
    vec![
        (
            iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(Modifiers::COMMAND)),
            from,
        ),
        moved(from),
        (mouse(Mouse::ButtonPressed(Button::Left)), from),
        moved(to),
        (mouse(Mouse::ButtonReleased(Button::Left)), to),
    ]
}

fn counts(state: &ModelingViewportState) -> (usize, usize) {
    let of = |kind| {
        state
            .view
            .selected
            .iter()
            .filter(|p| p.kind == kind)
            .count()
    };
    (of(SubshapeKind::Face), of(SubshapeKind::Edge))
}

#[test]
fn a_crossing_box_inside_a_hole_takes_only_the_disk() {
    use modeling_module::operation::sketch::ResolvedFrame;
    use modeling_module::profile::build_profile;
    use modeling_workspace::viewport::box_select::{BoxDrag, BoxMode};
    use modeling_workspace::viewport::sketch_picks::VisibleSketch;

    let ModelingOperation::Sketch(mut sketch) = slab().steps()[0].operation.clone() else {
        panic!("the slab starts with its sketch")
    };
    let center = Uuid::from_u128(5);
    sketch.points.push((
        center,
        SketchPoint {
            pos: Point2D::new(0.5, 0.5),
            fixed: false,
        },
    ));
    sketch.entities.push((
        Uuid::from_u128(15),
        SketchEntity::Circle {
            center,
            radius: 0.25,
        },
    ));
    let step_id = Uuid::from_u128(100);
    let shown = VisibleSketch {
        step_id,
        profile: Arc::new(build_profile(step_id, &sketch)),
        sketch,
        files: Default::default(),
        frame: ResolvedFrame::world(Plane::XY),
    };
    let view = View::new();
    let crossing = |x, offset: iced::Vector, down: f32| {
        let at = view.screen(Vec3::new(x, 0.5, 0.0)) + iced::Vector::new(0.0, down);
        let mut drag = BoxDrag::new(
            at + offset,
            BoxMode::Field(PickMode::Regions),
            &view.state(),
            &view.mesh,
            std::slice::from_ref(&shown),
            None,
            BOUNDS,
        );
        drag.move_to(at - offset);
        drag.picks.regions
    };
    let disk = shown
        .profile
        .regions
        .iter()
        .find(|r| r.holes.is_empty())
        .unwrap();
    let ring = shown
        .profile
        .regions
        .iter()
        .find(|r| !r.holes.is_empty())
        .unwrap();
    let square = iced::Vector::new(5.0, -5.0);
    for (x, region) in [(0.5, disk), (0.9, ring)] {
        let picks = crossing(x, square, 0.0);
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].1.key, region.key);
    }
    assert_eq!(crossing(0.75, square, 0.0).len(), 2);
    let flat = iced::Vector::new(8.0, -0.5);
    for down in 0..5_u8 {
        let picks = crossing(0.74, flat, f32::from(down));
        assert_eq!(picks.len(), 2, "a flat box over the rim, {down} px down");
    }
}

#[test]
fn a_box_dragged_right_takes_only_the_faces_and_edges_the_view_shows() {
    let view = View::new();
    let (from, to) = view.around(20.0);
    let state = view.run(view.state(), &held_drag(from, to));
    assert_eq!(
        counts(&state),
        (3, 9),
        "three faces and nine edges face the camera"
    );
}

#[test]
fn a_box_dragged_left_also_takes_what_it_crosses() {
    let view = View::new();
    let (min, max) = view.around(20.0);
    let top = view.screen(Vec3::new(0.5, 0.5, 0.3));
    let to = iced::Point::new(top.x, top.y + 3.0);
    let crossing = view.run(
        view.state(),
        &command_drag(iced::Point::new(max.x, top.y), to),
    );
    assert!(crossing.view.selected.iter().any(|p| matches!(
        p.name.tag,
        NameTag::ExtrudeCap {
            side: CapSide::End,
            ..
        }
    )));
    let window = view.run(
        view.state(),
        &command_drag(iced::Point::new(min.x, top.y), to),
    );
    assert!(
        window.view.selected.is_empty(),
        "{:?}",
        window.view.selected
    );
}

#[test]
fn a_held_mouse_press_released_within_the_slop_clicks() {
    let view = View::new();
    let top = view.screen(Vec3::new(0.5, 0.5, 0.3));
    let (empty, _) = view.around(20.0);
    let click = [
        moved(top),
        (mouse(Mouse::ButtonPressed(Button::Left)), top),
        (mouse(Mouse::ButtonReleased(Button::Left)), top),
    ];
    let picked = view.run(view.state(), &click);
    assert_eq!(counts(&picked), (1, 0));
    let jitter = iced::Point::new(empty.x + 3.0, empty.y);
    let held = view.run(picked.clone(), &held_drag(empty, jitter));
    assert!(held.tools.box_drag.is_none());
    assert_eq!(counts(&held), (0, 0), "a click on empty space clears");
}

#[test]
fn a_finger_beside_the_view_cube_turns_to_its_nearest_face_and_a_click_there_reaches_the_view() {
    use iced::touch::{Event as Touch, Finger};
    let view = View::new();
    let square = view.state().view_cube_rect(BOUNDS);
    let above = iced::Point::new(square.center_x(), square.y + 2.0);
    let (id, position) = (Finger(1), above);
    let tap = [
        Touch::FingerPressed { id, position },
        Touch::FingerLifted { id, position },
    ]
    .map(|event| (iced::Event::Touch(event), above));
    let click = [
        Mouse::CursorMoved { position },
        Mouse::ButtonPressed(Button::Left),
        Mouse::ButtonReleased(Button::Left),
    ]
    .map(|event| (iced::Event::Mouse(event), above));

    assert!(view.run(view.state(), &tap).view.view_animation.is_some());
    assert!(view.run(view.state(), &click).view.view_animation.is_none());
}

#[test]
fn a_held_finger_lifted_in_place_keeps_the_selection() {
    use iced::touch::{Event as Touch, Finger};
    let view = View::new();
    let top = view.screen(Vec3::new(0.5, 0.5, 0.3));
    let (empty, _) = view.around(20.0);
    let finger = Finger(1);
    let tap = [
        (
            iced::Event::Touch(Touch::FingerPressed {
                id: finger,
                position: top,
            }),
            top,
        ),
        (
            iced::Event::Touch(Touch::FingerLifted {
                id: finger,
                position: top,
            }),
            top,
        ),
    ];
    let picked = view.run(view.state(), &tap);
    assert_eq!(counts(&picked), (1, 0));
    let start = Instant::now()
        .checked_sub(BOX_HOLD)
        .expect("the clock runs past the hold");
    let redraw = |at| iced::Event::Window(iced::window::Event::RedrawRequested(at));
    let held = view.run(
        picked,
        &[
            (
                iced::Event::Touch(Touch::FingerPressed {
                    id: finger,
                    position: empty,
                }),
                empty,
            ),
            (redraw(start), empty),
            (redraw(start + BOX_HOLD), empty),
            (
                iced::Event::Touch(Touch::FingerLifted {
                    id: finger,
                    position: empty,
                }),
                empty,
            ),
        ],
    );
    assert_eq!(counts(&held), (1, 0));
}

#[test]
fn a_press_dragged_before_the_hold_fills_pans() {
    let view = View::new();
    let top = view.screen(Vec3::new(0.5, 0.5, 0.3));
    let (empty, _) = view.around(20.0);
    let click = [
        moved(top),
        (mouse(Mouse::ButtonPressed(Button::Left)), top),
        (mouse(Mouse::ButtonReleased(Button::Left)), top),
    ];
    let picked = view.run(view.state(), &click);
    let to = iced::Point::new(empty.x + 200.0, empty.y + 200.0);
    let dragged = view.run(
        picked.clone(),
        &[
            moved(empty),
            (mouse(Mouse::ButtonPressed(Button::Left)), empty),
            (
                iced::Event::Window(iced::window::Event::RedrawRequested(Instant::now())),
                empty,
            ),
            moved(iced::Point::new(empty.x + 100.0, empty.y + 100.0)),
            (
                iced::Event::Window(iced::window::Event::RedrawRequested(Instant::now())),
                to,
            ),
            moved(to),
            (mouse(Mouse::ButtonReleased(Button::Left)), to),
        ],
    );
    assert!(dragged.tools.box_drag.is_none());
    assert_eq!(dragged.view.selected, picked.view.selected);
    assert_ne!(
        dragged.view.camera.target, picked.view.camera.target,
        "the drag pans"
    );
}

#[test]
fn a_held_press_on_a_face_a_points_field_takes_picks_it() {
    let view = View::new();
    let top = view.screen(Vec3::new(0.5, 0.5, 0.3));
    let state = ModelingViewportState {
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Points,
            ..(*view.state().inbox).clone()
        }
        .into(),
        ..view.state()
    };
    let held = view.run(state, &held_drag(top, top));
    assert!(held.tools.box_drag.is_none());
    assert!(
        matches!(held.view.picked_points.as_slice(), [PointPick::Face { .. }]),
        "{:?}",
        held.view.picked_points
    );
}

#[test]
fn a_command_drag_on_a_face_boxes_in_a_field_taking_several_picks() {
    let view = View::new();
    let top = view.screen(Vec3::new(0.5, 0.5, 0.3));
    let (_, max) = view.around(20.0);
    let state = ModelingViewportState {
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Edges,
            ..(*view.state().inbox).clone()
        }
        .into(),
        ..view.state()
    };
    let boxed = view.run(state.clone(), &command_drag(top, max));
    assert_eq!(
        boxed.view.camera.target, state.view.camera.target,
        "the drag boxes"
    );
    assert!(!boxed.view.selected.is_empty());
    let single = ModelingViewportState {
        inbox: modeling_workspace::viewport::state::Inbox {
            pick_mode: PickMode::Faces,
            single_pick: true,
            ..(*view.state().inbox).clone()
        }
        .into(),
        ..view.state()
    };
    let panned = view.run(single.clone(), &command_drag(top, max));
    assert!(
        panned.view.selected.is_empty(),
        "{:?}",
        panned.view.selected
    );
    assert_ne!(
        panned.view.camera.target, single.view.camera.target,
        "the drag pans"
    );
}

const DATUM: u128 = 300;

/// The slab under a datum 1 above it, whose square reaches past the slab.
fn slab_under_a_datum() -> PersistentData {
    let mut pd = slab();
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(DATUM),
        before: None,
        name: "Datum".into(),
        operation: ModelingOperation::Datum(modeling_module::operation::datum::DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 1.0,
            ..Default::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    pd
}

/// A spot of the datum where nothing else lies, checked against the pick list.
fn datum_only(view: &View) -> iced::Point {
    use modeling_workspace::viewport::pick_list::{candidates, PickCandidate};
    use modeling_workspace::viewport::plane_pick::PlaneCandidate;
    let datum = [PickCandidate::Plane(PlaneCandidate::Datum(
        Uuid::from_u128(DATUM),
    ))];
    [(-0.5, -0.5), (-0.5, 0.5), (0.5, -0.5)]
        .into_iter()
        .map(|(x, y)| view.screen(Vec3::new(x, y, 1.0)))
        .find(|at| candidates(&view.state(), &[], &view.mesh, *at, view.bounds) == datum)
        .expect("the datum reaches past the slab somewhere")
}

/// The corner of the box around the slab farther from `from`.
fn across(view: &View, from: iced::Point) -> iced::Point {
    let (min, max) = view.around(20.0);
    [min, max]
        .into_iter()
        .max_by(|a, b| a.distance(from).total_cmp(&b.distance(from)))
        .expect("two corners")
}

#[test]
fn a_held_press_on_a_datum_draws_a_box() {
    let view = View::of(slab_under_a_datum(), BOUNDS);
    let from = datum_only(&view);
    let state = view.run(view.state(), &held_drag(from, across(&view, from)));
    assert_ne!(counts(&state), (0, 0), "{:?}", state.tools.pick_list);
}

#[test]
fn a_command_drag_from_a_datum_draws_a_box() {
    let view = View::of(slab_under_a_datum(), BOUNDS);
    let from = datum_only(&view);
    let state = view.run(view.state(), &command_drag(from, across(&view, from)));
    assert_ne!(counts(&state), (0, 0));
}

#[test]
fn a_finger_held_on_a_datum_at_phone_size_draws_a_box() {
    use iced::touch::{Event as Touch, Finger};
    let phone = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(390.0, 844.0));
    let view = View::of(slab_under_a_datum(), phone);
    let from = datum_only(&view);
    let to = across(&view, from);
    let start = Instant::now()
        .checked_sub(BOX_HOLD)
        .expect("the clock runs past the hold");
    let redraw = |at| iced::Event::Window(iced::window::Event::RedrawRequested(at));
    let finger = Finger(1);
    let state = view.run(
        view.state(),
        &[
            (
                iced::Event::Touch(Touch::FingerPressed {
                    id: finger,
                    position: from,
                }),
                from,
            ),
            (redraw(start), from),
            (redraw(start + BOX_HOLD), from),
            (
                iced::Event::Touch(Touch::FingerMoved {
                    id: finger,
                    position: to,
                }),
                to,
            ),
            (
                iced::Event::Touch(Touch::FingerLifted {
                    id: finger,
                    position: to,
                }),
                to,
            ),
        ],
    );
    assert_ne!(counts(&state), (0, 0), "{:?}", state.tools.pick_list);
}

/// The screen box around the part of the slab up to `corner`, `margin` px outside it.
fn around_part(view: &View, corner: Vec3, margin: f32) -> (iced::Point, iced::Point) {
    let points: Vec<iced::Point> = (0..8)
        .map(|i| {
            view.screen(corner * Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, (i >> 2) as f32))
        })
        .collect();
    let min = points
        .iter()
        .fold(iced::Point::new(f32::MAX, f32::MAX), |m, p| {
            iced::Point::new(m.x.min(p.x), m.y.min(p.y))
        });
    let max = points
        .iter()
        .fold(iced::Point::new(f32::MIN, f32::MIN), |m, p| {
            iced::Point::new(m.x.max(p.x), m.y.max(p.y))
        });
    (
        iced::Point::new(min.x - margin, min.y - margin),
        iced::Point::new(max.x + margin, max.y + margin),
    )
}

#[test]
fn a_box_around_what_sections_keep_takes_the_faces_left_in_view() {
    use modeling_module::section_view::{SectionPlane, SectionView};
    let view = View::new();
    let section = |plane, offset| SectionView {
        id: Uuid::new_v4(),
        name: String::new(),
        plane: SectionPlane::World(plane),
        offset,
        eye: view.camera.pos.to_array(),
        flip: false,
        shown: true,
    };
    // The cut hides the side facing +X, the top shows a cap once the XY section cuts too.
    for (sections, kept, faces) in [
        (vec![section(Plane::YZ, 0.5)], Vec3::new(0.5, 1.0, 0.3), 2),
        (
            vec![section(Plane::YZ, 0.5), section(Plane::XY, 0.15)],
            Vec3::new(0.5, 1.0, 0.15),
            1,
        ),
    ] {
        let mut state = view.state();
        state.inbox.sections = sections;
        let (from, to) = around_part(&view, kept, 10.0);
        let state = view.run(state, &held_drag(from, to));
        assert_eq!(counts(&state).0, faces, "faces taken with {kept} kept");
    }
}

#[test]
fn a_box_takes_nothing_of_a_body_cut_away_where_it_touches_another() {
    use modeling_module::section_view::{SectionPlane, SectionView};
    // A wider slab under the slab, touching it on XY.
    let mut steps = slab();
    let ModelingOperation::Sketch(mut wider) = steps.steps()[0].operation.clone() else {
        panic!("the slab starts with its sketch")
    };
    for (_, point) in &mut wider.points {
        point.pos = Point2D::new(
            point.pos.x.mul_add(1.2, -0.1),
            point.pos.y.mul_add(1.2, -0.1),
        );
    }
    let down = Extrude {
        sketch_id: Uuid::from_u128(200),
        extent: ExtrudeExtent::Blind { depth: -0.1 },
        picked_mode: Some(ExtrudeMode::NewBody),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    for (id, operation) in [
        (200, ModelingOperation::Sketch(wider)),
        (201, ModelingOperation::Extrude(down)),
    ] {
        steps.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: format!("Step {id}"),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    let view = View::of(steps, BOUNDS);
    let (from, to) = (iced::Point::new(2.0, 2.0), iced::Point::new(798.0, 798.0));
    for flip in [false, true] {
        let mut state = view.state();
        state.inbox.sections = vec![SectionView {
            id: Uuid::new_v4(),
            name: String::new(),
            plane: SectionPlane::World(Plane::XY),
            offset: 0.0,
            eye: view.camera.pos.to_array(),
            flip,
            shown: true,
        }];
        let state = view.run(state, &held_drag(from, to));
        assert_eq!(counts(&state), (3, 9), "one slab as seen, flipped {flip}");
    }
}
