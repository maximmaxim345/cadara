//! Planar joints: a part slides across the joint axis and turns about it, held at an offset
//! along it.

mod common;
use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::{BuiltAssembly, JointError};
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits, Snap};
use assembly_module::linkage::LinkageDrag;
use assembly_module::number::{axis_index, Number, Numbered};
use assembly_module::tool::joint::switch_axis;
use common::{assembly_of, data_id, face_at, source_cube, Fixed};
use modeling_module::expression::{Expression, Parameter, Units, Values};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use nalgebra::{Point3, Vector3};
use std::sync::Arc;
use uuid::Uuid;

const A: Uuid = Uuid::from_u128(900);
const B: Uuid = Uuid::from_u128(901);
const JOINT: Uuid = Uuid::from_u128(950);
const SECOND_JOINT: Uuid = Uuid::from_u128(951);

const TOP: [f64; 3] = [0.5, 0.5, 1.0];
const BOTTOM: [f64; 3] = [0.5, 0.5, 0.0];
const SIDE: [f64; 3] = [1.0, 0.5, 0.5];

/// Two unit cubes with the joints under test between them.
struct Cubes {
    assembly: Assembly,
    sources: Fixed,
    source: Arc<BuiltModel>,
}

impl Cubes {
    /// The cube A at the origin and B at x 5, the grounded of the two named.
    fn new(grounded: Uuid) -> Self {
        let (data, source) = (data_id(), source_cube());
        let instances = [(900, 0.0, grounded == A), (901, 5.0, grounded == B)];
        Self {
            assembly: assembly_of(data, &instances),
            sources: Fixed::of(&[(data, Arc::clone(&source))]),
            source,
        }
    }

    /// A Planar joint of `first`'s bottom face onto `second`'s top face.
    fn planar(&self, first: Uuid, second: Uuid) -> Joint {
        Joint {
            id: JOINT,
            name: "Planar 1".into(),
            kind: JointKind::Planar,
            first: self.face(first, BOTTOM),
            second: self.face(second, TOP),
            ..Joint::default()
        }
    }

    fn face(&self, instance: Uuid, center: [f64; 3]) -> Option<Box<Snap>> {
        let at = SnapGeometry::FaceCenter(face_at(&self.source, center));
        Some(Box::new(Snap::new(instance, at, None)))
    }

    fn join(&mut self, joint: Joint) {
        self.assembly.apply(AssemblyTransaction::AddJoint(joint));
    }

    fn edit(&mut self, changes: impl IntoIterator<Item = JointChange>) {
        for change in changes {
            self.assembly
                .apply(AssemblyTransaction::EditJoint { id: JOINT, change });
        }
    }

    fn joint(&self) -> &Joint {
        self.assembly.joint(JOINT).expect("the joint is stored")
    }

    fn build(&self) -> BuiltAssembly {
        let built = self.assembly.build(None, &self.sources);
        assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
        built
    }
}

/// Where `instance` puts its source's corner at `corner`.
fn placed(built: &BuiltAssembly, instance: Uuid, corner: [f64; 3]) -> Point3<f64> {
    let mut occurrences = built.model.occurrences.iter();
    let occurrence = occurrences
        .find(|o| o.id == instance)
        .expect("it is placed");
    occurrence.placement * Point3::from(corner)
}

fn assert_near(actual: Point3<f64>, expected: Point3<f64>) {
    let off = (actual - expected).norm();
    assert!(off < 1e-9, "{actual:?} != {expected:?}");
}

/// The axis and the directions across it a drag of `instance` moves it by.
fn planar_freedom(
    built: &BuiltAssembly,
    instance: Uuid,
) -> (nalgebra::Isometry3<f64>, [Vector3<f64>; 2]) {
    let freedom = built.freedom(instance);
    let Freedom::Joint {
        axis,
        turns: true,
        slides: false,
        across: Some(across),
        ..
    } = freedom
    else {
        panic!("a Planar joint leaves the turn and two slides, not {freedom:?}");
    };
    (axis, across)
}

#[test]
fn a_planar_joint_places_the_part_by_its_offsets_and_its_angle() {
    let mut f = Cubes::new(A);
    f.join(Joint {
        offset: [3.0, -2.0, 0.5],
        angle_deg: 90.0,
        ..f.planar(B, A)
    });
    let built = f.build();
    assert_near(placed(&built, B, BOTTOM), Point3::new(3.5, -1.5, 1.5));
    assert_near(
        placed(&built, B, [0.0, 0.0, 0.0]),
        Point3::new(4.0, -2.0, 1.5),
    );
}

#[test]
fn a_drag_slides_the_part_along_each_direction_and_turns_it_about_the_axis() {
    for axis in [JointAxis::X, JointAxis::Y, JointAxis::Z] {
        for (first, second) in [(A, B), (B, A)] {
            for grounded in [A, B] {
                for flip in [false, true] {
                    let mut f = Cubes::new(grounded);
                    f.join(Joint {
                        axis,
                        flip,
                        offset: [0.3, -0.7, 0.2],
                        angle_deg: 25.0,
                        ..f.planar(first, second)
                    });
                    let moved = if grounded == A { B } else { A };
                    let before = f.build();
                    let (about, across) = planar_freedom(&before, moved);
                    let [u, v] = f.joint().across();
                    let slid = f.joint().slid_across([u + 2.0, v - 3.0]);
                    f.edit(slid);
                    let slid = f.build();
                    let shift = across[0] * 2.0 - across[1] * 3.0;
                    for corner in [BOTTOM, SIDE] {
                        let expected = placed(&before, moved, corner) + shift;
                        assert_near(placed(&slid, moved, corner), expected);
                    }
                    let turned = f.joint().dragged(65.0, 0.0);
                    assert_eq!(turned, [JointChange::SetAngle(65.0)]);
                    f.edit(turned);
                    let turned = f.build();
                    let (about, _) = {
                        let slid = planar_freedom(&slid, moved);
                        assert!((slid.0.rotation.angle_to(&about.rotation)) < 1e-9);
                        slid
                    };
                    let by = nalgebra::Isometry3::rotation(Vector3::z() * 40f64.to_radians());
                    let turn = about * by * about.inverse();
                    for corner in [BOTTOM, SIDE] {
                        let expected = turn * placed(&slid, moved, corner);
                        assert_near(placed(&turned, moved, corner), expected);
                    }
                }
            }
        }
    }
}

#[test]
fn a_drag_back_to_the_stored_offsets_changes_nothing() {
    let f = Cubes::new(A);
    let joint = Joint {
        offset: [1.0, 2.0, 3.0],
        ..f.planar(B, A)
    };
    assert_eq!(joint.slid_across([1.0, 2.0]), None);
    assert!(joint.dragged(0.0, 7.0).is_empty(), "the offset is held");
    let slider = Joint {
        kind: JointKind::Slider,
        ..joint
    };
    assert_eq!(slider.slid_across([5.0, 5.0]), None);
}

#[test]
fn each_limit_holds_its_own_offset_or_the_angle() {
    let f = Cubes::new(A);
    let range = |min, max| Limits {
        min: Some(min),
        max: Some(max),
    };
    let mut joint = Joint {
        axis: JointAxis::Y,
        limits: JointLimits {
            angle: range(-10.0, 10.0),
            offset: range(-1.0, 1.0),
            across: [range(-2.0, 2.0), range(-3.0, 3.0)],
            tilt: None,
        },
        ..f.planar(B, A)
    };
    joint.apply_change(JointChange::SetOffset([9.0, 9.0, 9.0]));
    joint.apply_change(JointChange::SetAngle(90.0));
    assert_eq!(joint.offset, [2.0, 9.0, 3.0], "nothing holds the gap");
    assert_eq!(joint.angle_deg, 10.0);
    joint.apply_change(JointChange::SetOffset([-9.0, 0.0, -9.0]));
    assert_eq!(joint.offset, [-2.0, 0.0, -3.0]);
}

#[test]
fn limits_across_the_axis_do_not_hold_other_motions() {
    let mut joint = Joint {
        limits: JointLimits {
            across: [Limits {
                min: None,
                max: Some(1.0),
            }; 2],
            ..JointLimits::default()
        },
        ..Joint::default()
    };
    for kind in [
        JointKind::Rigid,
        JointKind::Revolute,
        JointKind::Slider,
        JointKind::Cylindrical,
    ] {
        joint.apply_change(JointChange::SetKind(kind));
        joint.apply_change(JointChange::SetOffset([5.0, 5.0, 5.0]));
        assert_eq!(joint.offset, [5.0; 3], "{kind:?}");
    }
}

#[test]
fn a_joint_without_limits_across_its_axis_saves_as_before() {
    let saved = serde_json::to_value(JointLimits::default()).unwrap();
    let off = serde_json::json!({ "min": null, "max": null });
    assert_eq!(saved, serde_json::json!({ "angle": off, "offset": off }));
    let read: JointLimits = serde_json::from_value(saved).unwrap();
    assert_eq!(read, JointLimits::default());
}

#[test]
fn an_expression_gives_an_offset_across_the_axis_until_a_drag_replaces_it() {
    let mut f = Cubes::new(A);
    f.assembly
        .apply(AssemblyTransaction::SetParameter(Parameter::new(
            "reach", "4 mm",
        )));
    f.join(f.planar(B, A));
    let typed = Expression::new("reach * 2", Units::default());
    f.edit([JointChange::SetExpression(Number::Across(1), Some(typed))]);
    let built = f.build();
    assert_near(placed(&built, B, BOTTOM), Point3::new(0.5, 8.5, 1.0));

    let joint = f.joint().clone();
    let (resolved, _) = joint.resolved(&Values::new(f.assembly.parameters()));
    let slid = resolved.slid_across([0.0, 6.0]).into_iter().collect();
    f.edit(joint.unbinding(slid));
    assert!(f.joint().expressions.is_empty());
    assert_eq!(f.joint().offset, [0.0, 6.0, 0.0]);
}

#[test]
fn an_error_in_an_expression_names_the_offset_by_its_axis() {
    let mut f = Cubes::new(A);
    f.join(Joint {
        axis: JointAxis::X,
        ..f.planar(B, A)
    });
    let typed = Expression::new("missing", Units::default());
    f.edit([JointChange::SetExpression(Number::Across(1), Some(typed))]);
    let errors = f.build().input_errors;
    assert!(
        errors[0].1.to_string().starts_with("Z offset"),
        "{}",
        errors[0].1
    );
}

#[test]
fn an_expression_for_an_offset_a_joint_does_not_have_changes_nothing() {
    let mut f = Cubes::new(A);
    f.join(f.planar(B, A));
    let typed = Expression::new("4 mm", Units::default());
    f.edit([JointChange::SetExpression(Number::Across(2), Some(typed))]);
    let built = f.build();
    assert_near(placed(&built, B, BOTTOM), Point3::new(0.5, 0.5, 1.0));
}

#[test]
fn another_axis_keeps_the_offsets_of_a_planar_joint_in_their_order() {
    let f = Cubes::new(A);
    let mut joint = Joint {
        offset: [1.0, 2.0, 3.0],
        ..f.planar(B, A)
    };
    for change in switch_axis(&joint, JointAxis::X) {
        joint.apply_change(change);
    }
    assert_eq!(joint.offset, [3.0, 1.0, 2.0]);
    assert_eq!(joint.across(), [1.0, 2.0]);
    assert_eq!(joint.offset[axis_index(joint.axis)], 3.0);
}

#[test]
fn a_planar_joint_closing_a_loop_leaves_the_part_its_slide() {
    let mut f = Cubes::new(A);
    f.join(Joint {
        kind: JointKind::Slider,
        axis: JointAxis::X,
        offset: [2.0, 0.0, 0.0],
        ..f.planar(B, A)
    });
    f.join(Joint {
        id: SECOND_JOINT,
        name: "Planar 2".into(),
        ..f.planar(B, A)
    });
    let built = f.build();
    assert_near(placed(&built, B, BOTTOM), Point3::new(2.5, 0.5, 1.0));
}

#[test]
fn a_planar_joint_closing_a_loop_at_another_height_conflicts() {
    let mut f = Cubes::new(A);
    f.join(Joint {
        kind: JointKind::Slider,
        axis: JointAxis::X,
        ..f.planar(B, A)
    });
    f.join(Joint {
        id: SECOND_JOINT,
        name: "Planar 2".into(),
        offset: [0.0, 0.0, 1.0],
        ..f.planar(B, A)
    });
    let errors = f.assembly.build(None, &f.sources).joint_errors;
    let conflict = JointError::Conflict("Planar 1".into());
    assert_eq!(errors, [(SECOND_JOINT, conflict)]);
}

/// Two cubes with B standing on top of the grounded one of the two and against the plane 2 mm
/// off its side, each by a Planar joint, the parts of each joint in the order `first` says.
fn block_on_floor_and_wall(grounded: Uuid, first: [bool; 2]) -> Cubes {
    let mut f = Cubes::new(grounded);
    let moved = if grounded == A { B } else { A };
    let pair = |first: bool| {
        if first {
            [moved, grounded]
        } else {
            [grounded, moved]
        }
    };
    let [on, under] = pair(first[0]);
    let mut floor = f.planar(on, under);
    if !first[0] {
        (floor.first, floor.second) = (f.face(grounded, TOP), f.face(moved, BOTTOM));
    }
    let [beside, against] = pair(first[1]);
    let wall = Joint {
        id: SECOND_JOINT,
        name: "Planar 2".into(),
        first: f.face(beside, SIDE),
        second: f.face(against, SIDE),
        flip: true,
        offset: [0.0, 0.0, if first[1] { 2.0 } else { -2.0 }],
        ..floor.clone()
    };
    f.join(floor);
    f.join(wall);
    f
}

#[test]
fn a_block_on_a_floor_and_against_a_wall_slides_along_both() {
    for grounded in [A, B] {
        for first in [[true, true], [true, false], [false, true], [false, false]] {
            let mut f = block_on_floor_and_wall(grounded, first);
            let moved = if grounded == A { B } else { A };
            let start = f.build();
            let from = placed(&start, moved, [0.5; 3]);
            let floor = placed(&start, grounded, TOP);
            assert!((from.x - floor.x - 2.0).abs() < 1e-6, "{from:?}");
            assert!((from.z - floor.z - 0.5).abs() < 1e-6, "{from:?}");
            let freedom = start.freedom(moved);
            // It slides too, so a finger near the axis holds nothing back.
            let linkage = Freedom::Linkage {
                joint: JOINT,
                turns_about: None,
            };
            assert_eq!(freedom, linkage);

            let mut drag = LinkageDrag::new(&start, moved, from.into()).expect("a loop holds it");
            for step in 1..=20 {
                let along = f64::from(step) / 2.0;
                let eye = [from.x + along, from.y + along, 100.0];
                drag.pull(eye, [0.0, 0.0, -1.0]);
            }
            for value in drag.changed() {
                let joint = f.assembly.joint(value.joint).unwrap().clone();
                let turned = joint.dragged(value.angle_deg, value.offset);
                for change in turned.into_iter().chain(joint.slid_across(value.across)) {
                    let id = value.joint;
                    f.assembly
                        .apply(AssemblyTransaction::EditJoint { id, change });
                }
            }
            let end = f.build();
            assert!(
                (placed(&end, moved, [0.5; 3]) - from - Vector3::y() * 10.0).norm() < 1e-6,
                "{first:?} {:?}",
                placed(&end, moved, [0.5; 3])
            );
        }
    }
}

#[test]
fn a_limit_of_a_planar_joint_stops_a_drag_through_its_loop() {
    let mut f = block_on_floor_and_wall(A, [true, true]);
    f.edit([JointChange::SetLimits(JointLimits {
        across: [
            Limits::default(),
            Limits {
                min: None,
                max: Some(4.0),
            },
        ],
        ..JointLimits::default()
    })]);
    let start = f.build();
    let from = placed(&start, B, [0.5; 3]);
    let mut drag = LinkageDrag::new(&start, B, from.into()).unwrap();
    for step in 1..=20 {
        drag.pull([from.x, from.y + f64::from(step), 100.0], [0.0, 0.0, -1.0]);
    }
    assert_eq!(drag.own().across[1], 4.0);
}

#[test]
fn a_dragged_planar_part_in_a_loop_snaps_its_offsets() {
    let f = block_on_floor_and_wall(A, [true, true]);
    let start = f.build();
    let from = placed(&start, B, [0.5; 3]);
    let mut drag = LinkageDrag::new(&start, B, from.into()).unwrap();
    drag.pull([from.x, from.y + 3.3, 100.0], [0.0, 0.0, -1.0]);
    drag.snap([(Number::Across(0), 1.0), (Number::Across(1), 3.0)]);
    let own = drag.own();
    assert_eq!(own.across[1], 3.0);
    assert!((own.across[0] - 2.0).abs() < 1e-6, "the wall holds it");
}
