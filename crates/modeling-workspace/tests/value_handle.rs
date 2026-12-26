use glam::Vec3;
use modeling_module::number::Number;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget, SecondSize, Uneven};
use modeling_module::operation::draft::DraftFaces;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_pattern::PatternValue;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::tool::sizes::Rounding;
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_workspace::viewport::camera::{Camera, StandardView};
use modeling_workspace::viewport::scene_nodes::{rich_mesh, RichMesh};
use modeling_workspace::viewport::value_handle::{
    value_handle, HandleShape, HandleTarget, ValueDrag, ValueHandle,
};
use module::DataSection;
use uuid::Uuid;

const SKETCH: u128 = 1;
const DRAFT: u128 = 9;

/// A unit square on XY, one corner at the origin.
fn unit_square() -> Sketch {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4u128)
            .map(|i| {
                let (x, y) = corners[i as usize];
                (
                    Uuid::from_u128(10 + i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(20 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(10 + i),
                        end: Uuid::from_u128(10 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    }
}

fn extrude(extent: ExtrudeExtent, mode: Option<ExtrudeMode>) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(SKETCH),
        extent,
        picked_mode: mode,
        ..Extrude::default()
    })
}

/// The unit square sketch, followed by a unit cube when `cube` is set.
fn model(cube: bool) -> PersistentData {
    let mut pd = PersistentData::default();
    let mut steps = vec![(SKETCH, ModelingOperation::Sketch(unit_square()))];
    if cube {
        steps.push((
            2,
            extrude(ExtrudeExtent::Blind { depth: 1.0 }, Some(ExtrudeMode::Add)),
        ));
    }
    for (id, operation) in steps {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: String::new(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    pd
}

/// The mesh of `pd` while a new step running `operation` previews in its dialog.
fn previewed(pd: &PersistentData, operation: ModelingOperation) -> RichMesh {
    let session = SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(DRAFT),
                name: String::new(),
                operation,
                part_number: None,
                expressions: vec![],
                suppressed: false,
                merged: false,
                joins_touching: true,
                piece_marks: vec![],
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    rich_mesh(&pd.build_session(&session))
}

fn handle_of(pd: &PersistentData, operation: &ModelingOperation) -> ValueHandle {
    value_handle(
        Uuid::from_u128(DRAFT),
        operation,
        &previewed(pd, operation.clone()),
        None,
    )
    .expect("the previewed step has a handle")
}

fn close(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-4
}

#[test]
fn an_extrude_arrow_sits_on_its_end_face_and_moves_with_the_depth() {
    let operation = extrude(ExtrudeExtent::Blind { depth: 3.0 }, Some(ExtrudeMode::Add));
    let handle = handle_of(&model(false), &operation);
    assert_eq!(handle.number, Number::Depth);
    assert!(close(handle.at(3.0), Vec3::new(0.5, 0.5, 3.0)));
    assert!(close(handle.at(5.0), Vec3::new(0.5, 0.5, 5.0)));
}

#[test]
fn a_symmetric_extrude_arrow_moves_half_the_depth() {
    let operation = extrude(
        ExtrudeExtent::Symmetric { depth: 2.0 },
        Some(ExtrudeMode::Add),
    );
    let handle = handle_of(&model(false), &operation);
    assert!(close(handle.at(2.0), Vec3::new(0.5, 0.5, 1.0)));
}

#[test]
fn a_negative_depth_puts_the_arrow_behind_the_sketch_plane() {
    let operation = extrude(ExtrudeExtent::Blind { depth: -0.5 }, None);
    let handle = handle_of(&model(true), &operation);
    assert!(close(handle.at(-0.5), Vec3::new(0.5, 0.5, -0.5)));
}

#[test]
fn a_fillet_arrow_moves_with_the_rounded_face() {
    let pd = model(true);
    let corner = rich_mesh(&pd.build())
        .edges
        .into_iter()
        .find(|e| e.polyline.iter().all(|p| p.x > 0.99 && p.y > 0.99))
        .expect("the cube has a vertical edge at (1, 1)");
    let operation = ModelingOperation::Fillet(Fillet::new(
        0.25,
        FilletTarget::Edges(vec![TopoRef {
            name: corner.name.clone(),
            selector: RefSelector::Single,
            fingerprint: corner.fingerprint,
            adjacency: vec![],
        }]),
    ));
    let handle = handle_of(&pd, &operation);
    // A fillet of radius r rounds about the vertical axis at (1 - r, 1 - r).
    for radius in [0.25, 0.5] {
        let at = handle.at(radius);
        let axis = glam::Vec2::splat(1.0 - radius as f32);
        assert!(
            (at.truncate().distance(axis) - radius as f32).abs() < 0.01,
            "{radius}: {at}"
        );
        assert!((at.z - 0.5).abs() < 1e-3, "{at}");
    }
}

#[test]
fn a_second_distance_without_a_place_gets_no_handle_instead_of_that_of_the_first() {
    let pd = model(true);
    let corner = rich_mesh(&pd.build())
        .edges
        .into_iter()
        .find(|e| e.polyline.iter().all(|p| p.x > 0.99 && p.y > 0.99))
        .expect("the cube has a vertical edge at (1, 1)");
    let edge = TopoRef {
        name: corner.name.clone(),
        selector: RefSelector::Single,
        fingerprint: corner.fingerprint,
        adjacency: vec![],
    };
    let operation = ModelingOperation::Chamfer(Chamfer {
        uneven: Some(Box::new(Uneven {
            size: SecondSize::Distance(0.5),
            sides: vec![],
            flip: false,
        })),
        ..Chamfer::new(0.25, ChamferTarget::Edges(vec![edge]))
    });
    let mut mesh = previewed(&pd, operation.clone());
    let number_of = |mesh: &RichMesh| {
        let step = Uuid::from_u128(DRAFT);
        value_handle(step, &operation, mesh, Some(Number::SecondDistance)).map(|h| h.number)
    };
    assert_eq!(number_of(&mesh), Some(Number::SecondDistance));
    let preview = mesh.preview.as_mut().expect("the draft previews");
    preview.number_handles.clear();
    assert_eq!(number_of(&mesh), None);
}

/// A cylinder of radius 15 and height 20 standing on the origin.
fn cylinder() -> PersistentData {
    let mut pd = PersistentData::default();
    let circle = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            Uuid::from_u128(10),
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(20),
            SketchEntity::Circle {
                center: Uuid::from_u128(10),
                radius: 15.0,
            },
        )],
        ..unit_square()
    };
    for (id, operation) in [
        (SKETCH, ModelingOperation::Sketch(circle)),
        (
            2,
            extrude(ExtrudeExtent::Blind { depth: 20.0 }, Some(ExtrudeMode::Add)),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: String::new(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    pd
}

#[test]
fn a_chamfer_arrow_of_a_circular_edge_starts_on_the_edge() {
    let pd = cylinder();
    let rim = rich_mesh(&pd.build())
        .edges
        .into_iter()
        .find(|e| e.polyline.iter().all(|p| (p.z - 20.0).abs() < 1e-3))
        .expect("the cylinder has a top rim");
    let operation = ModelingOperation::Chamfer(Chamfer::new(
        5.0,
        ChamferTarget::Edges(vec![TopoRef {
            name: rim.name.clone(),
            selector: RefSelector::Single,
            fingerprint: rim.fingerprint,
            adjacency: vec![],
        }]),
    ));
    let handle = handle_of(&pd, &operation);
    let start = handle.at(0.0);
    assert!((start.truncate().length() - 15.0).abs() < 1e-3, "{start}");
    assert!((start.z - 20.0).abs() < 1e-3, "{start}");
    // A failing size keeps this anchor, so a size of 25 stays within 25 mm of the edge.
    let far = handle.at(25.0);
    assert!(far.distance(start) <= 25.0, "{far}");
}

#[test]
fn a_shell_arrow_moves_an_inner_wall_with_the_thickness() {
    let pd = model(true);
    let top = rich_mesh(&pd.build())
        .faces
        .into_iter()
        .find(|f| (f.fingerprint.centroid[2] - 1.0).abs() < 1e-6)
        .expect("the cube has a top face");
    let operation = ModelingOperation::Shell(Shell {
        thickness: -0.1,
        faces: vec![TopoRef {
            name: top.name.clone(),
            selector: RefSelector::Single,
            fingerprint: top.fingerprint,
            adjacency: vec![],
        }],
    });
    let handle = handle_of(&pd, &operation);
    // The arrow starts on an outer wall of the unit cube and moves straight inward.
    let (outer, inner) = (handle.at(0.0), handle.at(0.1));
    let depth = |p: Vec3| p.min(Vec3::ONE - p).min_element();
    assert!(depth(outer).abs() < 1e-3, "{outer}");
    assert!((depth(inner) - 0.1).abs() < 1e-3, "{inner}");
    assert!((outer.distance(inner) - 0.1).abs() < 1e-3);
}

fn bounds() -> iced::Rectangle {
    iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 800.0))
}

fn screen(camera: &Camera, p: Vec3) -> iced::Point {
    camera
        .world_to_screen(p.to_array().map(f64::from), bounds())
        .expect("in view")
}

fn iso() -> Camera {
    let mut camera = Camera::default();
    camera.set_view(StandardView::Iso);
    camera.set_aspect(800.0, 800.0);
    camera
}

fn arrow(number: Number, value: f64, direction: Vec3) -> ValueHandle {
    ValueHandle {
        target: HandleTarget::Step(Uuid::nil()),
        number,
        value,
        shape: HandleShape::Arrow {
            zero: Vec3::ZERO,
            direction,
        },
    }
}

/// Drags `handle` from where it sits at its value to where it sits at `to`.
fn drag_to(camera: &Camera, handle: ValueHandle, to: f64, fine: bool) -> (ValueDrag, Option<f64>) {
    drag_in(camera, handle, to, fine, Rounding::Millimeters)
}

fn drag_in(
    camera: &Camera,
    handle: ValueHandle,
    to: f64,
    fine: bool,
    rounding: Rounding,
) -> (ValueDrag, Option<f64>) {
    let mut drag = ValueDrag::new(
        handle.clone(),
        camera,
        bounds(),
        screen(camera, handle.at(handle.value)),
        false,
        rounding,
    );
    let dragged = drag.update(camera, bounds(), screen(camera, handle.at(to)), fine, None);
    (drag, dragged.map(|d| d.value))
}

#[test]
fn a_fine_arrow_drag_follows_the_cursor_along_the_arrow() {
    let camera = iso();
    let handle = arrow(Number::Depth, 2.0, Vec3::new(0.0, 0.0, 0.5));
    let (_, value) = drag_to(&camera, handle, 3.3, true);
    let value = value.expect("the view answers the drag");
    assert!((value - 3.3).abs() < 0.05, "{value}");
}

#[test]
fn an_arrow_drags_to_round_inches_in_a_document_in_inches() {
    let camera = iso();
    let handle = arrow(Number::Depth, 25.4, Vec3::Z);
    let (drag, value) = drag_in(&camera, handle.clone(), 63.0, false, Rounding::Inches);
    let (value, step) = (
        value.expect("a drag") / 25.4,
        drag.step.expect("a step") / 25.4,
    );
    assert!(
        (value - 2.4).abs() < 1e-9 && (step - 0.2).abs() < 1e-9,
        "{value} {step}"
    );

    let (drag, value) = drag_in(&camera, handle, 27.0, false, Rounding::Inches);
    let (value, step) = (
        value.expect("a drag") / 25.4,
        drag.step.expect("a step") / 25.4,
    );
    let steps = value / step;
    assert!((steps - steps.round()).abs() < 1e-9, "{value} {step}");
    let nice = [1.0, 2.0, 5.0].into_iter().any(|first| {
        let power = (step / first).log10();
        (power - power.round()).abs() < 1e-9
    });
    assert!(nice && step < 0.2, "{step}");
}

#[test]
fn a_radius_dragged_past_zero_keeps_its_last_value() {
    let camera = iso();
    let handle = arrow(Number::Radius, 2.0, Vec3::Z);
    let (drag, value) = drag_to(&camera, handle, -1.0, false);
    assert_eq!(value, None);
    assert!((drag.value - 2.0).abs() < 1e-9);
}

#[test]
fn an_arc_drag_turns_the_angle_in_15_degree_steps() {
    let camera = iso();
    let handle = ValueHandle {
        target: HandleTarget::Step(Uuid::nil()),
        number: Number::Angle,
        value: 90.0,
        shape: HandleShape::Arc {
            center: Vec3::ZERO,
            axis: Vec3::Z,
            from: Vec3::X * 20.0,
            both_ways: false,
            range: [-360.0, 360.0],
        },
    };
    assert!(close(handle.at(90.0), Vec3::Y * 20.0));
    let (_, value) = drag_to(&camera, handle, 128.0, false);
    assert_eq!(value, Some(135.0));
}

#[test]
fn a_symmetric_arc_knob_sits_at_half_the_angle_and_turns_it_twice_as_fast() {
    let camera = iso();
    let handle = ValueHandle {
        target: HandleTarget::Step(Uuid::nil()),
        number: Number::Angle,
        value: 90.0,
        shape: HandleShape::Arc {
            center: Vec3::ZERO,
            axis: Vec3::Z,
            from: Vec3::X * 20.0,
            both_ways: true,
            range: [-360.0, 360.0],
        },
    };
    assert!(close(
        handle.at(90.0),
        Vec3::new(1.0, 1.0, 0.0).normalize() * 20.0
    ));
    let (_, value) = drag_to(&camera, handle, 150.0, false);
    assert_eq!(value, Some(150.0));
}

#[test]
fn an_arc_drag_stops_at_the_end_of_its_range() {
    let camera = iso();
    let handle = ValueHandle {
        target: HandleTarget::Step(Uuid::nil()),
        number: Number::Angle,
        value: 90.0,
        shape: HandleShape::Arc {
            center: Vec3::ZERO,
            axis: Vec3::Z,
            from: Vec3::X * 20.0,
            both_ways: false,
            range: [0.0, 100.0],
        },
    };
    let (drag, value) = drag_to(&camera, handle, 128.0, false);
    assert_eq!(value, Some(100.0));
    assert!((drag.value - 100.0).abs() < 1e-9);
}

#[test]
fn a_count_knob_turns_one_instance_per_step_in_whole_numbers_also_when_fine() {
    let camera = iso();
    let handle = ValueHandle {
        target: HandleTarget::Pattern(PatternValue::Count),
        number: Number::Count,
        value: 6.0,
        shape: HandleShape::Steps {
            center: Vec3::ZERO,
            axis: Vec3::Z,
            from: Vec3::X,
            step: 30.0,
        },
    };
    let (_, value) = drag_to(&camera, handle, 7.4, true);
    assert_eq!(value, Some(7.0));
}

/// A front view straight onto XZ that spans `height` millimeters across the view.
fn front(height: f32) -> Camera {
    let mut camera = iso();
    camera.set_view(StandardView::Front);
    camera.projection = modeling_workspace::viewport::camera::Projection::Orthographic { height };
    camera
}

#[test]
fn an_arrow_drag_snaps_coarser_the_farther_it_goes_and_finer_toward_zero() {
    let camera = front(150.0);
    for (from, to, snapped) in [
        (20.0, 21.3, 21.0),
        (20.0, 46.6, 46.0),
        (20.0, 93.0, 95.0),
        (20.0, 3.3, 3.0),
        (20.9, 30.7, 30.0),
    ] {
        let handle = arrow(Number::Depth, from, Vec3::Z);
        let (_, value) = drag_to(&camera, handle, to, false);
        let value = value.expect("the view answers the drag");
        assert!((value - snapped).abs() < 1e-6, "{from} to {to}: {value}");
    }
}

#[test]
fn zoomed_out_an_arrow_drag_snaps_coarser_than_its_length() {
    let camera = front(4000.0);
    let handle = arrow(Number::Depth, 2.0, Vec3::Z);
    let (drag, value) = drag_to(&camera, handle, 13.0, false);
    assert_eq!(value, Some(20.0));
    assert_eq!(drag.step, Some(20.0));
}

#[test]
fn zoomed_out_a_finger_drags_a_small_length_by_1_mm_steps() {
    let camera = front(4000.0);
    let handle = arrow(Number::Radius, 2.0, Vec3::Z);
    let press = screen(&camera, handle.at(2.0));
    let mut drag = ValueDrag::new(
        handle,
        &camera,
        bounds(),
        press,
        true,
        Rounding::Millimeters,
    );
    let below = iced::Point::new(press.x, press.y + 8.0);
    let dragged = drag.update(&camera, bounds(), below, false, None);
    assert_eq!(dragged.map(|d| d.value), Some(1.0));
}

#[test]
fn a_finger_pulls_an_arrow_of_an_exploded_view_as_far_as_it_travels() {
    let camera = front(400.0);
    for (from, to) in [(0.0, 55.0), (0.0, -55.0), (40.0, 12.0)] {
        let handle = ValueHandle {
            target: HandleTarget::Explode(2),
            ..arrow(Number::Distance, from, Vec3::Z)
        };
        let press = screen(&camera, handle.at(from));

        let end = screen(&camera, handle.at(to));
        let mut drag = ValueDrag::new(
            handle,
            &camera,
            bounds(),
            press,
            true,
            Rounding::Millimeters,
        );
        let dragged = drag.update(&camera, bounds(), end, false, None);
        let value = dragged.expect("the view answers the drag").value;
        let step = drag.step.expect("the drag snaps");
        assert!(step <= 10.0, "{from} to {to} snaps by {step}");
        assert!(
            (value - to).abs() <= step / 2.0 + 0.05,
            "{from} to {to}: {value}"
        );
    }
}

#[test]
fn an_arc_drag_on_a_large_knob_circle_turns_in_5_degree_steps() {
    let mut camera = iso();
    camera.set_view(StandardView::Top);
    camera.projection =
        modeling_workspace::viewport::camera::Projection::Orthographic { height: 4.0 };
    let handle = ValueHandle {
        target: HandleTarget::Step(Uuid::nil()),
        number: Number::Angle,
        value: 90.0,
        shape: HandleShape::Arc {
            center: Vec3::ZERO,
            axis: Vec3::Z,
            from: Vec3::X,
            both_ways: false,
            range: [-360.0, 360.0],
        },
    };
    let (_, value) = drag_to(&camera, handle, 128.0, false);
    assert_eq!(value, Some(130.0));
}

#[test]
fn a_count_dragged_far_below_two_in_one_move_stops_at_two() {
    let camera = iso();
    let handle = ValueHandle {
        target: HandleTarget::Pattern(PatternValue::Count),
        number: Number::Count,
        value: 6.0,
        shape: HandleShape::Knob {
            zero: Vec3::ZERO,
            direction: Vec3::X,
        },
    };
    let (_, value) = drag_to(&camera, handle, -3.0, false);
    assert_eq!(value, Some(2.0));
}

/// A path 20 mm up from the origin, around half a circle of radius 10 and back down, seen from the front.
fn hook(number: Number, value: f64, whole: f64) -> ValueHandle {
    let bend = std::f64::consts::PI * 10.0;
    let length = 40.0 + bend;
    let mut points = vec![(0.0, Vec3::ZERO)];
    points.extend((0..=60).map(|i| {
        let turn = std::f32::consts::PI * i as f32 / 60.0;
        let at = Vec3::new(10.0 - 10.0 * turn.cos(), 0.0, 20.0 + 10.0 * turn.sin());
        (20.0 + bend * f64::from(i) / 60.0, at)
    }));
    points.push((length, Vec3::new(20.0, 0.0, 0.0)));
    let scale = whole / length;
    ValueHandle {
        target: HandleTarget::Step(Uuid::nil()),
        number,
        value,
        shape: HandleShape::Path(points.iter().map(|(at, p)| (at * scale, *p)).collect()),
    }
}

#[test]
fn a_path_handle_follows_the_cursor_around_a_bend_to_the_paths_end() {
    let camera = front(80.0);
    let whole = 40.0 + std::f64::consts::PI * 10.0;
    let handle = hook(Number::Distance, 10.0, whole);
    assert!(close(handle.at(10.0), Vec3::new(0.0, 0.0, 10.0)));
    let middle = whole / 2.0;
    assert!(close(handle.at(middle), Vec3::new(10.0, 0.0, 30.0)));
    for to in [15.0, 25.0, middle, 50.0, 60.0] {
        let (_, value) = drag_to(&camera, handle.clone(), to, true);
        let value = value.expect("the view answers the drag");
        assert!((value - to).abs() < 0.05, "{value} instead of {to}");
    }
    // Past the end it stops there, though the length is no round step.
    let from = screen(&camera, handle.at(10.0));
    let mut drag = ValueDrag::new(
        handle,
        &camera,
        bounds(),
        from,
        false,
        Rounding::Millimeters,
    );
    let past = screen(&camera, Vec3::new(20.0, 0.0, -15.0));
    let dragged = drag.update(&camera, bounds(), past, false, None);
    assert_eq!(dragged.map(|d| d.value), Some(whole));
}

#[test]
fn a_share_drags_in_whole_percent() {
    let camera = front(80.0);
    let handle = hook(Number::Share, 20.0, 100.0);
    let (_, value) = drag_to(&camera, handle, 43.3, false);
    assert_eq!(value, Some(43.0));
}

/// Where a path closes, both of its ends lie under the cursor.
#[test]
fn a_path_handle_stays_near_its_value_where_the_path_closes() {
    let camera = front(80.0);
    let ring = |i: u32| {
        let turn = std::f32::consts::TAU * i as f32 / 60.0;
        let at = Vec3::new(20.0 * turn.cos(), 0.0, 20.0 * turn.sin());
        (f64::from(i) / 0.6, at)
    };
    for (value, least, most) in [(90.0, 98.0, 100.0), (10.0, 0.0, 10.0)] {
        let handle = ValueHandle {
            target: HandleTarget::Step(Uuid::nil()),
            number: Number::Share,
            value,
            shape: HandleShape::Path((0..=60).map(ring).collect()),
        };
        let from = screen(&camera, handle.at(value));
        let mut drag = ValueDrag::new(
            handle,
            &camera,
            bounds(),
            from,
            false,
            Rounding::Millimeters,
        );
        // A little to either side of the seam.
        for z in [-0.5, 0.5] {
            let at = screen(&camera, Vec3::new(20.0, 0.0, z));
            let dragged = drag.update(&camera, bounds(), at, true, None);
            // At the very start the handle keeps its value, as no part is left there.
            let dragged = dragged.map_or(value, |d| d.value);
            assert!((least..=most).contains(&dragged), "{dragged} from {value}");
        }
    }
}

#[test]
fn a_finger_turns_a_small_arc_only_once_clear_of_its_axis() {
    let mut camera = iso();
    camera.set_view(StandardView::Top);
    let unit = camera.world_per_pixel_at(Vec3::ZERO, bounds().height);
    let at = |right: f32, up: f32| screen(&camera, Vec3::new(right, up, 0.0) * unit);
    let handle = ValueHandle {
        target: HandleTarget::Step(Uuid::nil()),
        number: Number::Angle,
        value: 135.0,
        shape: HandleShape::Arc {
            center: Vec3::ZERO,
            axis: Vec3::Z,
            from: Vec3::NEG_Y * 5.0 * unit,
            both_ways: false,
            range: [-360.0, 360.0],
        },
    };
    let turned = |touch| {
        let mut drag = ValueDrag::new(
            handle.clone(),
            &camera,
            bounds(),
            at(5.0, 0.0),
            touch,
            Rounding::Millimeters,
        );
        [(-8.0, -1.0), (-20.0, 0.0), (0.0, -20.0)].map(|(right, up)| {
            let _ = drag.update(&camera, bounds(), at(right, up), false, None);
            drag.value
        })
    };
    assert_eq!(turned(true), [135.0, 135.0, 225.0]);
    assert_eq!(turned(false), [-45.0, -45.0, 45.0]);
}

/// The +X side of the unit cube, tilted by `degrees` about XY.
fn tilted_side(pd: &PersistentData, degrees: f64, flipped: bool) -> ModelingOperation {
    let side = rich_mesh(&pd.build())
        .faces
        .into_iter()
        .find(|f| (f.fingerprint.centroid[0] - 1.0).abs() < 1e-6)
        .expect("the cube has a side")
        .clone();
    ModelingOperation::Draft(DraftFaces {
        faces: vec![TopoRef {
            name: side.name.clone(),
            selector: RefSelector::Single,
            fingerprint: side.fingerprint,
            adjacency: vec![],
        }],
        neutral: Some(SketchPlane::World(Plane::XY)),
        flipped,
        angle: degrees.to_radians(),
    })
}

#[test]
fn a_draft_knob_turns_with_the_side_about_the_neutral_plane() {
    let pd = model(true);
    for flipped in [false, true] {
        let handle = handle_of(&pd, &tilted_side(&pd, 10.0, flipped));
        assert!(handle.at(0.0).distance(Vec3::new(1.0, 0.5, 1.0)) < 1e-3);
        let sine = 10f32.to_radians().sin() * if flipped { -1.0 } else { 1.0 };
        let knob = Vec3::new(1.0 - sine, 0.5, 10f32.to_radians().cos());
        assert!(handle.at(10.0).distance(knob) < 1e-3, "{}", handle.at(10.0));
    }
}

#[test]
fn a_draft_knob_steps_by_whole_degrees() {
    let camera = iso();
    let handle = ValueHandle {
        target: HandleTarget::Step(Uuid::nil()),
        number: Number::DraftAngle,
        value: 3.0,
        shape: HandleShape::Arc {
            center: Vec3::ZERO,
            axis: Vec3::Z,
            from: Vec3::X * 20.0,
            both_ways: false,
            range: [-89.0, 89.0],
        },
    };
    let (_, value) = drag_to(&camera, handle, 8.2, false);
    assert_eq!(value, Some(8.0));
}
