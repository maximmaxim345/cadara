//! Parts hidden inside placed assemblies: what the build leaves out of the shape, what still
//! reads them and how the hidden ones are saved.

mod common;
use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::BuiltAssembly;
use assembly_module::interference::{compare, Overlap};
use assembly_module::joint::{Joint, Snap};
use assembly_module::pattern::{
    copy_id, CopyKey, InstancePattern, InstancePatternKind, PatternAxis,
};
use assembly_module::session::{AssemblySession, SessionChange};
use assembly_module::user_data::{AssemblyUserData, UserChange};
use common::{assembly_of, assert_near, bounds, data_id, face_at, instance, source_cube, Fixed};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use std::sync::Arc;
use uuid::Uuid;

const NEAR: u128 = 1;
const FAR: u128 = 2;
const FIRST: u128 = 11;
const SECOND: u128 = 12;
const OUTER: u128 = 21;
const PATTERN: Uuid = Uuid::from_u128(30);

fn path(ids: &[u128]) -> Vec<Uuid> {
    ids.iter().map(|id| Uuid::from_u128(*id)).collect()
}

/// A cube at the origin and one 2 along X.
fn pair() -> Arc<BuiltModel> {
    let part = data_id();
    assembly_of(part, &[(NEAR, 0.0, true), (FAR, 2.0, false)])
        .build(None, &Fixed::of(&[(part, source_cube())]))
        .model
}

/// The assembly placing [`pair`] at the origin and 10 along X.
fn two_pairs() -> (Assembly, Fixed) {
    let data = data_id();
    let assembly = assembly_of(data, &[(FIRST, 0.0, true), (SECOND, 10.0, true)]);
    (assembly, Fixed::of(&[(data, pair())]))
}

fn hiding(paths: &[&[u128]]) -> AssemblySession {
    AssemblySession {
        hidden_inside: paths.iter().map(|p| path(p)).collect(),
        ..AssemblySession::default()
    }
}

fn build((assembly, sources): &(Assembly, Fixed), hidden: &[&[u128]]) -> BuiltAssembly {
    assembly.build(Some(&hiding(hidden)), sources)
}

/// Where each cube of the shape starts along X, in order.
fn cubes(built: &BuiltModel) -> Vec<f64> {
    let mut starts: Vec<f64> = (built.shape.solids().iter())
        .map(|solid| bounds(solid).0[0].round())
        .collect();
    starts.sort_by(f64::total_cmp);
    starts
}

/// The paths of the parts `built` shows.
fn shown(built: &BuiltAssembly) -> Vec<Vec<Uuid>> {
    let leaves = built.model.leaves();
    let shown = leaves.iter().filter(|leaf| leaf.shown);
    shown.map(|leaf| leaf.ids()).collect()
}

#[test]
fn a_part_hidden_in_one_placed_assembly_shows_in_the_other() {
    let built = build(&two_pairs(), &[&[FIRST, FAR]]);
    assert_eq!(cubes(&built.model), [0.0, 10.0, 12.0]);
    assert_eq!(
        shown(&built),
        [[FIRST, NEAR], [SECOND, NEAR], [SECOND, FAR]].map(|p| path(&p))
    );
    assert_eq!(
        built.model.leaves().len(),
        4,
        "the hidden one keeps its row"
    );
}

#[test]
fn hiding_keeps_the_numbers_of_the_bodies() {
    let tables = two_pairs();
    assert_eq!(
        build(&tables, &[]).model.solid_bodies(),
        [0, 1, 2, 3].map(Some)
    );
    assert_eq!(
        build(&tables, &[&[FIRST, FAR]]).model.solid_bodies(),
        [0, 2, 3].map(Some)
    );
}

#[test]
fn the_faces_of_the_parts_that_show_keep_their_names() {
    let tables = two_pairs();
    let at = [12.5, 0.5, 1.0];
    let all = face_at(&build(&tables, &[]).model, at);
    let rest = face_at(&build(&tables, &[&[FIRST, FAR]]).model, at);
    assert_eq!(all.name, rest.name);
}

#[test]
fn a_placed_assembly_with_all_its_parts_hidden_draws_nothing() {
    let built = build(&two_pairs(), &[&[FIRST, NEAR], &[FIRST, FAR]]);
    assert_eq!(cubes(&built.model), [10.0, 12.0]);
    assert!(built.instance_errors.is_empty());
}

#[test]
fn a_path_to_nothing_hides_nothing() {
    let built = build(&two_pairs(), &[&[FIRST, 99], &[99, FAR], &[FIRST, FAR, 5]]);
    assert_eq!(cubes(&built.model), [0.0, 2.0, 10.0, 12.0]);
    assert!(built.model.occurrences.iter().all(|o| o.drawn.is_none()));
}

/// The assembly placing [`two_pairs`] 100 along X.
fn nested() -> (Assembly, Fixed) {
    let (inner, sources) = two_pairs();
    let data = data_id();
    let model = inner.build(None, &sources).model;
    (
        assembly_of(data, &[(OUTER, 100.0, true)]),
        Fixed::of(&[(data, model)]),
    )
}

#[test]
fn a_part_two_assemblies_down_hides_alone_and_an_assembly_between_as_a_whole() {
    let nested = nested();
    let one = build(&nested, &[&[OUTER, SECOND, NEAR]]);
    assert_eq!(cubes(&one.model), [100.0, 102.0, 112.0]);
    let whole = build(&nested, &[&[OUTER, SECOND]]);
    assert_eq!(cubes(&whole.model), [100.0, 102.0]);
    let both = build(&nested, &[&[OUTER, SECOND], &[OUTER, FIRST, FAR]]);
    assert_eq!(cubes(&both.model), [100.0]);
}

#[test]
fn a_joint_on_a_hidden_part_still_holds() {
    let (mut assembly, mut sources) = two_pairs();
    let (cube, cube_data) = (source_cube(), data_id());
    let top = face_at(&pair(), [2.5, 0.5, 1.0]);
    let bottom = face_at(&cube, [0.5, 0.5, 0.0]);
    sources.0.insert(cube_data, Ok(cube));
    assembly.apply(AssemblyTransaction::AddInstance(instance(
        3, cube_data, 50.0, false,
    )));
    let snap = |id, face| {
        let snap = Snap::new(Uuid::from_u128(id), SnapGeometry::FaceCenter(face), None);
        Some(Box::new(snap))
    };
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: Uuid::from_u128(40),
        name: "Joint 1".into(),
        first: snap(3, bottom),
        second: snap(FIRST, top),
        ..Joint::default()
    }));
    let built = build(&(assembly, sources), &[&[FIRST, FAR]]);
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_eq!(cubes(&built.model), [0.0, 2.0, 10.0, 12.0]);
    let joined = built.model.occurrences.last().unwrap();
    assert_near(joined.placement.translation.vector.into(), [2.0, 0.0, 1.0]);
}

#[test]
fn a_copy_of_a_pattern_hides_its_own_parts() {
    let mut tables = two_pairs();
    tables
        .0
        .apply(AssemblyTransaction::AddPattern(InstancePattern {
            id: PATTERN,
            name: "Pattern 1".into(),
            parts: vec![Uuid::from_u128(FIRST)],
            kind: InstancePatternKind::Linear {
                direction: PatternAxis::world(WorldAxis::X),
                count: 2,
                spacing: 100.0,
            },
            skipped: Vec::new(),
            expressions: Default::default(),
        }));
    let copy = copy_id(PATTERN, &CopyKey::Index(1), Uuid::from_u128(FIRST));
    let session = AssemblySession {
        hidden_inside: [vec![copy, Uuid::from_u128(NEAR)]].into(),
        ..AssemblySession::default()
    };
    let built = tables.0.build(Some(&session), &tables.1);
    assert_eq!(cubes(&built.model), [0.0, 2.0, 10.0, 12.0, 102.0]);
}

#[test]
fn a_hidden_part_overlaps_nothing() {
    let data = data_id();
    let overlapping = (
        assembly_of(data, &[(FIRST, 0.0, true), (SECOND, 2.5, true)]),
        Fixed::of(&[(data, pair())]),
    );
    let overlap = |hidden: &[&[u128]]| {
        let built = build(&overlapping, hidden);
        let [a, b] = &built.model.occurrences[..] else {
            panic!("both are placed");
        };
        compare(&a.into(), &b.into())
    };
    assert!(matches!(overlap(&[]), Overlap::Interference { .. }));
    assert!(matches!(overlap(&[&[FIRST, FAR]]), Overlap::Clear(_)));
}

#[test]
fn the_same_hidden_parts_share_one_model_between_builds() {
    let tables = two_pairs();
    let first = build(&tables, &[&[FIRST, FAR]]);
    let again = build(&tables, &[&[FIRST, FAR], &[SECOND, FAR]]);
    let drawn = |built: &BuiltAssembly, at: usize| {
        Arc::clone(built.model.occurrences[at].drawn.as_ref().unwrap())
    };
    assert!(Arc::ptr_eq(&drawn(&first, 0), &drawn(&again, 0)));
    assert!(Arc::ptr_eq(&drawn(&again, 0), &drawn(&again, 1)));
}

#[test]
fn the_model_without_hidden_parts_goes_with_the_last_build_showing_it() {
    let tables = two_pairs();
    let hidden = build(&tables, &[&[SECOND, NEAR]]);
    let drawn = Arc::downgrade(hidden.model.occurrences[1].drawn.as_ref().unwrap());
    let _shown = build(&tables, &[]);
    drop(hidden);
    assert!(drawn.upgrade().is_none());
}

#[test]
fn the_eye_hides_and_shows_again() {
    let far = path(&[FIRST, FAR]);
    let mut session = AssemblySession::default();
    session.apply(SessionChange::ToggleHiddenInside(far.clone()));
    assert_eq!(session.hidden_inside, [far.clone()].into());
    session.apply(SessionChange::ToggleHiddenInside(far));
    assert!(session.hidden_inside.is_empty());
}

#[test]
fn user_data_of_an_older_build_reads_with_nothing_hidden_inside_and_is_written_as_before() {
    let old = serde_json::json!({ "view": null, "sections": [], "hidden": [Uuid::from_u128(7)] });
    let mut user: AssemblyUserData = serde_json::from_value(old.clone()).expect("it reads");
    assert!(user.hidden_inside.is_empty());
    assert_eq!(serde_json::to_value(&user).unwrap(), old);

    user.apply(UserChange::SetHiddenInside(path(&[FIRST, FAR]), true));
    let saved = serde_json::to_value(&user).unwrap();
    let read: AssemblyUserData = serde_json::from_value(saved).expect("it reads");
    assert_eq!(read, user);
    assert_eq!(read.hidden_inside, [path(&[FIRST, FAR])].into());
    user.apply(UserChange::SetHiddenInside(path(&[FIRST, FAR]), false));
    assert_eq!(serde_json::to_value(&user).unwrap(), old);
}
