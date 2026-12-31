//! Where a pin sits after the design changed (`docs/specs/comments.md` section 4).

mod common;

use annotations::{PartPins, PinState, Target};
use common::part::*;
use modeling_module::body::PartId;
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::sketch::{Plane, SketchChange, SketchPlane};
use modeling_module::operation::ModelingChange;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::session_data::{Rollback, ShownDraft, ShownSession, Splice};
use module::DataSection;
use occara::shape::Shape;
use project::DataId;
use std::collections::BTreeSet;
use uuid::Uuid;

#[test]
fn a_pin_moves_with_its_face_and_edge_when_a_number_changes() {
    let mut part = plate();
    let top = pin_face(&part, [10.0, 12.0, 30.0]);
    let side = pin_face(&part, [80.0, 20.0, 5.0]);
    let edge = pin_edge(&part, [80.0, 20.0, 30.0]);
    assert_found(&part, &top, [10.0, 12.0, 30.0]);

    set_depth(&mut part, PLATE, 48.0);
    assert_found(&part, &top, [10.0, 12.0, 48.0]);
    assert_found(&part, &side, [80.0, 20.0, 5.0]);
    assert_found(&part, &edge, [80.0, 20.0, 48.0]);

    move_point(&mut part, BASE, 101, (60.0, 0.0));
    move_point(&mut part, BASE, 102, (60.0, 50.0));
    assert_found(&part, &top, [0.0, 12.0, 48.0]);
    assert_found(&part, &edge, [60.0, 20.0, 48.0]);
}

#[test]
fn a_pin_clicked_on_a_coarse_triangle_of_a_round_face_stays_when_the_face_grows() {
    let mut part = PersistentData::default();
    let disc = circle(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), 4500.0);
    add(&mut part, BASE, disc);
    add(&mut part, PLATE, extrude(BASE, 30.0, ExtrudeMode::Add));
    let built = part.build();
    let wall = built
        .shape
        .faces()
        .find(|f| f.surface().as_plane().is_none());
    let hidden = BTreeSet::new();
    let pin = PartPins::new(&part, &built, shown(Rollback::End, &hidden))
        .pin(
            DataId::from_uuid(Uuid::from_u128(9)),
            &Shape::from_face(&wall.unwrap()),
            [-4499.9, 0.0, 10.0],
        )
        .unwrap();
    assert_found(&part, &pin, [-4500.0, 0.0, 10.0]);
    set_depth(&mut part, PLATE, 48.0);
    assert_found(&part, &pin, [-4500.0, 0.0, 10.0]);
}

#[test]
fn a_pin_stays_on_its_side_of_a_groove_and_of_a_cut_through() {
    for depth in [10.0, 40.0] {
        let mut part = plate();
        let left = pin_face(&part, [10.0, 12.0, 0.0]);
        let right = pin_face(&part, [70.0, 40.0, 0.0]);
        groove(&mut part, depth);
        assert_found(&part, &left, [10.0, 12.0, 0.0]);
        assert_found(&part, &right, [70.0, 40.0, 0.0]);

        // Written on the pieces, the pins still find the whole face without the cut.
        let left = pin_face(&part, [10.0, 12.0, 0.0]);
        let right = pin_face(&part, [70.0, 40.0, 0.0]);
        move_point(&mut part, CUT_SKETCH, 301, (50.0, -5.0));
        move_point(&mut part, CUT_SKETCH, 302, (50.0, 55.0));
        assert_found(&part, &right, [70.0, 40.0, 0.0]);
        delete(&mut part, CUT);
        assert_found(&part, &left, [10.0, 12.0, 0.0]);
        assert_found(&part, &right, [70.0, 40.0, 0.0]);
    }
}

#[test]
fn a_pin_between_two_grooves_stays_between_them_when_both_move() {
    let mut part = plate();
    for (sketch, points, x) in [(CUT_SKETCH, 300, 20.0), (5, 500, 40.0)] {
        let groove = rectangle(points, (x, -5.0), (x + 5.0, 55.0));
        add(&mut part, sketch, groove);
        add(
            &mut part,
            sketch + 1,
            extrude(sketch, 10.0, ExtrudeMode::Subtract),
        );
    }
    let between = pin_face(&part, [38.0, 12.0, 0.0]);
    for (sketch, points, x) in [(CUT_SKETCH, 300, 5.0), (5, 500, 25.0)] {
        let corners = [(x, -5.0), (x + 5.0, -5.0), (x + 5.0, 55.0), (x, 55.0)];
        for (point, to) in (points..).zip(corners) {
            move_point(&mut part, sketch, point, to);
        }
    }
    // The clicked spot is now beyond the second groove.
    assert_found(&part, &between, [23.0, 12.0, 0.0]);
}

#[test]
fn the_pins_of_two_faces_merged_into_one_both_stay() {
    let mut part = plate();
    add(
        &mut part,
        CUT_SKETCH,
        rectangle(300, (80.0, 0.0), (120.0, 50.0)),
    );
    add(&mut part, CUT, extrude(CUT_SKETCH, 20.0, ExtrudeMode::Add));
    let plate_top = pin_face(&part, [10.0, 12.0, 30.0]);
    let added_top = pin_face(&part, [110.0, 40.0, 20.0]);
    set_depth(&mut part, CUT, 30.0);
    let tops = part.build().shape.faces().count();
    assert_eq!(tops, 6, "the tops and sides merge into one box");
    assert_found(&part, &plate_top, [10.0, 12.0, 30.0]);
    assert!(matches!(
        state(&part, &added_top),
        PinState::Found { at } if (at[2] - 30.0).abs() < 1e-6
    ));
}

#[test]
fn a_pin_of_a_deleted_or_suppressed_step_is_gone_and_never_on_a_face_like_it() {
    let mut part = plate();
    add(
        &mut part,
        CUT_SKETCH,
        rectangle(300, (0.0, 0.0), (80.0, 50.0)),
    );
    add(&mut part, CUT, extrude(CUT_SKETCH, 32.0, ExtrudeMode::Add));
    let top = pin_face(&part, [10.0, 12.0, 32.0]);
    let Target::Item { on, .. } = &top.on else {
        unreachable!("a pinned face is an item");
    };
    suppress(&mut part, CUT, true);
    let alone = part.build();
    assert!(
        alone.names.resolve_single(on).is_some(),
        "the model alone offers the top of the plate below"
    );
    assert_eq!(state(&part, &top), PinState::Gone);
    suppress(&mut part, CUT, false);
    assert_found(&part, &top, [10.0, 12.0, 32.0]);
    delete(&mut part, CUT);
    assert_eq!(state(&part, &top), PinState::Gone);
}

/// Replaces the side line at x = 80 by one drawn anew, so the name of its face is gone.
fn redraw_side(part: &mut PersistentData) {
    for change in [
        SketchChange::DeleteEntity {
            id: Uuid::from_u128(111),
        },
        SketchChange::AddEntity {
            id: Uuid::from_u128(119),
            entity: line(100, 1),
        },
    ] {
        part.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(BASE),
            change: ModelingChange::Sketch(change),
        });
    }
}

#[test]
fn a_pin_whose_name_is_gone_asks_until_it_is_accepted() {
    let mut part = plate();
    let side = pin_face(&part, [80.0, 20.0, 5.0]);
    redraw_side(&mut part);
    match state(&part, &side) {
        PinState::Unsure { at } => assert_near(at, [80.0, 20.0, 5.0]),
        other => panic!("{other:?}"),
    }
    let built = part.build();
    let hidden = BTreeSet::new();
    let shown = ShownSession {
        draft: None,
        rollback: Rollback::End,
        hidden_parts: &hidden,
        handle_drag: false,
    };
    let accepted = PartPins::new(&part, &built, shown).accepted(&side).unwrap();
    assert_eq!(accepted.data, side.data);
    set_depth(&mut part, PLATE, 48.0);
    assert_found(&part, &accepted, [80.0, 20.0, 5.0]);
}

#[test]
fn a_failing_step_calls_no_pin_lost() {
    let mut part = plate();
    let side = pin_face(&part, [80.0, 20.0, 5.0]);
    let front = pin_face(&part, [10.0, 0.0, 5.0]);
    add(&mut part, CUT, extrude(CUT_SKETCH, 10.0, ExtrudeMode::Add));
    redraw_side(&mut part);
    assert!(!part.build().errors.is_empty(), "its sketch is missing");
    assert_eq!(state(&part, &side), PinState::NotBuilt);
    assert_found(&part, &front, [10.0, 0.0, 5.0]);
    delete(&mut part, CUT);
    assert!(matches!(state(&part, &side), PinState::Unsure { .. }));
}

#[test]
fn a_pin_on_a_hidden_part_or_a_rolled_back_step_is_not_shown() {
    let mut part = plate();
    add(
        &mut part,
        CUT_SKETCH,
        rectangle(300, (200.0, 0.0), (220.0, 20.0)),
    );
    add(
        &mut part,
        CUT,
        extrude(CUT_SKETCH, 10.0, ExtrudeMode::NewBody),
    );
    let on_plate = pin_face(&part, [10.0, 12.0, 30.0]);
    let on_block = pin_edge(&part, [210.0, 0.0, 10.0]);
    let built = part.build();
    let block = built
        .bodies
        .iter()
        .find(|body| body.id.step == Uuid::from_u128(CUT))
        .unwrap();
    let none = BTreeSet::new();
    let hidden = BTreeSet::from([PartId::Body(block.id.clone())]);
    let after_plate = Rollback::After(Uuid::from_u128(PLATE));
    for (rollback, hidden) in [(Rollback::End, &hidden), (after_plate, &none)] {
        let state = |pin| state_in(&part, &built, rollback, hidden, pin);
        assert_eq!(state(&on_block), PinState::NotShown);
        assert!(matches!(state(&on_plate), PinState::Found { .. }));
    }
}

#[test]
fn an_open_draft_leaves_out_the_pins_of_the_steps_after_it() {
    let mut part = plate();
    groove(&mut part, 10.0);
    let on_plate = pin_face(&part, [10.0, 12.0, 30.0]);
    let in_groove = pin_face(&part, [40.0, 12.0, 10.0]);
    let built = part.build();
    let hidden = BTreeSet::new();
    let shown = ShownSession {
        draft: Some(ShownDraft {
            step: &part.steps()[1],
            splice: Splice::Replace,
            preview: true,
        }),
        rollback: Rollback::End,
        hidden_parts: &hidden,
        handle_drag: false,
    };
    let pins = PartPins::new(&part, &built, shown);
    assert!(matches!(pins.state(&on_plate), PinState::Found { .. }));
    assert_eq!(pins.state(&in_groove), PinState::NotShown);
}
