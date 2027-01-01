//! A Hole that takes the face selected before it, the edges clicked next and the thread a diameter
//! leaves no room for.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, Step};
use modeling_module::ModelingModule;

/// A Part with a 40 x 30 x 10 mm plate, nothing selected.
fn plate() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 30.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part
}

/// The `dump` line starting with `start`.
fn dumped(part: &WorkspaceHarness, start: &str) -> String {
    let lines = part.dump();
    lines
        .iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line in {lines:#?}"))
        .clone()
}

fn active_field(part: &WorkspaceHarness) -> String {
    dumped(part, "debug dump: active_field=")
}

fn build(part: &WorkspaceHarness) -> BuiltModel {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.build()
}

/// The hole of the open dialog.
fn drafted(part: &WorkspaceHarness) -> Hole {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    let ModelingOperation::Hole(hole) = &draft.item.operation else {
        panic!("a hole, got {:?}", draft.item.operation);
    };
    hole.clone()
}

/// Where the axis of the only round face lies, along X and Y.
fn axis(part: &WorkspaceHarness) -> [f64; 2] {
    let built = build(part);
    let axes: Vec<_> = built
        .shape
        .faces()
        .filter(|f| f.cylinder_radius().is_some())
        .filter_map(|f| f.revolution_axis())
        .map(|axis| [axis.location().x(), axis.location().y()])
        .collect();
    assert_eq!(axes.len(), 1, "one hole in {:?}", built.errors);
    axes[0]
}

fn assert_near(at: [f64; 2], wanted: [f64; 2], within: f64) {
    let off = (at[0] - wanted[0]).hypot(at[1] - wanted[1]);
    assert!(off < within, "{at:?} is {off} from {wanted:?}");
}

#[test]
fn a_hole_sits_where_its_selected_face_was_clicked() {
    let mut part = plate();
    part.click_world([12.0, 9.0, 10.0]);
    part.msg("add:hole");
    assert_eq!(drafted(&part).centers.len(), 1);
    part.msg("accept");
    assert_near(axis(&part), [12.0, 9.0], 0.2);
}

#[test]
fn a_hole_sits_where_its_selected_cylinder_was_clicked() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(10.0, 0.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:40");
    part.msg("accept");
    // Toward the camera of a new part.
    let across = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
    part.click_world([across, -across, 25.0]);
    part.msg("add:hole");
    let hole = drafted(&part);
    let placed = hole.on_cylinder().expect("the hole sits on the cylinder");
    assert!((placed.distance - 15.0).abs() < 0.5, "{placed:?}");
}

#[test]
fn the_bar_drills_the_selected_face() {
    let mut part = plate();
    part.click_world([12.0, 9.0, 10.0]);
    let bar = dumped(&part, "debug dump suggestions:");
    assert!(
        bar.contains(r#"["Sketch on face", "Extrude", "Hole""#),
        "{bar}"
    );
    part.msg("suggest:3");
    part.ui_type("7");
    part.ui_key("Enter");
    part.ui_key("Enter");
    assert!(!part.has_dialog(), "the hole is accepted");
    assert_near(axis(&part), [12.0, 9.0], 0.2);
}

#[test]
fn two_selected_faces_leave_the_spot_to_a_click() {
    let mut part = plate();
    part.click_world([12.0, 9.0, 10.0]);
    part.click_world([40.0, 15.0, 5.0]);
    part.msg("add:hole");
    assert!(drafted(&part).centers.is_empty());
    assert!(
        active_field(&part).contains("Some(Centers)"),
        "{}",
        active_field(&part)
    );
    let notice = part.notice().expect("a notice says what to click");
    assert!(notice.contains("Click the spot"), "{notice}");
    part.click_world([20.0, 20.0, 10.0]);
    part.msg("accept");
    assert_near(axis(&part), [20.0, 20.0], 0.2);
}

#[test]
fn edges_clicked_after_the_face_place_the_hole() {
    for selected_before in [true, false] {
        let mut part = plate();
        if selected_before {
            part.click_world([12.0, 9.0, 10.0]);
            part.msg("add:hole");
        } else {
            part.msg("add:hole");
            part.click_world([12.0, 9.0, 10.0]);
        }
        assert!(
            active_field(&part).contains("Some(References)"),
            "{}",
            active_field(&part)
        );
        part.click_world([20.0, 0.0, 10.0]);
        part.click_world([0.0, 15.0, 10.0]);
        assert_eq!(drafted(&part).references.len(), 2);
        part.msg("value:from_edge_1=8");
        part.msg("value:from_edge_2=5");
        part.msg("accept");
        assert_near(axis(&part), [5.0, 8.0], 1e-6);
    }
}

#[test]
fn a_diameter_the_thread_does_not_fit_switches_it_off() {
    let mut part = plate();
    part.click_world([20.0, 15.0, 10.0]);
    part.msg("add:hole");
    part.msg("hsize:m5");
    part.msg("hthread:on");
    for key in ["4", ".", "3", "Enter"] {
        part.ui_key(key);
    }
    assert!(
        drafted(&part).thread.is_some(),
        "4.3 mm takes the thread, also after the 4 on the way there"
    );
    for key in ["1", "2", "Enter"] {
        part.ui_key(key);
    }
    let hole = drafted(&part);
    assert_eq!(hole.thread, None);
    assert!((hole.diameter() - 12.0).abs() < 1e-9);
    let notice = part.notice().expect("a notice says so");
    assert!(notice.contains("M5 x 0.8"), "{notice}");

    part.undo_notice(false);
    let hole = drafted(&part);
    assert!(hole.thread.is_some(), "one undo brings both back");
    assert!((hole.diameter() - 4.3).abs() < 1e-9);
}

/// A 60 x 40 plate that reaches `extent` from XY with an old hole of 10 mm through all from XY, as
/// projects from older builds have it.
fn plate_with_old_hole(extent: ExtrudeExtent) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(60.0, 40.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("emode:newbody");
    part.msg("value:20");
    part.msg("accept");
    let extrude = steps(&part)[1].id;
    part.change_part(ModelingTransaction::Edit {
        step_id: extrude,
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(extent)),
    });
    part.change_part(ModelingTransaction::Create(Create {
        id: uuid::Uuid::from_u128(7),
        before: None,
        name: "Big hole".into(),
        operation: ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(30.0, 20.0)],
            kind: HoleKind::Simple { diameter: 10.0 },
            extent: ExtrudeExtent::ThroughAll,
            drill: None,
            ..Hole::default()
        }),
        part_number: None,
        folder: None,
        joins_touching: true,
    }));
    part
}

fn steps(part: &WorkspaceHarness) -> Vec<Step> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.steps().to_vec()
}

#[test]
fn an_old_hole_through_all_stays_whole_in_its_dialog() {
    let extents = [
        ExtrudeExtent::Blind { depth: 20.0 },
        ExtrudeExtent::Blind { depth: -20.0 },
        ExtrudeExtent::Symmetric { depth: 20.0 },
    ];
    let plate = 60.0 * 40.0 * 20.0;
    let bore = |diameter: f64| std::f64::consts::PI * diameter * diameter / 4.0 * 20.0;
    let volume = |part: &WorkspaceHarness| {
        let built = build(part);
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        built.shape.volume()
    };
    for extent in extents {
        let mut part = plate_with_old_hole(extent.clone());
        let before = volume(&part);
        assert!((before - (plate - bore(10.0))).abs() < 1e-3);
        part.msg("edit:2");
        assert!(part.ui_field_texts().contains(&"Both ways".to_owned()));
        part.msg("accept");
        assert!((volume(&part) - before).abs() < 1e-3, "{extent:?}");

        part.msg("edit:2");
        part.msg("value:diameter=12");
        part.msg("accept");
        let wider = plate - bore(12.0);
        assert!((volume(&part) - wider).abs() < 1e-3, "{extent:?}");
    }

    // Flip makes it go one way, half through a plate on both sides of its plane.
    let mut part = plate_with_old_hole(ExtrudeExtent::Symmetric { depth: 20.0 });
    part.msg("edit:2");
    part.msg("flip");
    assert!(part.ui_field_texts().contains(&"Through all".to_owned()));
    part.msg("accept");
    assert!((volume(&part) - (plate - bore(10.0) / 2.0)).abs() < 1e-3);
}

/// The volume of the plate of [`plate_with_old_hole`] without a hole of `diameter` mm that is
/// `depth` mm deep.
fn drilled_plate(diameter: f64, depth: f64) -> f64 {
    60.0f64.mul_add(
        40.0 * 20.0,
        -(std::f64::consts::PI * diameter * diameter / 4.0 * depth),
    )
}

fn assert_volume(part: &WorkspaceHarness, wanted: f64) {
    let built = build(part);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let volume = built.shape.volume();
    assert!((volume - wanted).abs() < 1e-3, "{volume} != {wanted}");
}

#[test]
fn undo_gives_an_old_hole_back_as_it_was_saved() {
    let mut part = plate_with_old_hole(ExtrudeExtent::Symmetric { depth: 20.0 });
    let saved = steps(&part);
    for changes in [
        &[][..],
        &["flip"],
        &["flip", "flip"],
        &["value:diameter=12"],
    ] {
        part.msg("edit:2");
        for change in changes {
            part.msg(change);
        }
        part.msg("accept");
        assert_ne!(steps(&part), saved, "{changes:?}");
        part.msg("undo");
        assert_eq!(steps(&part), saved, "{changes:?}");
        part.msg("redo");
        part.msg("undo");
        assert_eq!(steps(&part), saved, "{changes:?}");
        assert_volume(&part, drilled_plate(10.0, 20.0));
    }
    // Leaving the dialog writes nothing.
    part.msg("edit:2");
    part.msg("flip");
    part.msg("cancel");
    assert_eq!(steps(&part), saved);
}

#[test]
fn flip_twice_drills_an_old_hole_one_way() {
    let mut part = plate_with_old_hole(ExtrudeExtent::Blind { depth: 20.0 });
    part.msg("edit:2");
    part.msg("flip");
    part.msg("flip");
    assert!(part.ui_field_texts().contains(&"Through all".to_owned()));
    part.msg("accept");
    assert_volume(&part, drilled_plate(10.0, 20.0));
    assert!(!hole_of(&part).drills_both_ways());
}

/// The accepted hole of [`plate_with_old_hole`].
fn hole_of(part: &WorkspaceHarness) -> Hole {
    let ModelingOperation::Hole(hole) = steps(part)[2].operation.clone() else {
        panic!("a hole");
    };
    hole
}

#[test]
fn an_old_hole_with_a_linked_diameter_keeps_its_link() {
    let mut part = plate_with_old_hole(ExtrudeExtent::Symmetric { depth: 20.0 });
    let size = |value: &str| ModelingTransaction::SetParameter(Parameter::new("size", value));
    part.change_part(size("10"));
    part.change_part(ModelingTransaction::SetExpression {
        step_id: uuid::Uuid::from_u128(7),
        input: Input::Number(Number::Diameter),
        expression: Some(Expression::new("size", Units::default())),
        settled: None,
    });
    let linked = steps(&part)[2].expressions.clone();
    part.msg("edit:2");
    part.msg("accept");
    assert_eq!(steps(&part)[2].expressions, linked);
    assert_volume(&part, drilled_plate(10.0, 20.0));
    part.change_part(size("12"));
    assert_volume(&part, drilled_plate(12.0, 20.0));
}

#[test]
fn an_old_hole_placed_on_a_face_drills_into_it() {
    let mut part = plate_with_old_hole(ExtrudeExtent::Symmetric { depth: 20.0 });
    part.msg("edit:2");
    part.msg("field:centers");
    part.click_world([12.0, 9.0, 10.0]);
    assert!(!drafted(&part).drills_both_ways());
    part.msg("accept");
    assert_near(axis(&part), [12.0, 9.0], 0.2);
    assert_volume(&part, drilled_plate(10.0, 20.0));
    part.msg("undo");
    assert_near(axis(&part), [30.0, 20.0], 1e-6);
    assert!(hole_of(&part).drill.is_none());
}

#[test]
fn a_head_on_an_old_hole_opens_toward_the_part() {
    for (extent, warned) in [
        (ExtrudeExtent::Blind { depth: 20.0 }, false),
        (ExtrudeExtent::Blind { depth: -20.0 }, true),
        (ExtrudeExtent::Symmetric { depth: 20.0 }, false),
    ] {
        for head in ["htype:counterbore", "htype:countersink"] {
            let mut part = plate_with_old_hole(extent.clone());
            part.msg("edit:2");
            part.msg(head);
            part.msg("accept");
            let built = build(&part);
            assert!(built.errors.is_empty(), "{:?}", built.errors);
            assert_eq!(!built.warnings.is_empty(), warned, "{:?}", built.warnings);
            let bore = drilled_plate(10.0, 20.0);
            assert_eq!(
                built.shape.volume() < bore - 1.0,
                !warned,
                "{extent:?} {head}"
            );
        }
    }
}
