use modeling_module::operation::extrude::{Extrude, ExtrudeMode};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::Hole;
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{
    Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use uuid::Uuid;

mod common;

fn add(pd: &mut PersistentData, id: Uuid, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id,
        before: None,
        name: String::new(),
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
}

#[test]
fn dependents_follow_references_through_later_steps() {
    let (sketch, other, extrude, fillet) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(Sketch::default()),
    );
    add(&mut pd, other, ModelingOperation::Sketch(Sketch::default()));
    add(
        &mut pd,
        extrude,
        ModelingOperation::Extrude(Extrude {
            sketch_id: sketch,
            ..Extrude::default()
        }),
    );
    let edge = TopoRef {
        name: TopoName {
            step: extrude,
            kind: SubshapeKind::Edge,
            tag: NameTag::EdgeBetween { index: 0 },
            parents: vec![],
        },
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [0.0; 3],
            size: 1.0,
            geometry: GeometryKey::Unknown,
        },
        adjacency: vec![],
    };
    add(
        &mut pd,
        fillet,
        ModelingOperation::Fillet(Fillet {
            target: FilletTarget::Edges(vec![edge]),
            ..Fillet::default()
        }),
    );

    assert_eq!(pd.dependents(&[sketch]), vec![extrude, fillet]);
    assert!(pd.dependents(&[other]).is_empty());
}

#[test]
fn features_acting_on_the_body_depend_on_the_step_that_created_it() {
    let (sketch, base, joined, cut, fillet) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(Sketch::default()),
    );
    let extrude = |mode| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: sketch,
            picked_mode: Some(mode),
            ..Extrude::default()
        })
    };
    add(&mut pd, base, extrude(ExtrudeMode::Add));
    add(&mut pd, joined, extrude(ExtrudeMode::Add));
    add(&mut pd, cut, extrude(ExtrudeMode::Subtract));
    add(
        &mut pd,
        fillet,
        ModelingOperation::Fillet(Fillet {
            target: FilletTarget::WholeBody,
            ..Fillet::default()
        }),
    );

    assert_eq!(pd.dependents(&[base]), vec![cut, fillet]);
    assert!(pd.dependents(&[joined]).is_empty());
    assert_eq!(
        pd.dependents(&[base, cut]),
        vec![fillet],
        "the steps asked about are not their own dependents"
    );
    assert!(pd.dependents(&[joined, fillet, cut]).is_empty());
}

fn extrude(sketch_id: Uuid, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id,
        picked_mode: Some(mode),
        ..Extrude::default()
    })
}

#[test]
fn a_feature_after_a_second_body_can_move_above_it() {
    let (sketch, hole) = (Uuid::new_v4(), Uuid::new_v4());
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(Sketch::default()),
    );
    add(&mut pd, Uuid::new_v4(), extrude(sketch, ExtrudeMode::Add));
    add(
        &mut pd,
        Uuid::new_v4(),
        extrude(sketch, ExtrudeMode::NewBody),
    );
    add(&mut pd, hole, ModelingOperation::Hole(Hole::default()));

    assert_eq!(pd.order_blocker(3..4, 2), None);
}

#[test]
fn a_pattern_of_added_material_counts_as_another_body() {
    let ids: [Uuid; 4] = std::array::from_fn(|_| Uuid::new_v4());
    let [sketch, base, pattern, hole] = ids;
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(Sketch::default()),
    );
    add(&mut pd, base, extrude(sketch, ExtrudeMode::Add));
    add(
        &mut pd,
        pattern,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![base]),
            direction: Axis::world(WorldAxis::X),
            count: 2,
            spacing: 2.0,
            second: None,
        }),
    );
    add(&mut pd, hole, ModelingOperation::Hole(Hole::default()));

    assert_eq!(
        pd.dependents(&[base]),
        vec![pattern, hole],
        "the pattern goes with its base, so the Hole has no body left"
    );
    assert!(pd.dependents(&[pattern]).is_empty());
}

#[test]
fn a_step_acting_on_the_body_needs_only_one_of_several_bodies() {
    let ids: [Uuid; 4] = std::array::from_fn(|_| Uuid::new_v4());
    let [sketch, first, second, cut] = ids;
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(Sketch::default()),
    );
    add(&mut pd, first, extrude(sketch, ExtrudeMode::NewBody));
    add(&mut pd, second, extrude(sketch, ExtrudeMode::NewBody));
    add(&mut pd, cut, extrude(sketch, ExtrudeMode::Subtract));

    assert_eq!(pd.dependents(&[first, second]), vec![cut]);
    assert!(pd.dependents(&[first]).is_empty());
    assert!(pd.dependents(&[second]).is_empty());
}

#[test]
fn a_step_acting_on_the_body_stays_after_the_first_of_several_bodies() {
    let ids: [Uuid; 4] = std::array::from_fn(|_| Uuid::new_v4());
    let [sketch, first, second, hole] = ids;
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(Sketch::default()),
    );
    add(&mut pd, first, extrude(sketch, ExtrudeMode::NewBody));
    add(&mut pd, second, extrude(sketch, ExtrudeMode::NewBody));
    add(&mut pd, hole, ModelingOperation::Hole(Hole::default()));

    assert_eq!(pd.order_blocker(3..4, 1), Some((3, 2)));
    assert_eq!(pd.order_blocker(3..4, 2), None);
    assert_eq!(pd.order_blocker(1..2, 4), None, "the other body stays");
    assert_eq!(pd.order_blocker(1..3, 4), Some((3, 2)), "none stays");
}

#[test]
fn neighbor_names_of_a_pick_are_no_dependency() {
    let (sketch, other, extrude, fillet) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(Sketch::default()),
    );
    add(&mut pd, other, ModelingOperation::Sketch(Sketch::default()));
    add(
        &mut pd,
        extrude,
        ModelingOperation::Extrude(Extrude {
            sketch_id: sketch,
            ..Extrude::default()
        }),
    );
    let name = |step| TopoName {
        step,
        kind: SubshapeKind::Edge,
        tag: NameTag::EdgeBetween { index: 0 },
        parents: vec![],
    };
    let edge = TopoRef {
        name: name(extrude),
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [0.0; 3],
            size: 1.0,
            geometry: GeometryKey::Unknown,
        },
        adjacency: vec![name(other)],
    };
    add(
        &mut pd,
        fillet,
        ModelingOperation::Fillet(Fillet {
            target: FilletTarget::Edges(vec![edge]),
            ..Fillet::default()
        }),
    );
    assert!(pd.dependents(&[other]).is_empty());
}

#[test]
fn several_steps_move_no_further_than_each_of_them() {
    let (sketch, base, other, hole) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut pd = PersistentData::default();
    let empty = || ModelingOperation::Sketch(Sketch::default());
    add(&mut pd, sketch, empty());
    add(&mut pd, other, empty());
    add(&mut pd, base, extrude(sketch, ExtrudeMode::Add));
    add(&mut pd, hole, ModelingOperation::Hole(Hole::default()));

    assert_eq!(pd.order_blocker(1..3, 0), Some((2, 0)));
    assert_eq!(pd.order_blocker(0..2, 3), Some((2, 0)));
    assert_eq!(pd.order_blocker(1..2, 4), None);
    assert_eq!(
        pd.order_blocker(0..3, 3),
        None,
        "what uses a step beside it moves along"
    );
    assert_eq!(pd.order_blocker(1..3, 4), Some((3, 2)));
}

#[test]
fn a_cut_needs_its_import_unless_another_body_stays() {
    let (files, mut pd) = common::plates::imported(&common::plates::block([0.0; 3], [3.0; 3]));
    let import = pd.steps()[0].id;
    let [sketch, other, cut] = [2, 3, 4].map(Uuid::from_u128);
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(common::square_sketch(0.5, 100)),
    );
    let mut alone = pd.clone();
    add(&mut alone, cut, extrude(sketch, ExtrudeMode::Subtract));
    let built = alone.build_with(&files);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((built.shape.volume() - 26.0).abs() < 1e-6);
    assert_eq!(alone.dependents(&[import]), [cut]);
    assert_eq!(alone.order_blocker(0..1, 3), Some((2, 0)));
    assert_eq!(alone.order_blocker(0..1, 2), None);

    let mut joined = pd.clone();
    add(&mut joined, other, extrude(sketch, ExtrudeMode::Add));
    add(&mut joined, cut, extrude(sketch, ExtrudeMode::Subtract));
    assert_eq!(joined.dependents(&[import]), [cut]);

    add(&mut pd, other, extrude(sketch, ExtrudeMode::NewBody));
    add(&mut pd, cut, extrude(sketch, ExtrudeMode::Subtract));
    assert!(pd.dependents(&[import]).is_empty());
    assert_eq!(pd.dependents(&[import, other]), [cut]);
    assert_eq!(pd.order_blocker(0..1, 4), None);
}
