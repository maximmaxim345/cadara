//! `Suggest steps` of the Explode dialog: what stays, which way each part leaves and how far.

use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::BuiltAssembly;
use assembly_module::explosion::ExplodeStep;
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::pattern::{
    copy_id, CopyKey, InstancePattern, InstancePatternKind, PatternAxis,
};
use assembly_module::session::{AssemblySession, DraftItem};
use assembly_module::tool::ItemTool;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use module::tool::Write;
use module::DataSection;
use std::sync::Arc;

mod common;
use common::exploded::{assembly_with, id, placed, shown, shown_apart, stacked};
use common::{assembly_of, data_id, face_at, instance, source_cube, source_rod, Fixed};

/// The suggested steps as their parts, direction, distance and whether they are even.
type Steps = Vec<(Vec<u128>, [f64; 3], f64, bool)>;

fn suggested(assembly: &Assembly, sources: &Fixed) -> (Vec<ExplodeStep>, Steps) {
    let built = assembly.build(None, sources);
    let session = AssemblySession::default();
    let steps = ItemTool::new(assembly, &session).suggested_steps(&built);
    let places = built.places();
    let short = |step: &ExplodeStep| {
        let direction = step.along.direction(&places).unwrap();
        (
            step.instances.iter().map(|id| id.as_u128()).collect(),
            direction.map(|c| (c * 1e6).round() / 1e6 + 0.0).into(),
            step.distance,
            step.evenly,
        )
    };
    let shown = steps.iter().map(short).collect();
    (steps, shown)
}

/// Adds a pattern placing two of `parts`, the copies turned half about Z or `spacing` along X.
fn copied(assembly: &mut Assembly, parts: &[u128], spacing: Option<f64>) -> Vec<uuid::Uuid> {
    let kind = match spacing {
        Some(spacing) => InstancePatternKind::Linear {
            direction: PatternAxis::world(WorldAxis::X),
            count: 2,
            spacing,
        },
        None => InstancePatternKind::Circular {
            axis: PatternAxis::world(WorldAxis::Z),
            count: 2,
            angle_deg: 360.0,
        },
    };
    let pattern = id(50);
    assembly.apply(AssemblyTransaction::AddPattern(InstancePattern {
        id: pattern,
        name: "Pattern 1".into(),
        parts: parts.iter().map(|part| id(*part)).collect(),
        kind,
        skipped: Vec::new(),
        expressions: Default::default(),
    }));
    let copy = |part: &u128| copy_id(pattern, &CopyKey::Index(1), id(*part));
    parts.iter().map(copy).collect()
}

/// The boxes of two parts reach into each other.
fn overlap(built: &BuiltAssembly) -> bool {
    let boxes: Vec<_> = built
        .model
        .occurrences
        .iter()
        .filter_map(|o| o.placed_shape()?.bounding_box())
        .collect();
    boxes.iter().enumerate().any(|(n, (a_low, a_high))| {
        boxes[..n].iter().any(|(low, high)| {
            (0..3).all(|i| a_low[i] < high[i] - 1e-3 && low[i] < a_high[i] - 1e-3)
        })
    })
}

#[test]
fn a_stack_of_copies_is_one_step_spaced_evenly() {
    let cube = data_id();
    let parts =
        (0..4u32).map(|n| placed(u128::from(n) + 1, cube, [0.0, 0.0, f64::from(n)], n == 0));
    let assembly = assembly_with(parts.collect());
    let sources = Fixed::of(&[(cube, source_cube())]);
    let (steps, short) = suggested(&assembly, &sources);
    assert_eq!(short, [(vec![2, 3, 4], [0.0, 0.0, 1.0], 0.5, true)]);

    let built = shown_apart(assembly, &sources, steps);
    let heights: Vec<f64> = shown(&built).iter().map(|(_, at)| at[2]).collect();
    assert_eq!(heights, [0.0, 1.5, 3.0, 4.5]);
    assert!(!overlap(&built));
}

#[test]
fn a_joined_part_leaves_along_its_joint_with_what_hangs_on_it() {
    let (mut assembly, _) = stacked(JointKind::Rigid, 0.0);
    let pin = data_id();
    let (cube_model, pin_model) = (source_cube(), source_rod(0.2, 0.5));
    let cube = assembly.instances()[1].source;
    for part in [3u128, 4] {
        assembly.apply(AssemblyTransaction::AddInstance(instance(
            part, pin, 9.0, false,
        )));
        let snap = |on: u128, source: &Arc<BuiltModel>, at: [f64; 3]| {
            Some(Box::new(Snap::new(
                id(on),
                SnapGeometry::FaceCenter(face_at(source, at)),
                None,
            )))
        };
        assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: id(20 + part),
            first: snap(part, &pin_model, [0.5, 0.5, 0.0]),
            second: snap(2, &cube_model, [0.5, 0.5, 1.0]),
            offset: [if part == 3 { -0.25 } else { 0.25 }, 0.0, 0.0],
            ..Joint::default()
        }));
    }
    let sources = Fixed::of(&[(cube, cube_model), (pin, pin_model)]);
    let built = assembly.build(None, &sources);
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);

    let (steps, short) = suggested(&assembly, &sources);
    let up = [0.0, 0.0, 1.0];
    let parts: Vec<_> = short
        .iter()
        .map(|(parts, along, ..)| (parts.clone(), *along))
        .collect();
    // The pins come off first, then the cube they stand on takes them along.
    assert_eq!(parts, [(vec![3, 4], up), (vec![2, 3, 4], up)]);
    assert!(short.iter().all(|(.., evenly)| !evenly));
    assert!(!overlap(&shown_apart(assembly, &sources, steps)));
}

#[test]
fn a_free_part_leaves_along_the_axis_it_lies_farthest_on() {
    let cube = data_id();
    let sources = Fixed::of(&[(cube, source_cube())]);
    let parts = vec![
        placed(1, cube, [0.0, 0.0, 0.0], true),
        placed(2, cube, [-3.0, 1.0, 0.0], false),
        placed(3, cube, [0.0, 1.0, 0.5], false),
        placed(4, cube, [0.0, 0.0, 0.0], false),
    ];
    let (_, short) = suggested(&assembly_with(parts), &sources);
    let ways: Vec<_> = short
        .iter()
        .map(|(parts, along, ..)| (parts[0], *along))
        .collect();
    assert_eq!(ways.len(), 3);
    assert!(ways.contains(&(2, [-1.0, 0.0, 0.0])));
    assert!(ways.contains(&(3, [0.0, 1.0, 0.0])));
    // One in the middle of what stays leaves upward.
    assert!(ways.contains(&(4, [0.0, 0.0, 1.0])));
}

#[test]
fn with_no_or_every_part_grounded_the_largest_stays() {
    let (cube, rod) = (data_id(), data_id());
    let sources = Fixed::of(&[(cube, source_cube()), (rod, source_rod(0.2, 0.5))]);
    let parts = vec![
        placed(1, rod, [0.0, 0.0, 1.0], false),
        placed(2, cube, [0.0, 0.0, 0.0], false),
    ];
    let (_, short) = suggested(&assembly_with(parts), &sources);
    assert_eq!(short.len(), 1);
    assert_eq!((&short[0].0, short[0].1), (&vec![1], [0.0, 0.0, 1.0]));

    // The first of two as large.
    let all = assembly_of(cube, &[(1, 0.0, true), (2, 2.0, true)]);
    let (_, short) = suggested(&all, &sources);
    assert_eq!(short.len(), 1);
    assert_eq!((&short[0].0, short[0].1), (&vec![2], [1.0, 0.0, 0.0]));

    let one = assembly_of(cube, &[(1, 0.0, false)]);
    assert!(suggested(&one, &sources).0.is_empty());
    assert!(suggested(&Assembly::default(), &sources).0.is_empty());
}

#[test]
fn suggesting_fills_the_open_dialog_as_one_edit() {
    let cube = data_id();
    let mut assembly = assembly_of(cube, &[(1, 0.0, true), (2, 1.0, false)]);
    let sources = Fixed::of(&[(cube, source_cube())]);
    let mut session = AssemblySession::default();
    let new = ItemTool::new(&assembly, &session).new_explosion(&[], None);
    for write in ItemTool::open(DraftItem::Explosion(new), true, false) {
        match write {
            Write::Persistent(tx) => assembly.apply(tx),
            Write::Session(change) => session.apply(change),
        }
    }
    let built = assembly.build(None, &sources);
    let edits = ItemTool::new(&assembly, &session).suggest(&built);
    assert_eq!(edits.len(), 1);
    assert!(assembly.explosions().is_empty(), "nothing is saved yet");
}

#[test]
fn the_copies_of_a_joined_part_leave_with_it() {
    let (mut assembly, sources) = stacked(JointKind::Rigid, 0.0);
    let copies = copied(&mut assembly, &[2], Some(3.0));
    let (steps, short) = suggested(&assembly, &sources);
    let together = vec![2, copies[0].as_u128()];
    assert_eq!(short.len(), 1, "{short:?}");
    assert_eq!((&short[0].0, short[0].1), (&together, [0.0, 0.0, 1.0]));
    assert!(!short[0].3);
    assert!(!overlap(&shown_apart(assembly, &sources, steps)));
}

#[test]
fn the_copies_of_a_free_part_leave_their_own_way() {
    let cube = data_id();
    let sources = Fixed::of(&[(cube, source_cube())]);
    let mut assembly = assembly_with(vec![
        placed(1, cube, [-0.5, -0.5, 0.0], true),
        placed(2, cube, [3.0, -0.5, 0.0], false),
    ]);
    let copies = copied(&mut assembly, &[2], None);
    let (_, short) = suggested(&assembly, &sources);
    let ways: Vec<_> = short
        .iter()
        .map(|(parts, along, ..)| (parts.clone(), *along))
        .collect();
    assert_eq!(ways.len(), 2, "{ways:?}");
    assert!(ways.contains(&(vec![2], [1.0, 0.0, 0.0])));
    assert!(ways.contains(&(vec![copies[0].as_u128()], [-1.0, 0.0, 0.0])));
}

#[test]
fn the_copies_of_a_grounded_part_stay() {
    let cube = data_id();
    let sources = Fixed::of(&[(cube, source_cube())]);
    let mut assembly = assembly_with(vec![
        placed(1, cube, [0.0, 0.0, 0.0], true),
        placed(2, cube, [0.0, 0.0, 1.0], false),
    ]);
    copied(&mut assembly, &[1], Some(3.0));
    let (_, short) = suggested(&assembly, &sources);
    let parts: Vec<_> = short.iter().map(|(parts, ..)| parts.clone()).collect();
    assert_eq!(parts, [vec![2]]);
}

/// A post on the grounded cube holds a cap, and a pattern copies both.
#[test]
fn a_copied_cap_hangs_on_the_copy_of_its_post() {
    let (mut assembly, sources) = stacked(JointKind::Rigid, 0.0);
    let source = source_cube();
    let cube = assembly.instances()[1].source;
    assembly.apply(AssemblyTransaction::AddInstance(instance(
        3, cube, 9.0, false,
    )));
    let snap = |part: u128, z: f64| {
        Some(Box::new(Snap::new(
            id(part),
            SnapGeometry::FaceCenter(face_at(&source, [0.5, 0.5, z])),
            None,
        )))
    };
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: id(11),
        first: snap(3, 0.0),
        second: snap(2, 1.0),
        ..Joint::default()
    }));
    let copies = copied(&mut assembly, &[2, 3], Some(3.0));
    let (steps, short) = suggested(&assembly, &sources);
    let sorted = |mut parts: Vec<u128>| {
        parts.sort_unstable();
        parts
    };
    let [post, cap] = [copies[0].as_u128(), copies[1].as_u128()];
    let parts: Vec<_> = short.iter().map(|(parts, ..)| parts.clone()).collect();
    // The caps come off first, then each post takes its own along.
    let caps: Vec<Vec<u128>> = parts[..parts.len() - 1].to_vec();
    assert_eq!(sorted(caps.concat()), sorted(vec![3, cap]));
    assert_eq!(parts[parts.len() - 1], sorted(vec![2, 3, post, cap]));
    assert!(!overlap(&shown_apart(assembly, &sources, steps)));
}
