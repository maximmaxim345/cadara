//! What the points, the cylinder and the type of a datum change about it.

use super::common::datums::lying_pin;
use super::common::fillets::cube;
use super::common::threads::walls;
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::point::PointRef;
use modeling_module::tool::datum::{self, DatumGroup, DatumInput, DatumSwitch, DatumType};
use modeling_module::tool::kind::Kind;
use uuid::Uuid;

/// The corners of the rectangle `cube` is drawn from.
fn corners() -> [PointRef; 4] {
    [100, 101, 102, 103].map(|point| PointRef::SketchPoint {
        sketch: Uuid::from_u128(1),
        point: Uuid::from_u128(point),
    })
}

fn of_type(kind: DatumType) -> DatumPlane {
    DatumPlane {
        kind: kind.start(),
        ..DatumPlane::default()
    }
}

#[test]
fn a_further_point_replaces_the_newest_and_a_dropped_one_goes() {
    let model = cube().build();
    let [a, b, c, d] = corners();
    let mut plane = of_type(DatumType::Points);
    let mut take = |picked: &[&PointRef]| {
        let picked: Vec<PointRef> = picked.iter().copied().cloned().collect();
        datum::take_points(&mut plane, &picked, &model);
        plane.kind.points().to_vec()
    };
    let three = [&a, &b, &c];
    assert_eq!(take(&three), three.map(Clone::clone));
    assert_eq!(take(&[&a, &b, &c, &d]), [&a, &b, &d].map(Clone::clone));
    assert_eq!(take(&[&b, &d]), [&b, &d].map(Clone::clone));

    let mut point = of_type(DatumType::PointAt);
    datum::take_points(&mut point, std::slice::from_ref(&a), &model);
    datum::take_points(&mut point, &[b.clone(), a], &model);
    assert_eq!(point.kind.points(), [b]);
}

#[test]
fn another_type_takes_over_the_picks_it_has_a_place_for() {
    let model = cube().build();
    let mut plane = of_type(DatumType::Points);
    datum::take_points(&mut plane, &corners()[..3], &model);
    assert!(!datum::set_type(
        &mut plane,
        DatumType::Points,
        None,
        &model
    ));
    let axis = DatumGroup::Axis.type_for(&plane.kind);
    assert_eq!(axis, DatumType::AxisPoints);
    assert!(datum::set_type(&mut plane, axis, None, &model));
    assert_eq!(plane.kind.points(), &corners()[..2]);
    assert_eq!(datum::missing(&plane), None);
    assert_eq!(DatumType::of(&plane.kind).group(), DatumGroup::Axis);

    datum::set_type(&mut plane, DatumType::Offset, None, &model);
    assert_eq!(datum::inputs(&plane.kind), [DatumInput::Plane]);
}

#[test]
fn a_tangent_datum_takes_a_cylinder_and_flips_to_its_other_side() {
    let model = lying_pin(4.0).build();
    let wall = walls(&model, true).remove(0);
    let mut plane = of_type(DatumType::Tangent);
    assert_eq!(datum::missing(&plane), Some(DatumInput::Cylinder));
    datum::take_cylinder(&mut plane, wall);
    assert_eq!(datum::missing(&plane), None);
    assert!(datum::has_flip(&plane.kind));
    plane.switch(DatumSwitch::Flipped(true));
    assert!(matches!(plane.kind, DatumKind::Tangent { flip: true, .. }));

    let mut offset = of_type(DatumType::Offset);
    offset.switch(DatumSwitch::Flipped(true));
    assert_eq!(offset, of_type(DatumType::Offset));
}
