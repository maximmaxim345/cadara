//! Flexible instances of an assembly, which build it with joint values of their own.

use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use assembly_module::flexible::Flexible;
use assembly_module::joint::{Joint, JointChange, JointKind, JointLimits, Limits, Snap};
use assembly_module::number::Number;
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use model_cache::ModelCache;
use modeling_module::expression::{Expression, Units};
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use modeling_module::topo::name::TopoRef;
use modeling_module::ModelingModule;
use occara::shape::Shape;
use project::DataId;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::Fixture;

const POST: u128 = 1;
const LEAF: u128 = 2;
const HINGE: Uuid = Uuid::from_u128(10);

/// A door assembly: a unit cube from the origin, grounded, and a leaf hinged on its Z axis whose
/// unit cube starts 1 mm off the axis along X.
fn door(f: &mut Fixture) -> DataId {
    let leaf = f.part(1.0).1;
    door_of(f, leaf)
}

fn door_of(f: &mut Fixture, leaf: DataId) -> DataId {
    let post = f.part(0.0).1;
    let door = f.assembly();
    f.place(door, POST, post, 0.0);
    f.place(door, LEAF, leaf, 0.0);
    let origin = |instance| {
        let axis = SnapGeometry::Origin { axis: WorldAxis::Z };
        Some(Box::new(Snap::new(Uuid::from_u128(instance), axis, None)))
    };
    let hinge = Joint {
        id: HINGE,
        kind: JointKind::Revolute,
        first: origin(LEAF),
        second: origin(POST),
        flip: true,
        together: true,
        ..Joint::default()
    };
    f.change(door, AssemblyTransaction::AddJoint(hinge));
    door
}

fn at(path: &[u128], angle_deg: f64) -> Flexible {
    let path: Vec<Uuid> = path.iter().copied().map(Uuid::from_u128).collect();
    let mut flexible = Flexible::default();
    flexible.set(&path, HINGE, Number::Angle, Some(angle_deg));
    flexible
}

fn flex(f: &mut Fixture, assembly: DataId, instance: u128, flexible: Option<Flexible>) {
    let mut changes = vec![InstanceChange::SetFlexible(false)];
    if let Some(flexible) = flexible {
        changes.push(InstanceChange::SetFlexible(true));
        changes.extend(Flexible::default().changes_to(&flexible));
    }
    for change in changes {
        let id = Uuid::from_u128(instance);
        f.change(assembly, AssemblyTransaction::EditInstance { id, change });
    }
}

fn edit_hinge(f: &mut Fixture, door: DataId, change: JointChange) {
    f.change(door, AssemblyTransaction::EditJoint { id: HINGE, change });
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

/// The angle at which the leaf of a built door stands.
fn angle(door: &BuiltModel) -> f64 {
    let leaf = (door.occurrences.iter())
        .find(|o| o.id == Uuid::from_u128(LEAF))
        .unwrap();
    let x = leaf.placement * nalgebra::Vector3::x();
    x.y.atan2(x.x).to_degrees()
}

/// The door each instance of `assembly` places, in instance order.
fn doors(cache: &ModelCache, f: &Fixture, assembly: DataId) -> Vec<Arc<BuiltModel>> {
    let built = cache.built(&f.view(), assembly).unwrap();
    (built.occurrences.iter())
        .map(|o| Arc::clone(&o.source))
        .collect()
}

fn angles(cache: &ModelCache, f: &Fixture, assembly: DataId) -> Vec<f64> {
    (doors(cache, f, assembly).iter())
        .map(|door| (angle(door) * 1e6).round() / 1e6)
        .collect()
}

#[test]
fn two_doors_of_one_document_stand_at_their_own_angles() {
    let mut f = Fixture::new();
    let door = door(&mut f);
    let cabinet = f.assembly();
    for (id, x) in [(1, 0.0), (2, 10.0), (3, 20.0)] {
        f.place(cabinet, id, door, x);
    }
    let cache = ModelCache::new(modules::kinds());
    flex(&mut f, cabinet, 1, Some(at(&[], 90.0)));
    flex(&mut f, cabinet, 2, Some(at(&[], 30.0)));

    assert_eq!(angles(&cache, &f, cabinet), [90.0, 30.0, 0.0]);
    let own = cache.built(&f.view(), door).unwrap();
    assert!(angle(&own).abs() < 1e-9, "the document keeps its angle");
    assert!(Arc::ptr_eq(&doors(&cache, &f, cabinet)[2], &own));

    // The open leaf reaches along Y, where the shut one stays within 1 mm.
    let (_, max) = (cache.built(&f.view(), cabinet).unwrap())
        .shape
        .bounding_box()
        .unwrap();
    assert!((max[1] - 2.0).abs() < 1e-3, "{max:?}");

    flex(&mut f, cabinet, 1, None);
    assert_eq!(angles(&cache, &f, cabinet), [0.0, 30.0, 0.0]);
}

#[test]
fn doors_that_stand_alike_share_a_build() {
    let mut f = Fixture::new();
    let door = door(&mut f);
    let cabinet = f.assembly();
    for id in 1..=5 {
        f.place(cabinet, id, door, 0.0);
    }
    flex(&mut f, cabinet, 1, Some(at(&[], 90.0)));
    flex(&mut f, cabinet, 2, Some(at(&[], 90.0)));
    flex(&mut f, cabinet, 3, Some(Flexible::default()));
    // The angle the document has, and a joint that is gone.
    flex(&mut f, cabinet, 4, Some(at(&[], 0.0)));
    let mut gone = Flexible::default();
    gone.set(&[], Uuid::from_u128(99), Number::Angle, Some(45.0));
    flex(&mut f, cabinet, 5, Some(gone));

    let cache = ModelCache::new(modules::kinds());
    let doors = doors(&cache, &f, cabinet);
    let own = cache.built(&f.view(), door).unwrap();
    assert!(Arc::ptr_eq(&doors[0], &doors[1]));
    for alike in &doors[2..] {
        assert!(Arc::ptr_eq(alike, &own));
    }
}

#[test]
fn turning_a_door_keeps_only_the_doors_used_last() {
    let mut f = Fixture::new();
    let door = door(&mut f);
    let cabinet = f.assembly();
    f.place(cabinet, 1, door, 0.0);
    f.place(cabinet, 2, door, 10.0);
    let cache = ModelCache::new(modules::kinds());
    let mut turned = Vec::new();
    for angle in 1..=60_u8 {
        flex(&mut f, cabinet, 1, Some(at(&[], f64::from(angle))));
        turned.push(Arc::downgrade(&doors(&cache, &f, cabinet)[0]));
        // As the app does after each change.
        cache.retain(&f.view());
    }
    let kept = turned.iter().filter(|door| door.upgrade().is_some());
    assert!(kept.count() <= 12, "each of them holds a whole door");
}

#[test]
fn a_value_stays_within_the_limits_of_the_document_and_wins_over_its_expression() {
    let mut f = Fixture::new();
    let door = door(&mut f);
    let cabinet = f.assembly();
    f.place(cabinet, 1, door, 0.0);
    f.place(cabinet, 2, door, 0.0);
    flex(&mut f, cabinet, 1, Some(at(&[], 90.0)));
    let cache = ModelCache::new(modules::kinds());

    let ajar = Expression::new("5 * 4", Units::default());
    edit_hinge(
        &mut f,
        door,
        JointChange::SetExpression(Number::Angle, Some(ajar)),
    );
    assert_eq!(angles(&cache, &f, cabinet), [90.0, 20.0]);

    let angle = Limits {
        min: None,
        max: Some(70.0),
    };
    let limits = JointLimits {
        angle,
        ..JointLimits::default()
    };
    edit_hinge(&mut f, door, JointChange::SetLimits(limits));
    assert_eq!(angles(&cache, &f, cabinet), [70.0, 20.0]);

    // The stored value waits while the joint can't turn.
    edit_hinge(&mut f, door, JointChange::SetLimits(JointLimits::default()));
    edit_hinge(&mut f, door, JointChange::SetKind(JointKind::Rigid));
    assert_eq!(angles(&cache, &f, cabinet), [20.0, 20.0]);
    edit_hinge(&mut f, door, JointChange::SetKind(JointKind::Revolute));
    assert_eq!(angles(&cache, &f, cabinet), [90.0, 20.0]);
}

#[test]
fn a_door_farther_down_opens_unless_an_instance_on_the_way_is_rigid() {
    let mut f = Fixture::new();
    let door = door(&mut f);
    let (cabinet, kitchen) = (f.assembly(), f.assembly());
    f.place(cabinet, 7, door, 0.0);
    f.place(kitchen, 1, cabinet, 0.0);
    f.place(kitchen, 2, cabinet, 10.0);
    flex(&mut f, kitchen, 1, Some(at(&[7], 90.0)));
    let cache = ModelCache::new(modules::kinds());
    let open = |f: &Fixture| -> Vec<f64> {
        (doors(&cache, f, kitchen).iter())
            .map(|cabinet| angle(&cabinet.occurrences[0].source).round())
            .collect()
    };
    assert_eq!(open(&f), [0.0, 0.0], "the cabinet places a rigid door");

    flex(&mut f, cabinet, 7, Some(at(&[], 30.0)));
    assert_eq!(open(&f), [90.0, 30.0]);
    flex(&mut f, kitchen, 1, Some(Flexible::default()));
    assert_eq!(open(&f), [30.0, 30.0]);
}

#[test]
fn a_flexible_door_keeps_its_angle_while_its_leaf_is_edited_in_place() {
    let mut f = Fixture::new();
    let leaf = f.part(1.0).1;
    let door = door_of(&mut f, leaf);
    let cabinet = f.assembly();
    f.place(cabinet, 1, door, 0.0);
    f.place(cabinet, 2, door, 10.0);
    flex(&mut f, cabinet, 1, Some(at(&[], 90.0)));
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let way = [1, LEAF].map(Uuid::from_u128);
    let hosting = |f: &Fixture| {
        let (tracked, _) = project::TrackedProjectView::new(f.view());
        let (shown, _) = (cache.hosting_tracked(&tracked, cabinet, &way, leaf)).unwrap();
        let doors = &shown.model().occurrences;
        let height = |door: &BuiltModel| {
            let (min, max) = door.occurrences[1].source.shape.bounding_box().unwrap();
            (max[2] - min[2]).round()
        };
        let doors = doors.iter();
        doors
            .map(|door| (angle(&door.source).round(), height(&door.source)))
            .collect::<Vec<_>>()
    };
    assert_eq!(hosting(&f), [(90.0, 1.0), (0.0, 1.0)]);
    f.open_depth_draft(leaf, Uuid::from_u128(2), 3.0);
    assert_eq!(hosting(&f), [(90.0, 3.0), (0.0, 3.0)]);

    let placement = cache.hosted_placement(cabinet, &way, leaf).unwrap();
    let x = placement * nalgebra::Vector3::x();
    assert!((x.y - 1.0).abs() < 1e-9, "the leaf stands open: {x:?}");
}

#[test]
fn a_flexible_instance_hands_out_the_joints_it_places() {
    let mut f = Fixture::new();
    let door = door(&mut f);
    let cabinet = f.assembly();
    f.place(cabinet, 1, door, 0.0);
    f.place(cabinet, 2, door, 10.0);
    flex(&mut f, cabinet, 1, Some(at(&[], 90.0)));
    let cache = ModelCache::new(modules::kinds());
    let built = (cache.shown(&f.view(), cabinet).unwrap())
        .output::<assembly_module::build::BuiltAssembly>()
        .unwrap();
    let inside = built.inside(Uuid::from_u128(1)).unwrap();
    let stands = inside.stands(HINGE).unwrap().angle_deg;
    assert!((stands - 90.0).abs() < 1e-9);
    assert!(Arc::ptr_eq(
        &inside.model,
        &built.model.occurrences[0].source
    ));
    assert!(built.inside(Uuid::from_u128(2)).is_none(), "it is rigid");
}

/// The face centered at `at` of a `cabinet` with one door as a pick on the cabinet stores it, made
/// by a step that is gone, so only the position tells which face it was.
fn lost_face(cabinet: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let mut face = (cabinet.shape.faces())
        .map(|face| (cabinet.names).reference(&Shape::from_face(&face), &cabinet.shape))
        .map(Option::unwrap)
        .find(|r| near(r.fingerprint.centroid, at))
        .unwrap();
    face.name.parents[0].parents[0].step = Uuid::from_u128(99);
    face.adjacency.clear();
    face
}

#[test]
fn a_snap_found_by_its_position_is_found_on_an_open_door() {
    let mut f = Fixture::new();
    let leaf = f.document::<ModelingModule>().1;
    f.bar(leaf, [1.0, 4.0], 1, ExtrudeMode::Add);
    f.bar(leaf, [2.0, 3.0], 3, ExtrudeMode::Subtract);
    let door = door_of(&mut f, leaf);
    let (cabinet, kitchen) = (f.assembly(), f.assembly());
    f.place(cabinet, 7, door, 0.0);
    f.place(kitchen, 1, cabinet, 0.0);
    let cache = ModelCache::new(modules::kinds());

    let far = lost_face(&cache.built(&f.view(), cabinet).unwrap(), [3.5, 0.5, 1.0]);
    let snap = Snap::new(Uuid::from_u128(1), SnapGeometry::FaceCenter(far), None);
    let lies = |f: &Fixture| {
        let frame = snap.frame(&cache.built(&f.view(), kitchen).unwrap());
        <[f64; 3]>::from(frame.unwrap().translation.vector)
    };
    assert!(near(lies(&f), [3.5, 0.5, 1.0]), "{:?}", lies(&f));

    flex(&mut f, cabinet, 7, Some(Flexible::default()));
    flex(&mut f, kitchen, 1, Some(at(&[7], 90.0)));
    assert!(near(lies(&f), [-0.5, 3.5, 1.0]), "{:?}", lies(&f));
}

#[test]
fn a_pattern_copies_an_open_door_along_a_face_of_its_leaf() {
    let mut f = Fixture::new();
    let leaf = f.document::<ModelingModule>().1;
    f.bar(leaf, [1.0, 4.0], 1, ExtrudeMode::Add);
    f.bar(leaf, [2.0, 3.0], 3, ExtrudeMode::Subtract);
    let door = door_of(&mut f, leaf);
    let (cabinet, kitchen) = (f.assembly(), f.assembly());
    f.place(cabinet, 7, door, 0.0);
    f.place(kitchen, 1, cabinet, 0.0);
    let cache = ModelCache::new(modules::kinds());
    let end = lost_face(&cache.built(&f.view(), cabinet).unwrap(), [4.0, 0.5, 0.5]);
    let one = Uuid::from_u128(1);
    let row = InstancePattern {
        id: Uuid::from_u128(20),
        name: "Pattern 1".into(),
        parts: vec![one],
        kind: InstancePatternKind::Linear {
            direction: PatternAxis {
                on: Some(one),
                reference: AxisRef::Face(Box::new(end)),
                flip: false,
            },
            count: 2,
            spacing: 5.0,
        },
        skipped: Vec::new(),
        expressions: assembly_module::number::Expressions::default(),
    };
    let row = AssemblyTransaction::AddPattern(row);
    f.change(kitchen, row);
    let moved = |f: &Fixture| {
        let built = cache.built(&f.view(), kitchen).unwrap();
        let [first, copy] = &built.occurrences[..] else {
            panic!("one cabinet and its copy");
        };
        assert!(Arc::ptr_eq(&first.source, &copy.source));
        assert_eq!(first.document.is_some(), copy.document.is_some());
        <[f64; 3]>::from(copy.placement.translation.vector)
    };
    assert!(near(moved(&f), [5.0, 0.0, 0.0]), "{:?}", moved(&f));

    flex(&mut f, cabinet, 7, Some(Flexible::default()));
    flex(&mut f, kitchen, 1, Some(at(&[7], 90.0)));
    assert!(near(moved(&f), [0.0, 5.0, 0.0]), "{:?}", moved(&f));
}
