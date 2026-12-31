//! What happens to copies of a pattern alone: places left out and filled again, copies taken out
//! as parts of their own, and a pattern broken up.

mod common;
use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::number::Expressions;
use assembly_module::pattern::{
    copy_id, CopyKey, InstancePattern, InstancePatternChange, InstancePatternKind, PatternAxis,
};
use assembly_module::session::AssemblySession;
use assembly_module::tool::pattern::emptied_pattern;
use assembly_module::tool::ItemTool;
use common::{at, data_id, drill_at, edge_at, face_at, instance, plate, source_bolt, Fixed};
use common::{source_cube, source_tube};
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::HoleKind;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use nalgebra::Isometry3;
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

const FIRST: Uuid = Uuid::from_u128(1);
const PLATE: Uuid = Uuid::from_u128(2);
const WASHER: Uuid = Uuid::from_u128(3);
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
        expressions: Expressions::default(),
    }
}

fn row(axis: WorldAxis, count: u32, spacing: f64) -> InstancePatternKind {
    InstancePatternKind::Linear {
        direction: PatternAxis::world(axis),
        count,
        spacing,
    }
}

struct Assy {
    assembly: Assembly,
    sources: Fixed,
}

impl Assy {
    /// A cube at x 0 copied along X to `count` places 2 mm apart.
    fn cubes(count: u32) -> Self {
        let cube = data_id();
        let mut assembly = Assembly::default();
        assembly.apply(AssemblyTransaction::AddInstance(instance(
            1, cube, 0.0, true,
        )));
        let row = pattern(PATTERN, &[FIRST], row(WorldAxis::X, count, 2.0));
        assembly.apply(AssemblyTransaction::AddPattern(row));
        Self {
            assembly,
            sources: Fixed::of(&[(cube, source_cube())]),
        }
    }

    /// A bolt joined to a hole of a plate that `drill` drilled, a washer joined to the bolt, and a
    /// pattern copying both into the other holes. `rim` is the circle of the first hole.
    fn bolted(plate: Arc<BuiltModel>, rim: [f64; 3]) -> Self {
        let [bolts, plates, washers] = [data_id(), data_id(), data_id()];
        let mut assembly = Assembly::default();
        for (id, source, x, grounded) in [
            (2, plates, 0.0, true),
            (1, bolts, 50.0, false),
            (3, washers, 60.0, false),
        ] {
            assembly.apply(AssemblyTransaction::AddInstance(instance(
                id, source, x, grounded,
            )));
        }
        let snap = |instance, part: &BuiltModel, at| {
            let at = SnapGeometry::CircleCenter(edge_at(part, at));
            Some(Box::new(Snap::new(instance, at, None)))
        };
        let (bolt, washer) = (source_bolt(), source_tube());
        for (id, first, second) in [
            (
                JOINT,
                snap(FIRST, &bolt, [0.5, 0.5, 0.0]),
                snap(PLATE, &plate, rim),
            ),
            (
                Uuid::from_u128(31),
                snap(WASHER, &washer, [0.5, 0.5, 0.0]),
                snap(FIRST, &bolt, [0.5, 0.5, 0.5]),
            ),
        ] {
            assembly.apply(AssemblyTransaction::AddJoint(Joint {
                id,
                name: format!("Rigid {}", id.as_u128() - 29),
                kind: JointKind::Rigid,
                first,
                second,
                angle_deg: 20.0,
                offset: [0.1, 0.2, 0.3],
                ..Joint::default()
            }));
        }
        let fill = InstancePatternKind::Holes { joint: Some(JOINT) };
        let fill = pattern(PATTERN, &[FIRST, WASHER], fill);
        assembly.apply(AssemblyTransaction::AddPattern(fill));
        Self {
            assembly,
            sources: Fixed::of(&[(bolts, bolt), (plates, plate), (washers, washer)]),
        }
    }

    fn build(&self) -> BuiltAssembly {
        self.assembly.build(None, &self.sources)
    }

    fn apply(&mut self, edits: impl FnOnce(&ItemTool, &BuiltAssembly) -> Vec<AssemblyTransaction>) {
        let session = AssemblySession::default();
        let edits = edits(&ItemTool::new(&self.assembly, &session), &self.build());
        assert!(!edits.is_empty());
        for edit in edits {
            self.assembly.apply(edit);
        }
    }

    fn left_out(&self) -> Vec<CopyKey> {
        let session = AssemblySession::default();
        let pattern = self
            .assembly
            .pattern(PATTERN)
            .expect("the pattern is there");
        ItemTool::new(&self.assembly, &session).left_out(pattern, &self.build())
    }
}

/// Every placed part by its id.
fn placed(built: &BuiltAssembly) -> BTreeMap<Uuid, Isometry3<f64>> {
    assert_eq!(built.joint_errors, []);
    assert_eq!(built.pattern_errors, []);
    let placed = built.model.occurrences.iter();
    placed.map(|o| (o.id, o.placement)).collect()
}

/// Asserts that the same parts stand at the same places.
fn assert_same(before: &BTreeMap<Uuid, Isometry3<f64>>, after: &BTreeMap<Uuid, Isometry3<f64>>) {
    assert!(before.keys().eq(after.keys()), "{before:?} != {after:?}");
    for (id, was) in before {
        let moved = (was.translation.vector - after[id].translation.vector).norm();
        let turned = was.rotation.angle_to(&after[id].rotation);
        assert!(moved < 1e-6 && turned < 1e-6, "{id}: {moved} mm, {turned}");
    }
}

fn copy(index: u32) -> Uuid {
    copy_id(PATTERN, &CopyKey::Index(index), FIRST)
}

#[test]
fn a_place_left_out_is_filled_again() {
    let mut cubes = Assy::cubes(5);
    let all = placed(&cubes.build());
    cubes.apply(|tool, built| tool.leave_out(&[copy(2), copy(3)], built));
    let some = placed(&cubes.build());
    assert_eq!(some.len(), 3);
    assert!(!some.contains_key(&copy(2)) && !some.contains_key(&copy(3)));
    assert_eq!(cubes.left_out(), [CopyKey::Index(2), CopyKey::Index(3)]);
    cubes.apply(|tool, built| tool.restore_places(&tool.assembly().patterns()[0], built));
    assert_same(&all, &placed(&cubes.build()));
    assert!(cubes.left_out().is_empty());
}

/// A place holds the copies of the bolt and of its washer, which go together.
#[test]
fn leaving_out_every_place_left_empties_the_pattern() {
    let spots = [(-20.0, 0.0), (0.0, 0.0), (20.0, 0.0)];
    let mut bolted = Assy::bolted(drilled(&spots), [-20.0, 0.0, 5.0]);
    let built = bolted.build();
    let ids: Vec<Uuid> = built.copies.iter().map(|c| c.id).collect();
    let [bolt, washer, other, _] = ids[..] else {
        panic!("two copies at each of two places: {ids:?}");
    };
    assert_eq!(emptied_pattern(&[bolt], &built), None);
    assert_eq!(emptied_pattern(&[bolt, washer], &built), None);
    assert_eq!(emptied_pattern(&[bolt, other], &built), Some(PATTERN));
    assert_eq!(emptied_pattern(&[bolt, other, PLATE], &built), None);

    bolted.apply(|tool, built| tool.leave_out(&[other], built));
    let built = bolted.build();
    assert_eq!(built.copies.len(), 2);
    assert_eq!(emptied_pattern(&[washer], &built), Some(PATTERN));
}

#[test]
fn a_copy_taken_out_is_a_part_at_the_same_place_with_the_same_id() {
    let mut cubes = Assy::cubes(4);
    let before = placed(&cubes.build());
    cubes.apply(|tool, built| tool.take_out(&[copy(2)], built));
    let own = cubes.assembly.instance(copy(2)).expect("a part of its own");
    assert_eq!((own.number, own.grounded), (2, false));
    let built = cubes.build();
    assert_eq!(built.copies.len(), 2);
    assert_same(&before, &placed(&built));
    // Moved or deleted, its place in the pattern stays empty.
    cubes.assembly.apply(AssemblyTransaction::EditInstance {
        id: copy(2),
        change: InstanceChange::SetPlacement(at(30.0)),
    });
    assert_eq!(cubes.build().copies.len(), 2);
    assert!(cubes.left_out().is_empty(), "a part of it stands elsewhere");
    cubes
        .assembly
        .apply(AssemblyTransaction::RemoveInstance(copy(2)));
    assert_eq!(cubes.build().copies.len(), 2);
    assert_eq!(cubes.left_out(), [CopyKey::Index(2)]);
}

#[test]
fn placements_past_the_highest_number_a_file_can_hold_keep_that_number() {
    for number in [u32::MAX - 1, u32::MAX] {
        let mut cubes = Assy::cubes(3);
        let mut last = instance(9, cubes.assembly.instances()[0].source, 30.0, false);
        last.number = number;
        let source = last.source;
        cubes.assembly.apply(AssemblyTransaction::AddInstance(last));
        assert_eq!(cubes.assembly.next_number(source), u32::MAX);
        cubes.apply(|tool, built| tool.take_out(&[copy(1), copy(2)], built));
        for own in [copy(1), copy(2)] {
            assert_eq!(cubes.assembly.instance(own).unwrap().number, u32::MAX);
        }
    }
}

#[test]
fn two_writers_taking_out_the_same_copy_leave_one_part() {
    let spots = [(-20.0, 0.0), (0.0, 0.0), (20.0, 0.0)];
    let mut bolted = Assy::bolted(drilled(&spots), [-20.0, 0.0, 5.0]);
    let bolt = bolted.build().copies[0].id;
    let before = placed(&bolted.build());
    let session = AssemblySession::default();
    let other = ItemTool::new(&bolted.assembly, &session).take_out(&[bolt], &bolted.build());
    bolted.apply(|tool, built| tool.take_out(&[bolt], built));
    let once = bolted.assembly.clone();
    for edit in other {
        bolted.assembly.apply(edit);
    }
    assert_eq!(bolted.assembly, once);
    assert_same(&before, &placed(&bolted.build()));
}

fn drilled(centers: &[(f64, f64)]) -> Arc<BuiltModel> {
    let mut part = plate();
    let bore = HoleKind::Simple { diameter: 2.0 };
    drill_at(&mut part, 3, centers, bore, ExtrudeExtent::ThroughAll);
    Arc::new(part.build())
}

#[test]
fn a_bolt_taken_out_brings_its_washer_and_both_joints() {
    let spots = [(-20.0, 0.0), (0.0, 0.0), (20.0, 0.0)];
    let mut bolted = Assy::bolted(drilled(&spots), [-20.0, 0.0, 5.0]);
    let before = placed(&bolted.build());
    assert_eq!(before.len(), 7);
    let bolt = bolted.build().copies[2].id;
    bolted.apply(|tool, built| tool.take_out(&[bolt], built));
    assert_eq!(bolted.assembly.instances().len(), 5);
    let joints = bolted.assembly.joints();
    let names: Vec<&str> = joints.iter().map(|j| j.name.as_str()).collect();
    assert_eq!(names, ["Rigid 1", "Rigid 2", "Rigid 3", "Rigid 4"]);
    assert_eq!(joints[2].offset, joints[0].offset);
    assert_same(&before, &placed(&bolted.build()));

    // The joints hold them: the plate takes them along.
    let onto = |assembly: &mut Assembly| {
        assembly.apply(AssemblyTransaction::EditInstance {
            id: PLATE,
            change: InstanceChange::SetPlacement(at(7.0)),
        });
    };
    onto(&mut bolted.assembly);
    for (id, now) in placed(&bolted.build()) {
        let shift = now.translation.vector - before[&id].translation.vector;
        assert!((shift.x - 7.0).abs() < 1e-6, "{id} moved by {shift}");
    }
}

#[test]
fn copied_joints_skip_taken_numbers_when_the_largest_number_is_taken() {
    let spots = [(-20.0, 0.0), (0.0, 0.0), (20.0, 0.0)];
    let mut bolted = Assy::bolted(drilled(&spots), [-20.0, 0.0, 5.0]);
    bolted.assembly.apply(AssemblyTransaction::EditJoint {
        id: JOINT,
        change: assembly_module::joint::JointChange::Rename("Rigid 4294967295".into()),
    });
    let bolt = bolted.build().copies[2].id;
    bolted.apply(|tool, built| tool.take_out(&[bolt], built));
    let names: Vec<_> = bolted
        .assembly
        .joints()
        .iter()
        .map(|j| j.name.as_str())
        .collect();
    assert_eq!(names, ["Rigid 4294967295", "Rigid 2", "Rigid 1", "Rigid 3"]);
}

/// The joint of a bolt taken out of a hole through two flanges is on the flange it was on.
#[test]
fn a_bolt_taken_out_stays_on_its_flange() {
    let spots = [(-20.0, 0.0), (0.0, 0.0), (20.0, 0.0)];
    let mut part = PersistentData::default();
    common::block(&mut part, common::square(30.0), 45.0, 1);
    let bore = HoleKind::Simple { diameter: 2.0 };
    drill_at(&mut part, 3, &spots, bore, ExtrudeExtent::ThroughAll);
    common::slot(&mut part, 5, [5.0, 40.0]);
    let bracket = Arc::new(part.build());
    for z in [45.0, 5.0] {
        let mut bolted = Assy::bolted(Arc::clone(&bracket), [0.0, 0.0, z]);
        let before = placed(&bolted.build());
        assert_eq!(before.len(), 7);
        bolted.apply(|tool, built| tool.break_up(PATTERN, built));
        assert_eq!(bolted.assembly.joints().len(), 6);
        assert_same(&before, &placed(&bolted.build()));
    }
}

/// Every snap a joint may hold a bolt in a hole by comes along to the other hole.
#[test]
fn every_kind_of_snap_moves_to_the_other_hole() {
    let mut part = plate();
    let bore = HoleKind::Counterbore {
        diameter: 2.0,
        bore_diameter: 6.0,
        bore_depth: 2.0,
    };
    let centers = [(-20.0, 0.0), (20.0, 10.0)];
    drill_at(&mut part, 3, &centers, bore, ExtrudeExtent::ThroughAll);
    let plate = Arc::new(part.build());
    let wall = || {
        let near = |f: &occara::shape::Face| {
            f.cylinder_radius().is_some_and(|r| (r - 1.0).abs() < 1e-6)
                && f.centroid().is_some_and(|c| (c.x() + 20.0).abs() < 1e-6)
        };
        let face = plate.shape.faces().find(near).expect("the bore");
        common::reference(&plate, &occara::shape::Shape::from_face(&face))
    };
    let top = [-20.0, 0.0, 5.0];
    let snaps = [
        SnapGeometry::CircleCenter(edge_at(&plate, top)),
        SnapGeometry::CylinderAxis(wall()),
        SnapGeometry::CylinderEnd {
            face: Box::new(wall()),
            rim: edge_at(&plate, top),
        },
        SnapGeometry::FaceCenter(face_at(&plate, [-20.0, 0.0, 2.0])),
    ];
    for snap in snaps {
        let mut bolted = Assy::bolted(Arc::clone(&plate), top);
        let second = Some(Box::new(Snap::new(PLATE, snap.clone(), None)));
        bolted.assembly.apply(AssemblyTransaction::EditJoint {
            id: JOINT,
            change: assembly_module::joint::JointChange::SetSecond(second),
        });
        let before = placed(&bolted.build());
        assert_eq!(before.len(), 5, "{snap:?}");
        let bolt = bolted.build().copies[0].id;
        bolted.apply(|tool, built| tool.take_out(&[bolt], built));
        assert_eq!(bolted.assembly.joints().len(), 4, "{snap:?}");
        assert_same(&before, &placed(&bolted.build()));
    }
}

#[test]
fn a_broken_up_pattern_leaves_its_parts_where_they_are() {
    let mut cubes = Assy::cubes(3);
    cubes.apply(|tool, built| tool.leave_out(&[copy(1)], built));
    let before = placed(&cubes.build());
    cubes.apply(|tool, built| tool.break_up(PATTERN, built));
    assert!(cubes.assembly.patterns().is_empty());
    assert_eq!(cubes.assembly.instances().len(), 2);
    assert_same(&before, &placed(&cubes.build()));
}

#[test]
fn a_pattern_of_a_broken_up_one_goes_on() {
    let mut grid = Assy::cubes(3);
    let outer = pattern(OUTER, &[PATTERN], row(WorldAxis::Y, 3, 2.0));
    grid.assembly.apply(AssemblyTransaction::AddPattern(outer));
    let before = placed(&grid.build());
    assert_eq!(before.len(), 9);
    grid.apply(|tool, built| tool.take_out(&[copy(1)], built));
    assert_same(&before, &placed(&grid.build()));
    grid.apply(|tool, built| tool.break_up(PATTERN, built));
    assert_eq!(grid.assembly.patterns().len(), 1);
    assert_eq!(grid.build().copies.len(), 6);
    assert_same(&before, &placed(&grid.build()));
    grid.apply(|tool, built| tool.break_up(OUTER, built));
    assert_eq!(grid.assembly.instances().len(), 9);
    assert_same(&before, &placed(&grid.build()));
}

#[test]
fn a_named_part_keeps_the_name_its_copy_showed() {
    let mut cubes = Assy::cubes(3);
    cubes.assembly.apply(AssemblyTransaction::EditInstance {
        id: FIRST,
        change: InstanceChange::Rename("Leg".into()),
    });
    cubes.apply(|tool, built| tool.take_out(&[copy(2)], built));
    let own = cubes.assembly.instance(copy(2)).expect("a part of its own");
    assert_eq!(own.name, "Leg #3");
    cubes.assembly.apply(AssemblyTransaction::EditPattern {
        id: PATTERN,
        change: InstancePatternChange::SetCount(5),
    });
    assert_eq!(cubes.build().copies.len(), 3);
}
