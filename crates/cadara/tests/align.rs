//! Align in the Move dialog of a Part, driven without a window (`docs/specs/align.md`).
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::move_body::{Align, AlignTo, MoveBody};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::session_data::Draft;
use modeling_module::snap::{FaceNormal, SnapGeometry};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::PickMode;
use nalgebra::{Point3, Vector3};

/// A 40 x 25 x 10 mm base with a corner at the origin.
const BASE_TOP: [f64; 3] = [20.0, 12.5, 10.0];

fn draft(part: &WorkspaceHarness) -> Option<Draft> {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    data.session_data.draft.clone()
}

fn drafted(part: &WorkspaceHarness) -> MoveBody {
    match draft(part).expect("a draft is open").item.operation {
        ModelingOperation::Move(m) => m,
        other => panic!("expected a move, got {other:?}"),
    }
}

fn align(part: &WorkspaceHarness) -> Align {
    *drafted(part).align.expect("the move aligns")
}

fn model(part: &WorkspaceHarness) -> std::sync::Arc<BuiltModel> {
    let state = part.view_state();
    let model = state.view.model.as_ref().expect("the view shows a model");
    std::sync::Arc::clone(&model.0)
}

/// Waits for a build running beside the view until `done` finds what it looks for.
#[track_caller]
fn until(part: &mut WorkspaceHarness, done: impl Fn(&WorkspaceHarness) -> bool) {
    let start = std::time::Instant::now();
    while !done(part) {
        assert!(
            start.elapsed().as_secs() < 10,
            "still {:?} {:?}\n{}",
            face(part, 1, Vector3::z()),
            face(part, 1, -Vector3::z()),
            part.dump().join("\n")
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
        part.move_to(iced::Point::new(3.0, 3.0));
    }
}

/// Waits until the board's face looking along `looks` is level with its middle at `at`.
#[track_caller]
fn lands(part: &mut WorkspaceHarness, looks: Vector3<f64>, at: [f64; 3]) {
    until(part, |part| {
        let (center, normal) = face(part, 1, looks);
        (Point3::from(center) - Point3::from(at)).norm() < 1e-6 && (normal - looks).norm() < 1e-9
    });
}

/// Waits until the draft's status says `text`.
#[track_caller]
fn says(part: &mut WorkspaceHarness, text: &str) {
    until(part, |part| {
        part.dump().iter().any(|line| line.contains(text))
    });
}

fn block(part: &mut WorkspaceHarness, (min, max): ((f64, f64), (f64, f64)), depth: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(min.0, min.1);
    part.click_sketch(max.0, max.1);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{depth}"));
    part.msg("accept");
}

/// The base and a 20 x 16 x 4 mm board beside it at an odd angle.
fn base_and_board() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    block(&mut part, ((0.0, 0.0), (40.0, 25.0)), 10.0);
    block(&mut part, ((60.0, 0.0), (80.0, 16.0)), 4.0);
    assert_eq!(model(&part).bodies.len(), 2);
    part.msg("add:move");
    part.click_world([70.0, 8.0, 4.0]);
    part.msg("value:rotate_x=17");
    part.msg("value:rotate_y=-9");
    part.msg("value:z=20");
    part.msg("accept");
    part.msg("fit");
    part
}

/// The middle and normal of the largest flat face of body `index` looking most along `looks`.
fn face(part: &WorkspaceHarness, index: usize, looks: Vector3<f64>) -> ([f64; 3], Vector3<f64>) {
    let model = model(part);
    model.bodies[index]
        .shape
        .faces()
        .filter_map(|f| {
            let center = modeling_module::snap::face_center(&f)?;
            Some((center.into(), FaceNormal::Outward.of(&f)?))
        })
        .max_by(|a, b| a.1.dot(&looks).total_cmp(&b.1.dot(&looks)))
        .expect("a body has flat faces")
}

fn board_top(part: &WorkspaceHarness) -> [f64; 3] {
    face(part, 1, Vector3::z()).0
}

#[track_caller]
fn assert_near(a: [f64; 3], b: [f64; 3]) {
    let apart = (Point3::from(a) - Point3::from(b)).norm();
    assert!(apart < 1e-6, "{a:?} is {apart} off {b:?}");
}

fn mode(part: &WorkspaceHarness) -> PickMode {
    part.view_state().inbox.pick_mode
}

const FROM: PickMode = PickMode::PartSnaps { planes: false };
const TO: PickMode = PickMode::PartSnaps { planes: true };

#[test]
fn two_clicks_lay_a_face_of_one_body_on_a_face_of_another() {
    let mut part = base_and_board();
    let top = board_top(&part);
    part.msg("add:align");
    assert_eq!(mode(&part), FROM);

    part.click_world(top);
    let picked = drafted(&part);
    assert_eq!(picked.body.as_ref(), Some(&model(&part).bodies[1].id));
    assert!(matches!(
        align(&part).from.unwrap().at,
        SnapGeometry::FaceCenter(_)
    ));
    assert_eq!(mode(&part), TO, "picking goes on to To");
    assert!(!draft(&part).unwrap().preview, "To picks without a preview");

    part.click_world(BASE_TOP);
    assert!(matches!(align(&part).to, Some(AlignTo::Snap(_))));
    assert_eq!(mode(&part), PickMode::Off);
    assert!(
        draft(&part).unwrap().preview,
        "the preview shows the result"
    );
    lands(&mut part, -Vector3::z(), BASE_TOP);

    part.msg("value:offset=3");
    let [x, y, z] = BASE_TOP;
    lands(&mut part, -Vector3::z(), [x, y, z + 3.0]);
    part.msg("flip");
    lands(&mut part, Vector3::z(), [x, y, z + 3.0]);
    part.msg("accept");
    assert!(draft(&part).is_none());
    assert!(model(&part).errors.is_empty());
}

#[test]
fn an_origin_plane_takes_the_body_by_its_button_and_by_a_click_beside_the_model() {
    for click in [false, true] {
        let mut part = base_and_board();
        let top = board_top(&part);
        part.msg("add:align");
        part.click_world(top);
        if click {
            part.click_world([20.0, -20.0, 0.0]);
        } else {
            part.msg("plane:xy");
        }
        assert_eq!(
            align(&part).to,
            Some(AlignTo::Plane(SketchPlane::World(Plane::XY))),
            "clicked: {click}"
        );
        assert_eq!(mode(&part), PickMode::Off);
        lands(&mut part, -Vector3::z(), [0.0; 3]);
    }
}

#[test]
fn a_selection_made_before_the_tool_fills_from_and_to_in_the_order_clicked() {
    let mut part = base_and_board();
    let top = board_top(&part);
    let bodies: Vec<_> = model(&part).bodies.iter().map(|b| b.id.clone()).collect();
    for (first, second, moves) in [(BASE_TOP, top, 0), (top, BASE_TOP, 1)] {
        part.click_world(first);
        part.click_world_holding(second, iced::keyboard::Modifiers::SHIFT);
        part.msg("add:align");
        let drafted = drafted(&part);
        assert_eq!(drafted.body.as_ref(), Some(&bodies[moves]));
        let align = align(&part);
        assert!(align.from.is_some() && align.to.is_some(), "{align:?}");
        if moves == 0 {
            part.msg("cancel");
        }
    }
    lands(&mut part, -Vector3::z(), BASE_TOP);
}

#[test]
fn a_pick_clicked_away_again_leaves_the_order_of_the_others() {
    let mut part = base_and_board();
    let top = board_top(&part);
    let bodies: Vec<_> = model(&part).bodies.iter().map(|b| b.id.clone()).collect();
    for (first, second, moves) in [(BASE_TOP, top, 0), (top, BASE_TOP, 1)] {
        part.click_world(first);
        for at in [second, [20.0, 0.0, 5.0], [10.0, 0.0, 4.0]] {
            part.click_world_holding(at, iced::keyboard::Modifiers::SHIFT);
        }
        assert_eq!(part.view_state().view.selected.len(), 2);
        part.msg("add:align");
        assert_eq!(drafted(&part).body.as_ref(), Some(&bodies[moves]));
        part.msg("cancel");
    }
}

/// The base with a hole of radius 4 through (20, 15) and a pin of radius 4 along Z beside it,
/// 20 long, turned about Y by `degrees`.
fn hole_and_pin(degrees: f64) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 30.0);
    part.msg("tool:circle");
    part.click_sketch(20.0, 15.0);
    part.click_sketch(24.0, 15.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:8");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(60.0, 15.0);
    part.click_sketch(64.0, 15.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part.msg("fit");
    if degrees != 0.0 {
        part.click_world([60.0, 11.0, 10.0]);
        part.msg("add:move");
        part.msg(&format!("value:rotate_y={degrees}"));
        part.msg("accept");
        part.msg("fit");
    }
    assert_eq!(model(&part).bodies.len(), 2);
    part
}

#[test]
fn a_pin_and_a_hole_selected_by_their_walls_seat() {
    use iced::keyboard::Modifiers;
    for (z, rim) in [(3.0, 0.0), (17.0, 20.0)] {
        let mut part = hole_and_pin(0.0);
        let near = |pick: &modeling_module::operation::move_body::AlignPick| match &pick.at {
            SnapGeometry::CylinderEnd { rim, .. } => rim.fingerprint.centroid[2],
            other => panic!("expected a cylinder end, got {other:?}"),
        };
        part.click_world([60.0, 11.0, z]);
        part.click_world_holding([17.2, 17.8, 5.0], Modifiers::SHIFT);
        part.msg("add:align");
        let picked = align(&part);
        assert!((near(picked.from.as_ref().unwrap()) - rim).abs() < 1e-6);
        let Some(AlignTo::Snap(to)) = &picked.to else {
            panic!("To takes the hole, got {:?}", picked.to);
        };
        assert!((near(to) - 8.0).abs() < 1e-6);
        assert!(!picked.flip);
        says(&mut part, "Seated in the hole");
        assert!(
            part.ui_text("Seated in the hole").is_some(),
            "the dialog says it"
        );
        part.msg("accept");
        says(&mut part, "info: Seated in the hole");
        let (min, max) = model(&part).bodies[1].shape.bounding_box().unwrap();
        assert!((min[0] - 16.0).abs() < 0.1, "{min:?} {max:?}");
    }
}

/// The way the flat end `name` of the pin looks.
fn end_looks(
    part: &WorkspaceHarness,
    name: &modeling_module::topo::name::TopoName,
) -> Vector3<f64> {
    let model = model(part);
    let end = model
        .shape
        .faces()
        .find(|f| model.names.name_of(&occara::shape::Shape::from_face(f)) == Some(name))
        .expect("the pin has its end");
    FaceNormal::Outward.of(&end).unwrap()
}

#[test]
fn a_pin_picked_by_its_axis_starts_with_the_flip_that_turns_it_least() {
    for degrees in [60.0, 120.0, -60.0, -120.0] {
        let mut part = hole_and_pin(degrees);
        let end = {
            let model = model(&part);
            let up = Vector3::z();
            let face = model.bodies[1]
                .shape
                .faces()
                .filter(|f| FaceNormal::Outward.of(f).is_some())
                .max_by(|a, b| {
                    let z = |f| FaceNormal::Outward.of(f).unwrap().dot(&up);
                    z(a).total_cmp(&z(b))
                })
                .unwrap();
            let face = occara::shape::Shape::from_face(&face);
            model.names.name_of(&face).unwrap().clone()
        };
        let start = end_looks(&part, &end);
        let (min, max) = model(&part).bodies[1].shape.bounding_box().unwrap();
        let middle = Point3::from([0, 1, 2].map(|i| f64::midpoint(min[i], max[i])));
        part.msg("view:front");
        part.wait(500);
        part.msg("add:align");
        part.click_world((middle - Vector3::y() * 4.0).into());
        assert!(
            matches!(align(&part).from.unwrap().at, SnapGeometry::CylinderAxis(_)),
            "{:?}",
            align(&part).from
        );
        part.msg("plane:xy");
        until(&mut part, |part| {
            (end_looks(part, &end) - Vector3::z()).norm() < 1e-9
        });

        // The view shows the result now, and YZ still counts from where the pin lay.
        part.msg("plane:yz");
        let nearer = Vector3::x() * start.x.signum();
        until(&mut part, |part| {
            (end_looks(part, &end) - nearer).norm() < 1e-9
        });
        let flip = align(&part).flip;
        part.msg("flip");
        assert_eq!(align(&part).flip, !flip);
        part.msg("value:offset=2");
        assert_eq!(align(&part).flip, !flip, "a number leaves the user's Flip");
    }
}

#[test]
fn a_body_laid_on_a_hole_stays_on_its_side_when_the_cut_goes_from_distance_to_all() {
    let mut part = WorkspaceHarness::part();
    block(&mut part, ((0.0, 0.0), (40.0, 30.0)), 8.0);
    block(&mut part, ((60.0, 0.0), (70.0, 8.0)), 5.0);
    part.click_world([5.0, 5.0, 8.0]);
    part.msg("add:sketch");
    part.msg("tool:circle");
    let middle = [20.0, 15.0, 8.0];
    part.click_world(middle);
    part.click_world([30.0, 15.0, 8.0]);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("emode:subtract");
    part.msg("value:-8");
    part.msg("accept");
    part.msg("fit");
    let kernel = |part: &WorkspaceHarness| {
        let model = model(part);
        let wall = model.shape.faces().find_map(|f| f.revolution_axis());
        wall.expect("the base has a hole")
            .direction()
            .get_components()
            .2
    };
    let before = kernel(&part);
    let hole_axis = |part: &mut WorkspaceHarness| {
        part.click_world([12.93, 22.07, 4.0]);
        let to = align(part).to;
        let Some(AlignTo::Snap(to)) = to else {
            panic!("To takes the hole, got {to:?}");
        };
        assert!(matches!(to.at, SnapGeometry::CylinderAxis(_)), "{to:?}");
    };
    part.msg("add:align");
    part.click_world([65.0, 4.0, 5.0]);
    hole_axis(&mut part);
    let picked = align(&part);
    let side = |part: &mut WorkspaceHarness| {
        until(part, |part| {
            let (center, _) = face(part, 1, Vector3::z());
            (center[0] - 20.0).abs() < 1e-4 && (center[1] - 15.0).abs() < 1e-4
        });
        let model = model(part);
        let (min, _) = model.bodies[1].shape.bounding_box().unwrap();
        (min[2] * 1e6).round()
    };
    part.msg("accept");
    let start = side(&mut part);

    part.msg("edit:5");
    part.msg("extent:through");
    part.msg("accept");
    until(&mut part, |part| kernel(part) * before < 0.0);
    assert_eq!(side(&mut part).to_bits(), start.to_bits());
    assert!(model(&part).warnings.is_empty());

    // Clicking the axis the field holds keeps the end and the Flip as well.
    part.msg("edit:6");
    assert_eq!(align(&part), picked);
    part.msg("field:to");
    hole_axis(&mut part);
    assert_eq!(align(&part), picked);
}

#[test]
fn a_from_on_another_body_is_named_on_its_field_and_ends_picking() {
    let mut part = base_and_board();
    let top = board_top(&part);
    part.msg("add:move");
    part.click_world(BASE_TOP);
    part.msg("mtype:align");
    assert_eq!(mode(&part), FROM);
    part.click_world(top);
    assert_eq!(
        mode(&part),
        PickMode::Off,
        "the error needs another From first"
    );
    says(
        &mut part,
        "This is on another body. Pick a face or round edge of the body that moves.",
    );

    part.msg("field:from");
    part.click_world(BASE_TOP);
    assert_eq!(mode(&part), TO);
    part.click_world([20.0, 0.0, 5.0]);
    says(&mut part, "This is on the body that moves.");
}

#[test]
fn an_undo_empties_the_field_picked_last_and_picks_into_it_again() {
    let mut part = base_and_board();
    let top = board_top(&part);
    part.msg("add:align");
    part.click_world(top);
    part.click_world(BASE_TOP);
    part.msg("undo");
    assert_eq!(align(&part).to, None);
    assert_eq!(mode(&part), TO);
    part.msg("undo");
    assert_eq!((drafted(&part).body, align(&part).from), (None, None));
    assert_eq!(mode(&part), FROM);
}

#[test]
fn a_switch_to_free_move_drops_the_expression_of_offset_only() {
    let mut part = base_and_board();
    part.msg("addparam:gap=5 mm");
    part.msg("add:move");
    part.click_world(BASE_TOP);
    part.msg("value:x=gap");
    let bound = |part: &WorkspaceHarness| draft(part).unwrap().item.expressions.len();
    assert_eq!(bound(&part), 1);
    part.msg("mtype:align");
    part.msg("value:offset=gap");
    assert_eq!(bound(&part), 2);
    part.msg("mtype:free");
    assert_eq!(bound(&part), 1);
    part.msg("mtype:align");
    assert_eq!(bound(&part), 1);
    assert!(align(&part).offset.abs() < 1e-12);
    part.msg("mtype:free");
    assert!((drafted(&part).placement.translation[0] - 5.0).abs() < 1e-9);
}

#[test]
fn a_free_move_keeps_its_numbers_through_align_and_back() {
    let mut part = base_and_board();
    part.msg("add:move");
    part.click_world(BASE_TOP);
    part.msg("value:x=12");
    let moved = drafted(&part);
    part.msg("mtype:align");
    assert_eq!(drafted(&part).placement, moved.placement);
    assert_near(face(&part, 0, Vector3::z()).0, BASE_TOP);
    assert!(part.view_state().inbox.manipulator.is_none());
    part.msg("mtype:free");
    assert_eq!(drafted(&part), moved);
    assert!(part.view_state().inbox.manipulator.is_some());
}
