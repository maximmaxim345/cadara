// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

//! Patterns of placed parts in the build: where the copies go, what they follow, their ids and
//! numbers, and what happens to them when their parts, axis or numbers change.

mod common;
use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, Snap};
use assembly_module::number::{Expressions, Number, Numbered};
use assembly_module::pattern::{
    copy_id, CopyKey, InstancePattern, InstancePatternChange, InstancePatternKind, PatternAxis,
    PatternError,
};
use assembly_module::session::AssemblySession;
use assembly_module::swing::Swing;
use common::{assembly_of, at, data_id, edge_at, face_at, source_cube, source_cylinder, Fixed};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use nalgebra::{Isometry3, Point3, Translation3, UnitQuaternion};
use std::sync::Arc;
use uuid::Uuid;

const LEG: u128 = 1;
const TABLE: u128 = 2;
const PATTERN: Uuid = Uuid::from_u128(20);
const OUTER: Uuid = Uuid::from_u128(21);
const JOINT: Uuid = Uuid::from_u128(30);

fn pattern(id: Uuid, parts: &[Uuid], kind: InstancePatternKind) -> InstancePattern {
    InstancePattern {
        id,
        name: "Pattern 1".into(),
        parts: parts.to_vec(),
        kind,
        skipped: Vec::new(),
        expressions: Default::default(),
    }
}

fn circular(count: u32, angle_deg: f64) -> InstancePatternKind {
    InstancePatternKind::Circular {
        axis: PatternAxis::world(WorldAxis::Z),
        count,
        angle_deg,
    }
}

fn linear(count: u32, spacing: f64) -> InstancePatternKind {
    InstancePatternKind::Linear {
        direction: PatternAxis::world(WorldAxis::X),
        count,
        spacing,
    }
}

const fn leg() -> Uuid {
    Uuid::from_u128(LEG)
}

fn edit(assembly: &mut Assembly, change: InstancePatternChange) {
    assembly.apply(AssemblyTransaction::EditPattern {
        id: PATTERN,
        change,
    });
}

/// One leg, a unit cube at x 5, copied by `kind`.
fn legs(kind: InstancePatternKind) -> (Assembly, Fixed) {
    let data = data_id();
    let mut assembly = assembly_of(data, &[(LEG, 5.0, false)]);
    assembly.apply(AssemblyTransaction::AddPattern(pattern(
        PATTERN,
        &[leg()],
        kind,
    )));
    (assembly, Fixed::of(&[(data, source_cube())]))
}

fn placement(built: &BuiltAssembly, id: Uuid) -> Isometry3<f64> {
    built
        .model
        .occurrences
        .iter()
        .find(|o| o.id == id)
        .expect("the part is placed")
        .placement
}

fn copy(index: u32) -> Uuid {
    copy_id(PATTERN, &CopyKey::Index(index), leg())
}

/// The copies' x positions, in order.
fn xs(built: &BuiltAssembly) -> Vec<f64> {
    built
        .copies
        .iter()
        .map(|c| placement(built, c.id).translation.vector.x)
        .collect()
}

fn assert_all_near(actual: &[f64], expected: &[f64]) {
    assert_eq!(actual.len(), expected.len(), "{actual:?} != {expected:?}");
    for (a, e) in actual.iter().zip(expected) {
        assert!((a - e).abs() < 1e-9, "{actual:?} != {expected:?}");
    }
}

/// Whether `actual` and `expected` put the corners of a unit cube within 1e-6 of each other.
fn assert_same_place(actual: &Isometry3<f64>, expected: &Isometry3<f64>) {
    for corner in [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
        let corner = Point3::from(corner);
        let gap = (actual * corner - expected * corner).norm();
        assert!(gap < 1e-6, "{gap} apart");
    }
}

/// A turn by `degrees` about the vertical line through (`x`, `y`).
fn turn(x: f64, y: f64, degrees: f64) -> Isometry3<f64> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let rotation = nalgebra::Rotation3::from_matrix_unchecked(nalgebra::Matrix3::new(
        cos, -sin, 0.0, sin, cos, 0.0, 0.0, 0.0, 1.0,
    ));
    let shift = nalgebra::Vector3::new(
        cos.mul_add(-x, sin.mul_add(y, x)),
        sin.mul_add(-x, cos.mul_add(-y, y)),
        0.0,
    );
    Isometry3::from_parts(
        shift.into(),
        nalgebra::UnitQuaternion::from_rotation_matrix(&rotation),
    )
}

#[test]
fn six_legs_stand_sixty_degrees_apart() {
    let (assembly, sources) = legs(circular(6, 360.0));
    let built = assembly.build(None, &sources);
    assert_eq!(built.copies.len(), 5);
    assert_eq!(built.model.occurrences.len(), 6);
    let first = placement(&built, leg());
    for index in 1..6 {
        let expected = turn(0.0, 0.0, 60.0 * f64::from(index)) * first;
        assert_same_place(&placement(&built, copy(index)), &expected);
    }
}

#[test]
fn an_open_sweep_ends_on_its_last_copy() {
    let (assembly, sources) = legs(circular(3, 90.0));
    let built = assembly.build(None, &sources);
    let first = placement(&built, leg());
    assert_same_place(&placement(&built, copy(1)), &(turn(0.0, 0.0, 45.0) * first));
    assert_same_place(&placement(&built, copy(2)), &(turn(0.0, 0.0, 90.0) * first));
}

#[test]
fn copies_run_the_other_way_when_flipped() {
    let (mut assembly, sources) = legs(linear(3, 2.0));
    assert_all_near(&xs(&assembly.build(None, &sources)), &[7.0, 9.0]);
    let mut axis = PatternAxis::world(WorldAxis::X);
    axis.flip = true;
    edit(&mut assembly, InstancePatternChange::SetAxis(axis));
    assert_all_near(&xs(&assembly.build(None, &sources)), &[3.0, 1.0]);
}

/// A leg turning on the side of a grounded base, six of it around the base's own axis.
fn jointed_legs() -> (Assembly, Fixed) {
    let data = data_id();
    let source = source_cube();
    let mut assembly = assembly_of(data, &[(TABLE, 0.0, true), (LEG, 5.0, false)]);
    let snap = |instance, center| {
        Some(Box::new(Snap::new(
            Uuid::from_u128(instance),
            SnapGeometry::FaceCenter(face_at(&source, center)),
            None,
        )))
    };
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: JOINT,
        name: "Hinge".into(),
        kind: JointKind::Revolute,
        axis: JointAxis::Z,
        first: snap(LEG, [0.0, 0.5, 0.5]),
        second: snap(TABLE, [1.0, 0.5, 0.5]),
        ..Joint::default()
    }));
    assembly.apply(AssemblyTransaction::AddPattern(pattern(
        PATTERN,
        &[leg()],
        circular(6, 360.0),
    )));
    (assembly, Fixed::of(&[(data, source)]))
}

#[test]
fn turning_the_joint_of_the_first_leg_turns_all_of_them() {
    let (mut assembly, sources) = jointed_legs();
    let before = assembly.build(None, &sources);
    assembly.apply(AssemblyTransaction::EditJoint {
        id: JOINT,
        change: JointChange::SetAngle(40.0),
    });
    let after = assembly.build(None, &sources);
    let moved = placement(&after, leg()) * placement(&before, leg()).inverse();
    assert!(moved.rotation.angle() > 0.6, "the first leg turned");
    for index in 1..6 {
        let expected = turn(0.0, 0.0, 60.0 * f64::from(index)) * placement(&after, leg());
        assert_same_place(&placement(&after, copy(index)), &expected);
    }
}

/// An axis along the lower edge of the leg at its y 0, which runs along X.
fn along_the_leg() -> PatternAxis {
    PatternAxis {
        on: Some(leg()),
        reference: AxisRef::Edge(Box::new(edge_at(&source_cube(), [0.5, 0.0, 0.0]))),
        flip: false,
    }
}

/// The copies a drag can take, each with how it moves.
fn draggable(built: &BuiltAssembly) -> Vec<(Uuid, Freedom)> {
    let copies = built.copies.iter().map(|c| (c.id, built.freedom(c.id)));
    copies.filter(|(_, by)| *by != Freedom::Held).collect()
}

/// Checks that turning the leg's joint by 25 degrees moves every copy the way its freedom says,
/// and returns how many copies a drag can take.
fn assert_pulled_copies_follow(assembly: &Assembly, sources: &Fixed) -> usize {
    let before = assembly.build(None, sources);
    let mut turned = assembly.clone();
    let angle = assembly.joint(JOINT).unwrap().angle_deg;
    turned.apply(AssemblyTransaction::EditJoint {
        id: JOINT,
        change: JointChange::SetAngle(angle + 25.0),
    });
    let after = turned.build(None, sources);
    assert_eq!(before.joint_errors, []);
    let freedoms = draggable(&before);
    for (id, freedom) in &freedoms {
        let Freedom::Joint {
            joint: JOINT,
            axis,
            turns: true,
            slides: false,
            across: None,
            ball: None,
        } = *freedom
        else {
            panic!("{freedom:?}");
        };
        let expected = axis * turn(0.0, 0.0, 25.0) * axis.inverse() * placement(&before, *id);
        assert_same_place(&placement(&after, *id), &expected);
    }
    freedoms.len()
}

#[test]
fn pulling_any_copy_turns_the_joint_of_the_first_leg() {
    let (mut assembly, sources) = jointed_legs();
    assert_eq!(assert_pulled_copies_follow(&assembly, &sources), 5);
    // The joint placed the other way round turns the same way seen from the copies.
    let joint = assembly.joint(JOINT).unwrap().clone();
    assembly.apply(AssemblyTransaction::RemoveJoint(JOINT));
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        first: joint.second.clone(),
        second: joint.first.clone(),
        ..joint
    }));
    assert_eq!(assert_pulled_copies_follow(&assembly, &sources), 5);
}

/// A Ball and a Planar joint move the copies about the center and along the plane where they lie.
#[test]
fn pulling_a_copy_of_a_leg_on_a_ball_or_a_plane_moves_as_the_leg_seen_from_it() {
    for kind in [JointKind::Ball, JointKind::Planar] {
        let (mut assembly, sources) = jointed_legs();
        for change in [JointChange::SetKind(kind), JointChange::SetAngle(0.0)] {
            assembly.apply(AssemblyTransaction::EditJoint { id: JOINT, change });
        }
        let before = assembly.build(None, &sources);
        assert_eq!(before.joint_errors, []);
        let joint = assembly.joint(JOINT).unwrap();
        let swing = Swing {
            tilt_deg: 20.0,
            direction_deg: 30.0,
        };
        let change = match kind {
            JointKind::Ball => joint.swung(swing),
            _ => joint.slid_across(joint.across().map(|offset| offset + 3.0)),
        };
        assembly.apply(AssemblyTransaction::EditJoint {
            id: JOINT,
            change: change.unwrap(),
        });
        let after = assembly.build(None, &sources);
        let freedoms = draggable(&before);
        assert_eq!(freedoms.len(), 5);
        for (id, freedom) in freedoms {
            let step = match freedom {
                Freedom::Joint {
                    ball: Some(ball), ..
                } => ball.frame * swing.rotation() * ball.frame.inverse(),
                Freedom::Joint {
                    across: Some([first, second]),
                    ..
                } => Translation3::from((first + second) * 3.0) * UnitQuaternion::identity(),
                _ => panic!("{freedom:?}"),
            };
            assert_same_place(&placement(&after, id), &(step * placement(&before, id)));
        }
    }
}

#[test]
fn copies_along_an_edge_of_the_moving_leg_go_with_it() {
    let (mut assembly, sources) = jointed_legs();
    for change in [
        InstancePatternChange::SetKind(linear(3, 2.0)),
        InstancePatternChange::SetAxis(along_the_leg()),
        InstancePatternChange::SetCount(3),
    ] {
        edit(&mut assembly, change);
    }
    assert_eq!(assert_pulled_copies_follow(&assembly, &sources), 2);
}

#[test]
fn copies_of_copies_follow_through_both_patterns() {
    let (mut assembly, sources) = jointed_legs();
    assembly.apply(AssemblyTransaction::AddPattern(pattern(
        OUTER,
        &[PATTERN],
        linear(3, 40.0),
    )));
    assert_eq!(assert_pulled_copies_follow(&assembly, &sources), 17);

    // Along the leg's own edge the copies of its copies move neither like it nor like them.
    edit_outer(
        &mut assembly,
        InstancePatternChange::SetAxis(along_the_leg()),
    );
    assert_eq!(assert_pulled_copies_follow(&assembly, &sources), 7);
    let built = assembly.build(None, &sources);
    let left: Vec<_> = (built.copies.iter())
        .filter(|c| built.freedom(c.id) == Freedom::Held)
        .collect();
    assert_eq!(left.len(), 10);
    assert!(left.iter().all(|c| c.pattern == OUTER));
}

fn edit_outer(assembly: &mut Assembly, change: InstancePatternChange) {
    assembly.apply(AssemblyTransaction::EditPattern { id: OUTER, change });
}

#[test]
fn copies_of_a_held_part_hold_still() {
    let (mut assembly, sources) = legs(linear(3, 2.0));
    assembly.apply(AssemblyTransaction::EditInstance {
        id: leg(),
        change: InstanceChange::SetGrounded(true),
    });
    let built = assembly.build(None, &sources);
    assert_eq!(draggable(&built), []);
    assert_eq!(built.freedom(copy(1)), Freedom::Held);
}

#[test]
fn pulling_a_copy_of_a_free_part_moves_the_part_so_the_copy_follows() {
    let (mut assembly, sources, _) = around_a_table();
    let before = assembly.build(None, &sources);
    let shift = [2.0, 1.0, 0.5];
    for index in 1..4 {
        assert_eq!(before.freedom(copy(index)), Freedom::Free { root: leg() });
        let (part, to_part) = before.pulled(copy(index));
        assert_eq!(part, leg());
        let by = to_part * nalgebra::Vector3::from(shift);
        let mut moved = at(13.0);
        for (to, by) in moved.translation.iter_mut().zip(by.iter()) {
            *to += by;
        }
        assembly.apply(AssemblyTransaction::EditInstance {
            id: leg(),
            change: InstanceChange::SetPlacement(moved),
        });
        let after = assembly.build(None, &sources);
        let mut expected = placement(&before, copy(index));
        expected.translation.vector += nalgebra::Vector3::from(shift);
        assert_same_place(&placement(&after, copy(index)), &expected);
    }
    let own = (leg(), nalgebra::Isometry3::identity());
    assert_eq!(before.pulled(leg()), own);
}

/// Legs around the edge of a round table top standing at x 10, and the table's source.
fn around_a_table() -> (Assembly, Fixed, Arc<BuiltModel>) {
    let (leg_data, table_data) = (data_id(), data_id());
    let table = source_cylinder();
    let mut assembly = assembly_of(leg_data, &[(LEG, 13.0, false)]);
    assembly.apply(AssemblyTransaction::AddInstance(common::instance(
        TABLE, table_data, 10.0, true,
    )));
    let axis = PatternAxis {
        on: Some(Uuid::from_u128(TABLE)),
        reference: AxisRef::Edge(Box::new(edge_at(&table, [0.5, 0.5, 1.0]))),
        flip: false,
    };
    assembly.apply(AssemblyTransaction::AddPattern(pattern(
        PATTERN,
        &[leg()],
        InstancePatternKind::Circular {
            axis,
            count: 4,
            angle_deg: 360.0,
        },
    )));
    let sources = Fixed::of(&[(leg_data, source_cube()), (table_data, Arc::clone(&table))]);
    (assembly, sources, table)
}

/// The turn from the first leg to its copy `index`, whichever way the edge runs.
fn assert_around(built: &BuiltAssembly, x: f64) {
    let first = placement(built, leg());
    let half = turn(x, 0.5, 180.0) * first;
    assert_same_place(&placement(built, copy(2)), &half);
    let quarters = [turn(x, 0.5, 90.0) * first, turn(x, 0.5, -90.0) * first];
    let near = |a: &Isometry3<f64>, b: &Isometry3<f64>| {
        (a.translation.vector - b.translation.vector).norm() < 1e-6
    };
    assert!(quarters.iter().any(|q| near(&placement(built, copy(1)), q)));
}

#[test]
fn an_axis_on_a_part_follows_the_part() {
    let (mut assembly, sources, _) = around_a_table();
    assert_around(&assembly.build(None, &sources), 10.5);
    assembly.apply(AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(TABLE),
        change: InstanceChange::SetPlacement(at(8.0)),
    });
    assert_around(&assembly.build(None, &sources), 8.5);
}

#[test]
fn a_lost_axis_places_no_copies_and_says_why() {
    let (mut assembly, sources, _) = around_a_table();
    let mut axis = assembly.patterns()[0].kind.axis().unwrap().clone();
    let AxisRef::Edge(edge) = &mut axis.reference else {
        panic!("the axis is an edge");
    };
    edge.name.step = Uuid::from_u128(999);
    edge.fingerprint.size *= 7.0;
    edit(&mut assembly, InstancePatternChange::SetAxis(axis));
    let built = assembly.build(None, &sources);
    assert!(built.copies.is_empty());
    assert_eq!(built.model.occurrences.len(), 2);
    let [(id, PatternError::Axis(_))] = built.pattern_errors[..] else {
        panic!("{:?}", built.pattern_errors);
    };
    assert_eq!(id, PATTERN);

    assembly.apply(AssemblyTransaction::RemoveInstance(Uuid::from_u128(TABLE)));
    let built = assembly.build(None, &sources);
    assert_eq!(built.pattern_errors, [(PATTERN, PatternError::AxisPart)]);
}

/// A plate of 1 x 1 x 1 mm with a hole of 0.4 mm drilled through it at (`x`, 0.5) by step `step`.
fn plate(step: u128, x: f64) -> Arc<BuiltModel> {
    let mut plate = PersistentData::default();
    common::cube(&mut plate, 0.0, 1);
    let hole = Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: vec![Point2D::new(x, 0.5)],
        kind: HoleKind::Simple { diameter: 0.4 },
        extent: ExtrudeExtent::ThroughAll,
        points: None,
        references: Vec::new(),
        drill: None,
        concentric: None,
        size: None,
        thread: None,
        along: None,
        cylinder: None,
    };
    common::add(&mut plate, step, ModelingOperation::Hole(hole));
    let plate = plate.build();
    assert!(plate.errors.is_empty(), "{:?}", plate.errors);
    Arc::new(plate)
}

#[test]
fn a_hole_made_again_a_little_aside_turns_the_copies_about_it_and_warns() {
    let (leg_data, plate_data) = (data_id(), data_id());
    let first = plate(3, 0.5);
    let mut assembly = assembly_of(leg_data, &[(LEG, 13.0, false)]);
    assembly.apply(AssemblyTransaction::AddInstance(common::instance(
        TABLE, plate_data, 10.0, true,
    )));
    let axis = PatternAxis {
        on: Some(Uuid::from_u128(TABLE)),
        reference: AxisRef::Edge(Box::new(edge_at(&first, [0.5, 0.5, 1.0]))),
        flip: false,
    };
    let mut around = circular(4, 360.0);
    *around.axis_mut().unwrap() = axis;
    assembly.apply(AssemblyTransaction::AddPattern(pattern(
        PATTERN,
        &[leg()],
        around,
    )));
    let with = |plate: Arc<BuiltModel>| {
        assembly.build(
            None,
            &Fixed::of(&[(leg_data, source_cube()), (plate_data, plate)]),
        )
    };
    let built = with(first);
    assert_around(&built, 10.5);
    assert!(built.pattern_warnings.is_empty());

    let built = with(plate(4, 0.52));
    assert_eq!(built.pattern_errors, []);
    assert_around(&built, 10.52);
    assert_eq!(built.pattern_warnings, [PATTERN]);
}

#[test]
fn a_row_along_an_edge_of_the_copied_part_turns_with_it() {
    let (mut assembly, sources) = legs(linear(3, 2.0));
    let along_y = PatternAxis {
        on: Some(leg()),
        reference: AxisRef::Edge(Box::new(edge_at(&source_cube(), [0.0, 0.5, 0.0]))),
        flip: false,
    };
    edit(&mut assembly, InstancePatternChange::SetAxis(along_y));
    let steps = |assembly: &Assembly| -> Vec<nalgebra::Vector3<f64>> {
        let built = assembly.build(None, &sources);
        let from = placement(&built, leg()).translation.vector;
        let copies = built.copies.iter();
        copies
            .map(|c| placement(&built, c.id).translation.vector - from)
            .collect()
    };
    let lie_along = |steps: &[nalgebra::Vector3<f64>], direction: nalgebra::Vector3<f64>| {
        assert_eq!(steps.len(), 2);
        for (step, length) in steps.iter().zip([2.0, 4.0]) {
            assert!((step.norm() - length).abs() < 1e-9, "{step}");
            assert!((step.dot(&direction).abs() - length).abs() < 1e-9, "{step}");
        }
    };
    lie_along(&steps(&assembly), nalgebra::Vector3::y());
    let turned = Placement {
        translation: [5.0, 0.0, 0.0],
        rotation_deg: [0.0, 0.0, 90.0],
    };
    assembly.apply(AssemblyTransaction::EditInstance {
        id: leg(),
        change: InstanceChange::SetPlacement(turned),
    });
    lie_along(&steps(&assembly), nalgebra::Vector3::x());
}

#[test]
fn a_switched_type_keeps_the_count_and_the_axis_and_drops_what_was_typed() {
    let (mut assembly, _) = legs(linear(5, 2.0));
    let y = PatternAxis::world(WorldAxis::Y);
    edit(&mut assembly, InstancePatternChange::SetAxis(y.clone()));
    edit(&mut assembly, typed(Number::Count, "legs"));
    edit(&mut assembly, typed(Number::Spacing, "gap"));
    let skipped = InstancePatternChange::SetSkipped(CopyKey::Index(1), true);
    edit(&mut assembly, skipped);

    let expected = |kind| InstancePattern {
        expressions: assembly_expressions(&[(Number::Count, "legs")]),
        ..pattern(PATTERN, &[leg()], kind)
    };
    // Also to the type it has already.
    edit(
        &mut assembly,
        InstancePatternChange::SetKind(linear(3, 7.0)),
    );
    let row = InstancePatternKind::Linear {
        direction: y.clone(),
        count: 5,
        spacing: 7.0,
    };
    assert_eq!(assembly.patterns(), [expected(row)]);

    edit(
        &mut assembly,
        InstancePatternChange::SetKind(circular(6, 90.0)),
    );
    let around = InstancePatternKind::Circular {
        axis: y,
        count: 5,
        angle_deg: 90.0,
    };
    assert_eq!(assembly.patterns(), [expected(around.clone())]);

    // The spacing typed by somebody who had not seen the switch.
    edit(&mut assembly, typed(Number::Spacing, "gap"));
    edit(&mut assembly, typed(Number::Spacing, "4"));
    assert_eq!(assembly.patterns(), [expected(around)]);
    assert!(assembly.parameter_uses("gap").is_empty());
}

fn assembly_expressions(typed: &[(Number, &str)]) -> Expressions {
    let typed: Vec<(Number, Expression)> = typed
        .iter()
        .map(|(number, text)| (*number, Expression::new(*text, Units::default())))
        .collect();
    serde_json::from_value(serde_json::to_value(typed).unwrap()).unwrap()
}

fn typed(number: Number, text: &str) -> InstancePatternChange {
    InstancePatternChange::SetExpression(number, Some(Expression::new(text, Units::default())))
}

#[test]
fn a_count_reading_a_parameter_follows_it_through_a_rename_and_a_delete() {
    let (mut assembly, sources) = legs(linear(3, 2.0));
    let set = |assembly: &mut Assembly, name: &str, text: &str| {
        assembly.apply(AssemblyTransaction::SetParameter(Parameter::new(
            name, text,
        )));
    };
    set(&mut assembly, "legs", "4");
    edit(&mut assembly, typed(Number::Count, "legs + 1"));
    let copies = |assembly: &Assembly| assembly.build(None, &sources).copies.len();
    assert_eq!(copies(&assembly), 4);
    assert_eq!(assembly.parameter_uses("legs"), [PATTERN]);

    assembly.apply(AssemblyTransaction::RenameParameter {
        from: "legs".into(),
        to: "feet".into(),
    });
    set(&mut assembly, "feet", "6");
    assert_eq!(copies(&assembly), 6);

    assembly.apply(AssemblyTransaction::DeleteParameter {
        name: "feet".into(),
        value: Some("6".into()),
    });
    let pattern = &assembly.patterns()[0];
    assert!(pattern.expressions.iter().next().is_none());
    assert_eq!(pattern.value(Number::Count), Some(7.0));
    assert_eq!(copies(&assembly), 6);
}

#[test]
fn a_count_a_pattern_cannot_make_keeps_the_stored_one_with_an_error() {
    let (mut assembly, sources) = legs(linear(3, 2.0));
    for text in ["1", "2.5", "501"] {
        edit(&mut assembly, typed(Number::Count, text));
        let built = assembly.build(None, &sources);
        assert_eq!(built.copies.len(), 2, "{text}");
        assert_eq!(built.input_errors.len(), 1, "{text}");
    }
}

#[test]
fn a_pattern_goes_with_the_last_part_it_copies() {
    let data = data_id();
    let mut assembly = assembly_of(data, &[(LEG, 0.0, true), (TABLE, 5.0, false)]);
    let both = [leg(), Uuid::from_u128(TABLE)];
    assembly.apply(AssemblyTransaction::AddPattern(pattern(
        PATTERN,
        &both,
        linear(2, 1.0),
    )));
    assembly.apply(AssemblyTransaction::AddPattern(pattern(
        OUTER,
        &[PATTERN],
        linear(2, 1.0),
    )));
    assembly.apply(AssemblyTransaction::RemoveInstance(leg()));
    assert_eq!(assembly.patterns()[0].parts, [Uuid::from_u128(TABLE)]);
    assembly.apply(AssemblyTransaction::RemoveInstance(Uuid::from_u128(TABLE)));
    assert_eq!(assembly.patterns(), []);
}

#[test]
fn an_edit_of_a_deleted_pattern_does_not_bring_it_back() {
    let (mut assembly, _) = legs(linear(3, 2.0));
    assembly.apply(AssemblyTransaction::RemovePattern(PATTERN));
    edit(&mut assembly, InstancePatternChange::SetCount(6));
    assert_eq!(assembly.patterns(), []);
}

#[test]
fn a_pattern_of_a_pattern_copies_all_it_places_and_numbers_them_on() {
    let (mut assembly, sources) = legs(linear(3, 2.0));
    let up = InstancePatternKind::Linear {
        direction: PatternAxis::world(WorldAxis::Z),
        count: 2,
        spacing: 10.0,
    };
    assembly.apply(AssemblyTransaction::AddPattern(pattern(
        OUTER,
        &[PATTERN],
        up,
    )));
    let built = assembly.build(None, &sources);
    assert_eq!(built.copies.len(), 5);
    assert!(built.copies.iter().all(|c| c.of == leg()));
    let numbers: Vec<u32> = built
        .model
        .occurrences
        .iter()
        .filter_map(|o| Some(o.copy?.number))
        .collect();
    assert_eq!(numbers, [2, 3, 4, 5, 6]);
    let heights: Vec<f64> = built
        .copies
        .iter()
        .map(|c| placement(&built, c.id).translation.vector.z)
        .collect();
    assert_all_near(&heights, &[0.0, 0.0, 10.0, 10.0, 10.0]);
}

#[test]
fn a_place_left_out_keeps_the_ids_and_numbers_of_the_others() {
    let (mut assembly, sources) = legs(linear(4, 2.0));
    edit(
        &mut assembly,
        InstancePatternChange::SetSkipped(CopyKey::Index(1), true),
    );
    let built = assembly.build(None, &sources);
    let ids: Vec<Uuid> = built.copies.iter().map(|c| c.id).collect();
    assert_eq!(ids, [copy(2), copy(3)]);
    assert_eq!(built.model.occurrences[1].copy.unwrap().number, 3);
    edit(
        &mut assembly,
        InstancePatternChange::SetSkipped(CopyKey::Index(1), false),
    );
    assert_eq!(assembly.build(None, &sources).copies.len(), 3);
}

#[test]
fn the_copies_of_a_pattern_are_known_without_a_build() {
    let (mut assembly, sources) = legs(linear(4, 5.0));
    let skipped = InstancePatternChange::SetSkipped(CopyKey::Index(2), true);
    edit(&mut assembly, skipped);
    let rows = pattern(OUTER, &[PATTERN, leg()], linear(3, 10.0));
    assembly.apply(AssemblyTransaction::AddPattern(rows));
    let built = assembly.build(None, &sources);
    for id in [PATTERN, OUTER] {
        let copies = built.copies.iter().filter(|copy| copy.pattern == id);
        let copies: Vec<Uuid> = copies.map(|copy| copy.id).collect();
        assert_eq!(assembly.copies_of(id), Some(copies));
    }
    assert_eq!(assembly.copies_of(leg()), None);
}

#[test]
fn a_pattern_fails_when_its_part_is_gone_but_not_while_it_copies_none_yet() {
    let data = data_id();
    let mut assembly = assembly_of(data, &[(LEG, 0.0, true)]);
    let sources = Fixed::of(&[(data, source_cube())]);
    let new = pattern(PATTERN, &[], linear(3, 2.0));
    assembly.apply(AssemblyTransaction::AddPattern(new));
    let built = assembly.build(None, &sources);
    assert_eq!(
        (&built.copies[..], &built.pattern_errors[..]),
        (&[][..], &[][..])
    );

    let gone = InstancePatternChange::SetParts(vec![Uuid::from_u128(999)]);
    edit(&mut assembly, gone);
    let built = assembly.build(None, &sources);
    assert!(built.copies.is_empty());
    assert_eq!(built.pattern_errors, [(PATTERN, PatternError::NoParts)]);
}

#[test]
fn more_copies_than_one_pattern_makes_are_refused() {
    let data = data_id();
    let mut assembly = assembly_of(data, &[(LEG, 0.0, true), (TABLE, 5.0, false)]);
    assembly.apply(AssemblyTransaction::AddPattern(pattern(
        PATTERN,
        &[leg(), Uuid::from_u128(TABLE)],
        linear(300, 2.0),
    )));
    let built = assembly.build(None, &Fixed::of(&[(data, source_cube())]));
    assert!(built.copies.is_empty());
    assert_eq!(built.pattern_errors, [(PATTERN, PatternError::TooMany)]);
}

#[test]
fn a_hidden_copy_stays_out_of_the_view_and_the_others_show() {
    let (assembly, sources) = legs(linear(3, 2.0));
    let session = AssemblySession {
        hidden: [copy(1)].into(),
        ..AssemblySession::default()
    };
    let built = assembly.build(Some(&session), &sources);
    let shown: Vec<bool> = built.model.occurrences.iter().map(|o| o.shown).collect();
    assert_eq!(shown, [true, false, true]);
}

/// Joints, hidden parts and exploded views keep these ids, so they never change.
#[test]
fn copy_ids_never_change() {
    let ids = [1, 2, 499].map(|index| copy(index).to_string());
    assert_eq!(ids, PINNED);
}

/// The id of a copy at a hole is made of the JSON of its name as a file holds it, nested however deep.
#[test]
fn copies_at_holes_keep_their_ids_on_deep_names() {
    use modeling_module::holes::HoleKey;
    use modeling_module::topo::name::{CapSide, NameTag, SubshapeKind, TopoName};
    for levels in [1, 23, 24, 25, 50, 300] {
        let name = |step: u128, tag, parents| TopoName {
            step: Uuid::from_u128(step),
            kind: SubshapeKind::Face,
            tag,
            parents,
        };
        let end = || NameTag::FaceExtrudeCap { side: CapSide::End };
        let below = (1..levels).fold(name(0, end(), vec![]), |below, step| {
            name(step, end(), vec![below])
        });
        let bore = NameTag::HoleWall {
            center: 0,
            section: 0,
        };
        let key = CopyKey::Hole(HoleKey {
            wall: name(900, bore, vec![below]),
            point: None,
        });
        let head = |step: u128, tag: &str| {
            let step = Uuid::from_u128(step);
            format!("{{\"step\":\"{step}\",\"kind\":\"Face\",\"tag\":{{{tag}}},\"parents\":[")
        };
        let mut json = String::from("{\"wall\":");
        json += &head(900, "\"HoleWall\":{\"center\":0,\"section\":0}");
        for step in (0..levels).rev() {
            json += &head(step, "\"FaceExtrudeCap\":{\"side\":\"End\"}");
        }
        json += &"]}".repeat(usize::try_from(levels).unwrap() + 1);
        json.push('}');
        let hashed = [leg().as_bytes(), &[1][..], json.as_bytes()].concat();
        assert_eq!(
            copy_id(PATTERN, &key, leg()),
            Uuid::new_v5(&PATTERN, &hashed),
            "{levels}"
        );
    }
}

const PINNED: [&str; 3] = [
    "2bac4fc3-f848-5148-b476-90223fd9a605",
    "4ae1afbb-91af-57d9-ac5d-f2dfee11399d",
    "4b056140-4bb8-51df-8719-353b98ff9a6f",
];

#[test]
fn an_assembly_without_patterns_is_written_as_before() {
    let assembly = assembly_of(data_id(), &[(LEG, 0.0, true)]);
    let json = serde_json::to_value(&assembly).expect("an assembly serializes");
    assert!(json.get("patterns").is_none(), "{json}");
}
