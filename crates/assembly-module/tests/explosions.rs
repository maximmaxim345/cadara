//! Exploded views: how their steps move the parts shown, and that nothing else moves with them.

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::{BuiltAssembly, WrittenAssembly};
use assembly_module::explosion::{
    Along, ExplodeStep, Exploded, ExplosionChange, Extent, StepProblem,
};
use assembly_module::joint::{JointChange, JointKind};
use assembly_module::session::AssemblySession;
use modeling_module::occurrence::Occurrence;
use modeling_module::transfer::{Reader, Writer};
use module::DataSection;
use nalgebra::Vector3;
use std::collections::BTreeSet;

mod common;
use common::exploded::{apart, explosion, id, row, shown, stacked, step, VIEW, X, Y, Z};
use common::{assembly_of, assert_near, bounds, data_id};

#[test]
fn steps_add_up_over_where_the_parts_stand() {
    let (assembly, sources) = row(vec![
        step(1, &[2, 3], Y, 10.0),
        step(2, &[3], Along::of_assembly([0.0, 0.0, 2.0]), -5.0),
    ]);
    let built = assembly.build(Some(&apart(None)), &sources);

    assert_eq!(
        shown(&built),
        [
            (id(1), [0.0, 0.0, 0.0]),
            (id(2), [2.0, 10.0, 0.0]),
            (id(3), [4.0, 10.0, -5.0]),
        ]
    );
    // The shape and so every pick, section and mesh lies where the parts show.
    let (min, max) = bounds(&built.model.shape);
    assert_near(min, [0.0, 0.0, -5.0]);
    assert_near(max, [5.0, 11.0, 1.0]);
    assert!(!built.is_apart(id(1)));
    assert!(built.is_apart(id(3)));
    let stands: [f64; 3] = built.placement(id(3)).unwrap().translation.vector.into();
    assert_eq!(stands, [4.0, 0.0, 0.0]);
}

#[test]
fn the_order_of_the_steps_changes_no_end_position() {
    let steps = [
        step(1, &[2, 3], Y, 10.0),
        step(2, &[3], X, 5.0),
        step(3, &[2], Z, 0.1),
    ];
    let end = |order: [usize; 3]| {
        let (assembly, sources) = row(order.iter().map(|i| steps[*i].clone()).collect());
        shown(&assembly.build(Some(&apart(None)), &sources))
    };
    assert_eq!(end([0, 1, 2]), end([2, 1, 0]));
    assert_eq!(end([0, 1, 2]), end([1, 0, 2]));
}

#[test]
fn the_view_shows_the_steps_up_to_the_open_one() {
    let (assembly, sources) = row(vec![step(1, &[2], Y, 10.0), step(2, &[2], X, 5.0)]);
    let at = |until| shown(&assembly.build(Some(&apart(until)), &sources))[1].1;
    assert_eq!(at(Some(id(201))), [2.0, 10.0, 0.0]);
    assert_eq!(at(Some(id(202))), [7.0, 10.0, 0.0]);
    // A step that went, as an Undo in the dialog takes one, shows them all.
    assert_eq!(at(Some(id(999))), [7.0, 10.0, 0.0]);
}

/// Where the part 2 shows with the slider at each of `amounts`.
fn slid(steps: Vec<ExplodeStep>, amounts: &[u16]) -> Vec<[f64; 3]> {
    let (assembly, sources) = row(steps);
    let at = |amount: &u16| {
        let mut session = apart(None);
        session.exploded.as_mut().unwrap().extent = Extent::Amount(*amount);
        shown(&assembly.build(Some(&session), &sources))[1].1
    };
    amounts.iter().map(at).collect()
}

#[test]
fn the_slider_moves_the_steps_one_after_another() {
    let steps = vec![step(1, &[2, 3], Y, 10.0), step(2, &[2], X, 8.0)];
    assert_eq!(
        slid(steps, &[0, 250, 500, 750, 1000, u16::MAX]),
        [
            [2.0, 0.0, 0.0],
            [2.0, 5.0, 0.0],
            [2.0, 10.0, 0.0],
            [6.0, 10.0, 0.0],
            [10.0, 10.0, 0.0],
            [10.0, 10.0, 0.0],
        ]
    );
}

#[test]
fn a_step_that_moves_nothing_takes_no_share_of_the_slider() {
    let gone = Along {
        of: Some(id(9)),
        ..X
    };
    let steps = vec![
        step(1, &[9], Y, 10.0),
        step(2, &[2], Y, 10.0),
        step(3, &[2], gone, 5.0),
        step(4, &[2], X, 0.0),
        step(5, &[2], X, 8.0),
    ];
    let (assembly, sources) = row(steps.clone());
    let places = assembly.build(None, &sources).places();
    assert_eq!(assembly.explosions()[0].moving_steps(&places), 2);
    assert_eq!(slid(steps, &[500]), [[2.0, 10.0, 0.0]]);
}

#[test]
fn a_trail_has_one_corner_per_change_of_direction() {
    let (assembly, sources) = row(vec![
        step(1, &[2], Y, 10.0),
        step(2, &[2], Along::of_assembly([0.0, 2.0, 0.0]), 5.0),
        step(3, &[2, 3], X, 8.0),
        step(4, &[2], X, -2.0),
    ]);
    let trail = |part: u128, extent| -> Vec<[f64; 3]> {
        let session = AssemblySession {
            exploded: Some(Exploded {
                explosion: VIEW,
                extent,
            }),
            ..AssemblySession::default()
        };
        let trails = assembly.build(Some(&session), &sources).trails;
        let trail = trails.get(&id(part)).cloned().unwrap_or_default();
        trail.into_iter().map(Into::into).collect()
    };
    let start = [0.0; 3];
    let turned = [start, [0.0, 15.0, 0.0], [8.0, 15.0, 0.0], [6.0, 15.0, 0.0]];
    assert_eq!(trail(2, Extent::APART), turned);
    assert_eq!(trail(3, Extent::APART), [start, [8.0, 0.0, 0.0]]);
    assert!(
        trail(1, Extent::APART).is_empty(),
        "a part that stays has none"
    );
    // On the way the trail ends where the part shows.
    assert_eq!(
        trail(2, Extent::UpTo(id(201))),
        turned[..1]
            .iter()
            .copied()
            .chain([[0.0, 10.0, 0.0]])
            .collect::<Vec<_>>()
    );
    assert_eq!(trail(2, Extent::Amount(375)), [start, [0.0, 12.5, 0.0]]);
    assert!(trail(2, Extent::Amount(0)).is_empty());
}

#[test]
fn a_direction_on_a_part_turns_with_its_joint() {
    let (mut assembly, sources) = stacked(JointKind::Revolute, 0.0);
    let upright = assembly.build(None, &sources);
    let place = upright.placement(id(2)).unwrap();
    let along = Along::of_part(id(2), &place, Vector3::x());
    assembly.apply(AssemblyTransaction::AddExplosion(explosion(vec![step(
        1,
        &[2],
        along,
        10.0,
    )])));
    let moved = |assembly: &Assembly| {
        let built = assembly.build(Some(&apart(None)), &sources);
        let together = built.placement(id(2)).unwrap().translation.vector;
        let shown = built.model.occurrences[1].placement.translation.vector;
        <[f64; 3]>::from(shown - together)
    };
    assert_near(moved(&assembly), [10.0, 0.0, 0.0]);

    let before = assembly.build(None, &sources).placement(id(2)).unwrap();
    assembly.apply(AssemblyTransaction::EditJoint {
        id: id(10),
        change: JointChange::SetAngle(90.0),
    });
    let after = assembly.build(None, &sources).placement(id(2)).unwrap();
    let turned = after.rotation * before.rotation.inverse() * Vector3::new(10.0, 0.0, 0.0);
    assert!(
        turned.x.abs() < 1e-9,
        "the joint turned the part: {turned:?}"
    );
    assert_near(moved(&assembly), turned.into());
}

#[test]
fn a_step_skips_gone_parts_and_undo_of_the_delete_brings_them_back() {
    let steps = vec![step(1, &[2, 3], Y, 10.0), step(2, &[3], X, 5.0)];
    let (assembly, sources) = row(steps.clone());
    let mut without = assembly.clone();
    without.apply(AssemblyTransaction::RemoveInstance(id(3)));
    let built = without.build(Some(&apart(None)), &sources);
    assert_eq!(
        shown(&built),
        [(id(1), [0.0, 0.0, 0.0]), (id(2), [2.0, 10.0, 0.0])]
    );
    let placed = |part| without.instance(part).is_some();
    let kept = without.explosion(VIEW).unwrap();
    assert_eq!(kept.steps, steps);
    assert_eq!(kept.steps[0].problem(placed), None);
    assert_eq!(kept.steps[1].problem(placed), Some(StepProblem::PartsGone));

    // The delete replayed after the steps and before them ends the same.
    let mut before = row(Vec::new()).0;
    before.apply(AssemblyTransaction::RemoveInstance(id(3)));
    before.apply(AssemblyTransaction::EditExplosion {
        id: VIEW,
        change: ExplosionChange::SetSteps(steps),
    });
    assert_eq!(before.explosions(), without.explosions());
}

#[test]
fn a_step_whose_direction_follows_a_gone_part_stays_together() {
    let along = Along {
        of: Some(id(3)),
        direction: [0.0, 1.0, 0.0],
    };
    let (mut assembly, sources) = row(vec![step(1, &[2], along, 10.0), step(2, &[2], X, 1.0)]);
    assembly.apply(AssemblyTransaction::RemoveInstance(id(3)));
    let built = assembly.build(Some(&apart(None)), &sources);
    assert_eq!(shown(&built)[1], (id(2), [3.0, 0.0, 0.0]));
    let first = &assembly.explosions()[0].steps[0];
    assert_eq!(
        first.problem(|part| assembly.instance(part).is_some()),
        Some(StepProblem::DirectionGone)
    );
}

#[test]
fn a_step_without_a_finite_distance_or_direction_moves_nothing() {
    let (assembly, sources) = row(vec![
        step(1, &[2], X, f64::NAN),
        step(2, &[2], X, f64::INFINITY),
        step(3, &[2], Along::of_assembly([0.0; 3]), 5.0),
        step(4, &[2], Along::of_assembly([f64::NAN, 0.0, 0.0]), 5.0),
        step(5, &[2], Y, 3.0),
    ]);
    let built = assembly.build(Some(&apart(None)), &sources);
    assert_eq!(shown(&built)[1], (id(2), [2.0, 3.0, 0.0]));
}

#[test]
fn grounding_a_part_shown_apart_stores_where_it_really_stands() {
    let (mut assembly, sources) = stacked(JointKind::Rigid, 0.0);
    assembly.apply(AssemblyTransaction::AddExplosion(explosion(vec![step(
        1,
        &[2],
        Z,
        // Adding and taking off a tenth would leave a rounding error in the stored place.
        0.1,
    )])));
    let together = assembly.build(None, &sources);
    let apart = assembly.build(Some(&apart(None)), &sources);
    assert_ne!(shown(&together), shown(&apart));

    let grounded = |built: &BuiltAssembly| assembly.toggle_ground(id(2), built);
    assert_eq!(grounded(&apart), grounded(&together));
    assert_eq!(
        grounded(&apart).len(),
        2,
        "the joint moved it, so it is stored"
    );

    // A part no joint moved keeps its stored numbers.
    let (assembly, sources) = row(vec![step(1, &[2], Z, 0.1)]);
    let apart = assembly.build(Some(&self::apart(None)), &sources);
    assert_eq!(
        assembly.toggle_ground(id(2), &apart),
        [AssemblyTransaction::EditInstance {
            id: id(2),
            change: InstanceChange::SetGrounded(true),
        }]
    );
}

#[test]
fn the_joints_hold_the_same_together_and_apart() {
    let (mut assembly, sources) = stacked(JointKind::Revolute, 30.0);
    assembly.apply(AssemblyTransaction::AddExplosion(explosion(vec![step(
        1,
        &[1, 2],
        Y,
        7.0,
    )])));
    let together = assembly.build(None, &sources);
    let apart = assembly.build(Some(&apart(None)), &sources);
    assert_eq!(apart.joint_axis(id(10)), together.joint_axis(id(10)));
    assert_eq!(apart.freedom(id(2)), together.freedom(id(2)));
    assert_eq!(apart.places(), together.places());
    assert_eq!(apart.joint_errors, []);
}

#[test]
fn a_build_apart_survives_the_way_to_the_web_worker() {
    let (assembly, sources) = row(vec![step(1, &[2], Y, 10.0)]);
    let built = assembly.build(Some(&apart(None)), &sources);
    let mut writer = Writer::new();
    let written = built.write(&mut writer);
    let bytes = writer.message(&written).unwrap();
    let (reader, written): (Reader, WrittenAssembly) = Reader::read(&bytes).unwrap();
    let read = written.read(&reader).unwrap();
    assert_eq!(shown(&read), shown(&built));
    assert_eq!(read.places(), built.places());
    assert!(read.is_apart(id(2)));
    assert_eq!(read.trails, built.trails);
}

#[test]
fn changes_of_an_exploded_view_reach_only_it() {
    let (mut assembly, _) = row(vec![step(1, &[2], Y, 10.0)]);
    let mut copy = assembly
        .explosion(VIEW)
        .unwrap()
        .duplicate("Service".into());
    assert_eq!(copy.steps[0].instances, BTreeSet::from([id(2)]));
    assert_ne!(copy.steps[0].id, id(201));
    copy.id = id(101);
    assembly.apply(AssemblyTransaction::AddExplosion(copy.clone()));
    // Adding it twice, as a merge can, keeps one.
    assembly.apply(AssemblyTransaction::AddExplosion(copy));
    for change in [
        ExplosionChange::Rename("Lid off".into()),
        ExplosionChange::SetTrails(false),
        ExplosionChange::SetSteps(Vec::new()),
    ] {
        assembly.apply(AssemblyTransaction::EditExplosion { id: VIEW, change });
    }
    let names: Vec<_> = assembly
        .explosions()
        .iter()
        .map(|e| (e.name.as_str(), e.steps.len(), e.trails))
        .collect();
    assert_eq!(names, [("Lid off", 0, false), ("Service", 1, true)]);
    assembly.apply(AssemblyTransaction::RemoveExplosion(VIEW));
    assert_eq!(assembly.explosions().len(), 1);
}

#[test]
fn an_assembly_without_exploded_views_is_written_as_before() {
    let assembly = assembly_of(data_id(), &[(1, 0.0, true)]);
    let written = serde_json::to_value(&assembly).unwrap();
    assert!(written.get("explosions").is_none());
    let read: Assembly = serde_json::from_value(written).unwrap();
    assert_eq!(read, assembly);
}

/// Where the origins of `parts` lie.
fn origins(parts: &[Occurrence]) -> Vec<[f64; 3]> {
    (parts.iter())
        .map(|part| part.placement.translation.vector.into())
        .collect()
}

#[test]
fn a_trail_has_a_corner_only_where_a_part_turns() {
    let steps = vec![
        step(1, &[2, 3], Y, 10.0),
        step(2, &[2], Y, 5.0),
        step(3, &[2], X, 3.0),
        step(4, &[2, 99], Z, 0.0),
    ];
    let (assembly, sources) = row(steps);
    let built = assembly.build(None, &sources);
    let explosion = assembly.explosion(VIEW).unwrap();
    let (parts, trails) = built.apart(explosion);

    assert_eq!(
        origins(&parts),
        [[0.0; 3], [5.0, 15.0, 0.0], [4.0, 10.0, 0.0]]
    );
    // Each starts in the middle of its cube of 1 mm.
    let points: Vec<_> = trails.into_iter().map(|(_, points)| points).collect();
    assert_eq!(
        points,
        [
            vec![[2.5, 0.5, 0.5], [2.5, 15.5, 0.5], [5.5, 15.5, 0.5]],
            vec![[4.5, 0.5, 0.5], [4.5, 10.5, 0.5]],
        ]
    );

    let mut bare = explosion.clone();
    bare.trails = false;
    let (same, none) = built.apart(&bare);
    assert_eq!(origins(&same), origins(&parts));
    assert!(none.is_empty(), "its trails are off");
}

#[test]
fn parts_shown_apart_come_apart_from_where_they_stand() {
    let (assembly, sources) = row(vec![step(1, &[2], Y, 10.0)]);
    let explosion = assembly.explosion(VIEW).unwrap();
    let shown = assembly.build(Some(&apart(None)), &sources);
    let together = assembly.build(None, &sources);
    let [from_apart, from_together] = [&shown, &together].map(|built| built.apart(explosion));
    assert_eq!(origins(&from_apart.0), origins(&from_together.0));
    assert_eq!(from_apart.1, from_together.1);
    assert_eq!(
        origins(&shown.standing_parts()),
        origins(&together.standing_parts())
    );
}
