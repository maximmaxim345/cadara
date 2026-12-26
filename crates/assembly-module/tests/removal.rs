//! What goes with a deleted part or pattern, and which joints on copies can never work again.

mod common;
use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::joint::{Joint, Snap};
use assembly_module::number::Expressions;
use assembly_module::pattern::{
    copy_id, CopyKey, InstancePattern, InstancePatternChange, InstancePatternKind, PatternAxis,
};
use common::{assembly_of, data_id, edge_at, face_at, source_cube};
use modeling_module::holes::HoleKey;
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use uuid::Uuid;

const LEG: Uuid = Uuid::from_u128(1);
const FOOT: Uuid = Uuid::from_u128(2);
const CAP: Uuid = Uuid::from_u128(3);
const ROW: Uuid = Uuid::from_u128(20);
const GRID: Uuid = Uuid::from_u128(21);
const JOINT: Uuid = Uuid::from_u128(30);
const HELD: Uuid = Uuid::from_u128(31);

fn linear(axis: WorldAxis, count: u32) -> InstancePatternKind {
    InstancePatternKind::Linear {
        direction: PatternAxis::world(axis),
        count,
        spacing: 2.0,
    }
}

fn add(assembly: &mut Assembly, id: Uuid, parts: &[Uuid], kind: InstancePatternKind) {
    assembly.apply(AssemblyTransaction::AddPattern(InstancePattern {
        id,
        name: String::new(),
        parts: parts.to_vec(),
        kind,
        skipped: Vec::new(),
        expressions: Expressions::default(),
    }));
}

fn join(assembly: &mut Assembly, id: Uuid, first: Uuid, second: Uuid) {
    let snap = |part| {
        let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
        Some(Box::new(Snap::new(part, origin, None)))
    };
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id,
        first: snap(first),
        second: snap(second),
        ..Joint::default()
    }));
}

fn parts() -> Assembly {
    assembly_of(
        data_id(),
        &[(1, 0.0, true), (2, 0.0, true), (3, 0.0, false)],
    )
}

fn index(pattern: Uuid, index: u32, part: Uuid) -> Uuid {
    copy_id(pattern, &CopyKey::Index(index), part)
}

/// Deletes what goes with `id` and returns the assembly left.
fn without(assembly: &Assembly, id: Uuid) -> Assembly {
    let mut left = assembly.clone();
    for edit in assembly.remove(&assembly.removal(&[id], None)) {
        left.apply(edit);
    }
    left
}

#[test]
fn joints_on_copies_a_lower_count_dropped_go_with_the_pattern() {
    let mut assembly = parts();
    add(&mut assembly, ROW, &[LEG], linear(WorldAxis::X, 4));
    add(&mut assembly, GRID, &[ROW], linear(WorldAxis::Y, 3));
    // On the sixth leg of the third row, and on the same leg of the row itself.
    let sixth = index(ROW, 5, LEG);
    join(&mut assembly, JOINT, CAP, index(GRID, 2, sixth));
    join(&mut assembly, HELD, CAP, sixth);
    let removal = assembly.removal(&[GRID], None);
    assert_eq!(removal.on_copies, [JOINT]);
    assert!(removal.patterns.is_empty());
    let left = without(&assembly, GRID);
    assert_eq!(left.joints().len(), 1);
    assert_eq!(left.joints()[0].id, HELD);

    let removal = assembly.removal(&[LEG], None);
    assert_eq!(removal.on_copies, [JOINT, HELD]);
    assert_eq!(removal.patterns, [ROW, GRID]);
    let left = without(&assembly, LEG);
    assert!(left.joints().is_empty() && left.patterns().is_empty());
}

#[test]
fn only_joints_on_copies_of_the_deleted_part_go_with_it() {
    let mut assembly = parts();
    add(&mut assembly, ROW, &[LEG, FOOT], linear(WorldAxis::X, 4));
    join(&mut assembly, JOINT, CAP, index(ROW, 1, FOOT));
    join(&mut assembly, HELD, CAP, index(ROW, 1, LEG));
    let removal = assembly.removal(&[FOOT], None);
    assert_eq!(removal.on_copies, [JOINT]);
    assert!(removal.patterns.is_empty() && removal.emptied.is_empty());
    assert!(assembly.removal(&[CAP], None).on_copies.is_empty());
}

#[test]
fn a_joint_of_the_part_with_its_own_copy_is_named_once() {
    let mut assembly = parts();
    add(&mut assembly, ROW, &[LEG], linear(WorldAxis::X, 4));
    join(&mut assembly, JOINT, LEG, index(ROW, 1, LEG));
    let removal = assembly.removal(&[LEG], None);
    assert_eq!(
        (&removal.joints[..], &removal.on_copies[..]),
        (&[JOINT][..], &[][..])
    );
}

/// A joint on a copy in a hole nobody knows any more goes once no pattern fills holes.
#[test]
fn joints_in_holes_go_with_the_last_pattern_that_could_fill_them() {
    let mut assembly = parts();
    let fill = InstancePatternKind::Holes { joint: Some(JOINT) };
    let wall = face_at(&source_cube(), [0.5, 0.5, 1.0]).name;
    let key = CopyKey::Hole(HoleKey { wall, point: None });
    add(&mut assembly, ROW, &[LEG], fill.clone());
    add(&mut assembly, GRID, &[FOOT], fill);
    join(&mut assembly, HELD, CAP, copy_id(ROW, &key, LEG));
    assert!(assembly.removal(&[ROW], None).on_copies.is_empty());
    let one = without(&assembly, GRID);
    assert_eq!(one.joints().len(), 1);
    assert_eq!(one.removal(&[ROW], None).on_copies, [HELD]);
    // A hole it leaves out is known by its name.
    assembly.apply(AssemblyTransaction::EditPattern {
        id: ROW,
        change: InstancePatternChange::SetSkipped(key, true),
    });
    assert_eq!(assembly.removal(&[ROW], None).on_copies, [HELD]);
}

#[test]
fn a_pattern_losing_its_axis_or_joint_is_named() {
    let mut assembly = parts();
    let mut axis = PatternAxis::world(WorldAxis::X);
    axis.on = Some(FOOT);
    axis.reference = AxisRef::Edge(Box::new(edge_at(&source_cube(), [0.5, 0.0, 0.0])));
    let along = InstancePatternKind::Linear {
        direction: axis,
        count: 3,
        spacing: 2.0,
    };
    add(&mut assembly, ROW, &[LEG], along);
    join(&mut assembly, JOINT, CAP, FOOT);
    let fill = InstancePatternKind::Holes { joint: Some(JOINT) };
    add(&mut assembly, GRID, &[CAP], fill);
    assert_eq!(assembly.removal(&[FOOT], None).emptied, [ROW, GRID]);
    // The one it copies takes the pattern along instead.
    let removal = assembly.removal(&[CAP], None);
    assert_eq!(
        (&removal.emptied[..], &removal.patterns[..]),
        (&[][..], &[GRID][..])
    );
}
