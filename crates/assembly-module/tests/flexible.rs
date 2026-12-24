//! What an assembly keeps of a flexible instance it places.

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::{BuiltAssembly, SourceError, Sources};
use assembly_module::flexible::{Flexible, PlacedWith, Position};
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::number::{Number, Numbered};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{assembly_of, data_id, source_cube, Fixed};

const HINGE: Uuid = Uuid::from_u128(10);

#[test]
fn a_joint_keeps_one_value_per_number_until_all_are_reset() {
    let inner = [Uuid::from_u128(7)];
    let mut flexible = Flexible::default();
    flexible.set(&inner, HINGE, Number::Angle, Some(90.0));
    flexible.set(&[], HINGE, Number::Offset, Some(2.0));
    flexible.set(&[], HINGE, Number::Angle, Some(30.0));
    flexible.set(&[], HINGE, Number::Angle, Some(45.0));
    assert_eq!(flexible.iter().count(), 2, "one entry per joint and path");
    assert_eq!(flexible.get(&[], HINGE, Number::Angle), Some(45.0));
    assert_eq!(flexible.get(&[], HINGE, Number::Offset), Some(2.0));
    assert_eq!(flexible.get(&inner, HINGE, Number::Angle), Some(90.0));
    assert_eq!(flexible.get(&inner, HINGE, Number::Offset), None);

    let saved = serde_json::to_string(&flexible).unwrap();
    let read: Flexible = serde_json::from_str(&saved).unwrap();
    assert_eq!(read, flexible);

    flexible.set(&[], HINGE, Number::Angle, None);
    flexible.set(&[], HINGE, Number::Offset, None);
    flexible.set(&inner, HINGE, Number::Angle, None);
    assert!(flexible.is_empty());
}

#[test]
fn positions_read_in_any_order_are_sorted() {
    let [one, other] = [1, 2].map(Uuid::from_u128);
    let read: Flexible = serde_json::from_value(serde_json::json!({"values": [
        {"path": [one], "joint": HINGE, "angle_deg": 5.0},
        {"joint": other, "offset": 3.0},
        {"joint": one, "angle_deg": 1.0},
        {"joint": other, "offset": 4.0, "angle_deg": 2.0},
    ]}))
    .unwrap();
    let mut expected = Flexible::default();
    expected.set(&[], one, Number::Angle, Some(1.0));
    expected.set(&[], other, Number::Offset, Some(4.0));
    expected.set(&[], other, Number::Angle, Some(2.0));
    expected.set(&[one], HINGE, Number::Angle, Some(5.0));
    assert_eq!(read, expected);
}

#[test]
fn every_number_a_joint_leaves_free_has_a_position() {
    let motions = [
        JointKind::Rigid,
        JointKind::Revolute,
        JointKind::Slider,
        JointKind::Cylindrical,
        JointKind::Planar,
        JointKind::Ball,
    ];
    let on = |part| {
        let at = SnapGeometry::Origin { axis: WorldAxis::Z };
        Some(Box::new(Snap::new(Uuid::from_u128(part), at, None)))
    };
    for kind in motions {
        let mut document = assembly_of(data_id(), &[(1, 0.0, true), (2, 5.0, false)]);
        document.apply(AssemblyTransaction::AddJoint(Joint {
            id: HINGE,
            kind,
            first: on(2),
            second: on(1),
            offset: [1.0; 3],
            ..Joint::default()
        }));
        let own = &document.joints()[0];
        let mut flexible = Flexible::default();
        for (number, to) in Number::JOINT
            .into_iter()
            .zip([2.0, 3.0, 4.0, 5.0, 6.0, 7.0])
        {
            flexible.set(&[], HINGE, number, Some(to));
        }
        let saved = serde_json::to_string(&flexible).unwrap();
        assert_eq!(serde_json::from_str::<Flexible>(&saved).unwrap(), flexible);

        let placed = document.flexed(&flexible);
        let joint = &placed.joints()[0];
        for number in Number::JOINT {
            let free = kind.leaves(number);
            let expected = if free {
                flexible.get(&[], HINGE, number)
            } else {
                own.value(number)
            };
            assert_eq!(joint.value(number), expected, "{kind:?} {number:?}");
        }
    }
}

const PLACED: Uuid = Uuid::from_u128(1);

fn cabinet() -> Assembly {
    assembly_of(data_id(), &[(1, 0.0, true)])
}

const fn edit(change: InstanceChange) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance { id: PLACED, change }
}

const fn moved(joint: Uuid, number: Number, value: Option<f64>) -> AssemblyTransaction {
    edit(InstanceChange::SetPosition(Position {
        path: Vec::new(),
        joint,
        number,
        value,
    }))
}

fn position(assembly: &Assembly, joint: Uuid) -> Option<f64> {
    let flexible = assembly.instance(PLACED)?.flexible.as_ref()?;
    flexible.get(&[], joint, Number::Angle)
}

#[test]
fn a_position_changes_one_joint_of_a_flexible_instance() {
    let left = Uuid::from_u128(20);
    let mut cabinet = cabinet();
    cabinet.apply(moved(left, Number::Angle, Some(90.0)));
    assert_eq!(cabinet.instances()[0].flexible, None, "it is rigid");

    cabinet.apply(edit(InstanceChange::SetFlexible(true)));
    cabinet.apply(moved(left, Number::Angle, Some(90.0)));
    cabinet.apply(moved(HINGE, Number::Angle, Some(30.0)));
    cabinet.apply(edit(InstanceChange::SetFlexible(true)));
    assert_eq!(position(&cabinet, left), Some(90.0));
    assert_eq!(position(&cabinet, HINGE), Some(30.0));

    cabinet.apply(moved(left, Number::Angle, None));
    assert_eq!(position(&cabinet, left), None);
    assert_eq!(position(&cabinet, HINGE), Some(30.0));

    cabinet.apply(edit(InstanceChange::SetFlexible(false)));
    cabinet.apply(edit(InstanceChange::SetFlexible(true)));
    assert_eq!(position(&cabinet, HINGE), None, "rigid drops the positions");
}

#[test]
fn a_position_supersedes_only_one_of_the_same_number() {
    let left = Uuid::from_u128(20);
    let angle = moved(HINGE, Number::Angle, Some(1.0));
    assert!(moved(HINGE, Number::Angle, None).supersedes(&angle));
    assert!(!moved(HINGE, Number::Offset, Some(1.0)).supersedes(&angle));
    assert!(!moved(left, Number::Angle, Some(1.0)).supersedes(&angle));
}

#[test]
fn the_changes_between_two_lists_of_positions_turn_one_into_the_other() {
    let left = Uuid::from_u128(20);
    let mut from = Flexible::default();
    from.set(&[], left, Number::Angle, Some(10.0));
    from.set(&[PLACED], HINGE, Number::Offset, Some(2.0));
    let mut to = from.clone();
    to.set(&[], left, Number::Angle, None);
    to.set(&[], HINGE, Number::Angle, Some(5.0));

    let mut cabinet = cabinet();
    cabinet.apply(edit(InstanceChange::SetFlexible(true)));
    for change in Flexible::default().changes_to(&from) {
        cabinet.apply(edit(change));
    }
    assert_eq!(cabinet.instances()[0].flexible, Some(from.clone()));
    let changes = from.changes_to(&to);
    assert_eq!(changes.len(), 2);
    for change in changes {
        cabinet.apply(edit(change));
    }
    assert_eq!(cabinet.instances()[0].flexible, Some(to));
}

/// A cube, or one with a joint on a part it doesn't have, which fails.
fn built(fails: bool) -> Arc<BuiltAssembly> {
    let cube = data_id();
    let mut assembly = assembly_of(cube, &[(1, 0.0, true)]);
    if fails {
        let on = |part| {
            let at = SnapGeometry::Origin { axis: WorldAxis::Z };
            Some(Box::new(Snap::new(Uuid::from_u128(part), at, None)))
        };
        assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: HINGE,
            first: on(1),
            second: on(2),
            ..Joint::default()
        }));
    }
    Arc::new(assembly.build(None, &Fixed::of(&[(cube, source_cube())])))
}

/// The same assembly for every data, as its document has it and for a flexible instance.
struct Door {
    document: Arc<BuiltAssembly>,
    flexed: Arc<BuiltAssembly>,
}

impl Sources for Door {
    fn built(
        &self,
        data: project::DataId,
        with: PlacedWith<'_>,
    ) -> Result<Arc<BuiltModel>, SourceError> {
        let built = self.assembly(data, with).ok_or(SourceError::Missing)?;
        Ok(Arc::clone(&built.model))
    }

    fn assembly(&self, _data: project::DataId, with: PlacedWith<'_>) -> Option<Arc<BuiltAssembly>> {
        let flexible = with.flexible.is_some();
        Some(Arc::clone(if flexible {
            &self.flexed
        } else {
            &self.document
        }))
    }
}

#[test]
fn a_joint_failing_only_at_the_positions_of_an_instance_fails_that_instance() {
    let mut cabinet = assembly_of(data_id(), &[(1, 0.0, true), (2, 5.0, true)]);
    let id = Uuid::from_u128(2);
    cabinet.apply(AssemblyTransaction::EditInstance {
        id,
        change: InstanceChange::SetFlexible(true),
    });
    let failing = |document: bool| {
        let door = Door {
            document: built(document),
            flexed: built(true),
        };
        cabinet.build(None, &door).position_failures
    };
    assert_eq!(failing(false), [(vec![id], HINGE)]);
    assert_eq!(failing(true), [], "the joint fails in the document too");
}

/// An assembly placing [`Door`] flexible, as its document has it and in a flexible instance.
struct Cabinet(Door);

impl Cabinet {
    fn build(&self, door: &Arc<BuiltAssembly>) -> Arc<BuiltAssembly> {
        let mut cabinet = assembly_of(data_id(), &[(7, 0.0, true)]);
        cabinet.apply(AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(7),
            change: InstanceChange::SetFlexible(true),
        });
        let door = Door {
            document: Arc::clone(&self.0.document),
            flexed: Arc::clone(door),
        };
        Arc::new(cabinet.build(None, &door))
    }
}

impl Sources for Cabinet {
    fn built(
        &self,
        data: project::DataId,
        with: PlacedWith<'_>,
    ) -> Result<Arc<BuiltModel>, SourceError> {
        let built = self.assembly(data, with).ok_or(SourceError::Missing)?;
        Ok(Arc::clone(&built.model))
    }

    fn assembly(&self, _data: project::DataId, with: PlacedWith<'_>) -> Option<Arc<BuiltAssembly>> {
        let own = &self.0;
        let door = if with.flexible.is_some() {
            &own.flexed
        } else {
            &own.document
        };
        Some(self.build(door))
    }
}

#[test]
fn a_joint_failing_two_levels_down_fails_the_instance_that_moved_it() {
    let mut kitchen = assembly_of(data_id(), &[(1, 0.0, true)]);
    kitchen.apply(edit(InstanceChange::SetFlexible(true)));
    let failing = |document: bool| {
        let cabinet = Cabinet(Door {
            document: built(document),
            flexed: built(true),
        });
        kitchen.build(None, &cabinet).position_failures
    };
    assert_eq!(failing(false), [(vec![PLACED, Uuid::from_u128(7)], HINGE)]);
    assert_eq!(failing(true), [], "the joint fails in the document too");
}
