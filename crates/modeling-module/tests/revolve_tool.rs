//! The Revolve dialog driven through its tool, without a UI.

mod common;
use common::dialog::Dialog;
use common::{add, rect_sketch};
use modeling_module::operation::extrude::{ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::tool::revolve::{self, ExtentKind, RevolveInput};
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

const SKETCH: Uuid = Uuid::from_u128(1);

/// A part with a 10 x 5 mm rectangle beside the Y axis, 10 mm away from it.
fn part() -> PersistentData {
    let mut part = PersistentData::default();
    let plane = SketchPlane::World(Plane::XY);
    let sketch = rect_sketch(plane, 100, (10.0, 0.0), (20.0, 5.0));
    add(&mut part, 1, ModelingOperation::Sketch(sketch));
    part
}

fn started(part: &PersistentData) -> Revolve {
    let mut revolve = Revolve::default();
    revolve::start(&mut revolve, part.steps());
    revolve
}

fn change(dialog: &mut Dialog, change: impl FnOnce(&mut Revolve)) {
    dialog.edit(|operation| match operation {
        ModelingOperation::Revolve(revolve) => change(revolve),
        other => panic!("expected a revolve, got {other:?}"),
    });
}

#[test]
fn a_new_revolve_asks_for_its_profiles_and_then_its_axis() {
    let part = part();
    let model = part.build();
    let revolve = started(&part);
    assert_eq!(revolve.sketch_id, SKETCH);

    let mut dialog = Dialog::open(&part, ModelingOperation::Revolve(revolve));
    assert_eq!(
        dialog.refusal().as_deref(),
        Some("Pick the regions to revolve.")
    );
    change(&mut dialog, |r| {
        revolve::take_regions(r, SKETCH, RegionSelection::All);
    });
    assert_eq!(
        dialog.refusal().as_deref(),
        Some("Pick the axis to revolve around.")
    );
    change(&mut dialog, |r| {
        revolve::take_axis(r, AxisRef::World(WorldAxis::Y), &model);
    });
    let built = dialog.accept();
    let ring = PI * (20.0 * 20.0 - 10.0 * 10.0) * 5.0;
    assert!((built.shape.volume() - ring).abs() < 1e-6 * ring);
}

#[test]
fn another_axis_turns_flip_off_and_the_same_one_keeps_it() {
    let model = part().build();
    let axis = |axis| AxisRef::World(axis);
    let mut revolve = Revolve {
        axis: Some(Axis {
            flip: true,
            ..Axis::world(WorldAxis::Y)
        }),
        ..Revolve::default()
    };
    revolve::take_axis(&mut revolve, axis(WorldAxis::Y), &model);
    assert!(revolve.axis.as_ref().unwrap().flip);
    revolve::take_axis(&mut revolve, axis(WorldAxis::X), &model);
    assert_eq!(revolve.axis, Some(Axis::world(WorldAxis::X)));
}

#[test]
fn two_sides_start_with_what_a_full_turn_leaves_and_keep_a_second_angle() {
    let second = |angle| {
        let mut revolve = Revolve {
            angle,
            ..Revolve::default()
        };
        revolve::set_extent(&mut revolve, ExtentKind::TwoSides);
        match revolve.extent {
            RevolveExtent::TwoSides { second_angle } => second_angle,
            other => panic!("expected two sides, got {other:?}"),
        }
    };
    assert_eq!(second(TAU), 0.0);
    assert_eq!(second(1.0), 1.0);
    assert_eq!(second(-1.0), -1.0);
    assert!((second(5.0) - (TAU - 5.0)).abs() < 1e-12);

    let mut revolve = Revolve {
        extent: RevolveExtent::TwoSides { second_angle: 0.25 },
        ..Revolve::default()
    };
    revolve::set_extent(&mut revolve, ExtentKind::TwoSides);
    assert_eq!(
        revolve.extent,
        RevolveExtent::TwoSides { second_angle: 0.25 }
    );
    revolve::set_extent(&mut revolve, ExtentKind::Symmetric);
    assert_eq!(revolve.extent, RevolveExtent::Symmetric);
    revolve::set_extent(&mut revolve, ExtentKind::OneSide);
    assert_eq!(revolve.extent, RevolveExtent::OneSide);
}

#[test]
fn an_emptied_input_is_asked_for_again() {
    let mut revolve = Revolve {
        axis: Some(Axis::world(WorldAxis::Y)),
        mode: ExtrudeMode::Add,
        ..Revolve::default()
    };
    assert_eq!(revolve::missing(&revolve), None);
    for input in RevolveInput::ALL.into_iter().rev() {
        revolve::clear(&mut revolve, input);
        assert_eq!(revolve::missing(&revolve), Some(input));
    }
}
