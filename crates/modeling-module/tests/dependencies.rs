use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::Hole;
use modeling_module::operation::lid::Lid;
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{Plane, Point2D, Sketch, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::topo::name::{
    Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use occara::geom::Point;
use occara::shape::Shape;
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

const OUTLINE: Uuid = Uuid::from_u128(1);
const BODY: Uuid = Uuid::from_u128(2);
const OPENING: Uuid = Uuid::from_u128(3);
const SCREW: Uuid = Uuid::from_u128(4);
const LID: Uuid = Uuid::from_u128(5);

fn upright(sketch: Uuid, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: sketch,
        extent: ExtrudeExtent::Blind { depth: 30.0 },
        picked_mode: Some(mode),
        ..Extrude::default()
    })
}

/// A block of 60 by 40 by 30.
fn block() -> PersistentData {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    let outline = common::rect_sketch(xy, 100, (0.0, 0.0), (60.0, 40.0));
    add(&mut pd, OUTLINE, ModelingOperation::Sketch(outline));
    add(&mut pd, BODY, upright(OUTLINE, ExtrudeMode::Add));
    pd
}

/// The top of `pd`, or its front edge.
fn top(pd: &PersistentData, edge: bool) -> TopoRef {
    let built = pd.build();
    let is = |at: Option<Point>, y: f64| {
        at.is_some_and(|c| (c.y() - y).abs() < 1.0 && (c.z() - 30.0).abs() < 1e-6)
    };
    let found = if edge {
        let mut edges = built.shape.edges();
        let front = edges.find(|e| is(e.centroid(), 0.0));
        front.map(|e| Shape::from_edge(&e))
    } else {
        let mut faces = built.shape.faces();
        let up = faces.find(|f| is(f.centroid(), 20.0));
        up.map(|f| Shape::from_face(&f))
    };
    let found = found.expect("the block has a top");
    built.names.reference(&found, &built.shape).unwrap()
}

fn add_shell(pd: &mut PersistentData) {
    let shell = Shell {
        thickness: -2.0,
        faces: vec![top(pd, false)],
    };
    add(pd, OPENING, ModelingOperation::Shell(shell));
}

fn add_screw(pd: &mut PersistentData) {
    let screw = Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: vec![Point2D::new(4.0, 4.0)],
        extent: ExtrudeExtent::ThroughAll,
        drill: None,
        ..Hole::new(3.0)
    };
    add(pd, SCREW, ModelingOperation::Hole(screw));
}

fn add_lid(pd: &mut PersistentData, rim: TopoRef) {
    let lid = Lid {
        rim: Some(rim),
        ..Lid::default()
    };
    add(pd, LID, ModelingOperation::Lid(lid));
    let errors = pd.build().errors;
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn a_lid_depends_on_the_shell_that_opened_its_rim() {
    // The front edge of the rim runs along no wall the shell made.
    for edge in [false, true] {
        let mut pd = block();
        add_shell(&mut pd);
        let rim = top(&pd, edge);
        add_lid(&mut pd, rim);
        assert_eq!(pd.dependents(&[OPENING]), [LID]);
        assert_eq!(pd.order_blocker(3..4, 2), Some((3, 2)), "lid up");
        assert_eq!(pd.order_blocker(2..3, 4), Some((3, 2)), "shell down");
    }
}

#[test]
fn a_lid_depends_on_the_cut_of_its_opening_and_on_no_screw_hole() {
    let mut pd = block();
    let sketch = Uuid::from_u128(9);
    let xy = SketchPlane::World(Plane::XY);
    let opening = common::rect_sketch(xy, 300, (8.0, 8.0), (52.0, 32.0));
    add(&mut pd, sketch, ModelingOperation::Sketch(opening));
    add(&mut pd, OPENING, upright(sketch, ExtrudeMode::Subtract));
    add_screw(&mut pd);
    let rim = top(&pd, false);
    add_lid(&mut pd, rim);
    assert_eq!(pd.dependents(&[OPENING]), [LID]);
    assert!(pd.dependents(&[SCREW]).is_empty());
    assert_eq!(pd.order_blocker(5..6, 4), None);
    assert_eq!(pd.order_blocker(5..6, 3), Some((5, 3)));
}

/// Adds a cut of a rectangle from `low` to `high` through the body.
fn add_cut(pd: &mut PersistentData, id: Uuid, low: (f64, f64), high: (f64, f64)) {
    let sketch = Uuid::from_u128(id.as_u128() + 100);
    let drawn = common::rect_sketch(
        SketchPlane::World(Plane::XY),
        id.as_u128() * 1000,
        low,
        high,
    );
    add(pd, sketch, ModelingOperation::Sketch(drawn));
    add(pd, id, upright(sketch, ExtrudeMode::Subtract));
}

/// The block with an opening of 44 by 24 drawn in its sketch.
fn drawn_ring() -> PersistentData {
    let mut pd = PersistentData::default();
    let xy = || SketchPlane::World(Plane::XY);
    let mut outline = common::rect_sketch(xy(), 100, (0.0, 0.0), (60.0, 40.0));
    let opening = common::rect_sketch(xy(), 200, (8.0, 8.0), (52.0, 32.0));
    outline.points.extend(opening.points);
    outline.entities.extend(opening.entities);
    let on_rim = Point2D::new(2.0, 2.0);
    let profile = build_profile(OUTLINE, &outline);
    let region = profile
        .region_containing(on_rim)
        .expect("the ring is closed");
    let region = RegionRef::new(region.key.clone(), on_rim);
    add(&mut pd, OUTLINE, ModelingOperation::Sketch(outline));
    let raised = ModelingOperation::Extrude(Extrude {
        sketch_id: OUTLINE,
        extent: ExtrudeExtent::Blind { depth: 30.0 },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::Regions(vec![region]),
        ..Extrude::default()
    });
    add(&mut pd, BODY, raised);
    let volume = pd.build().shape.volume();
    assert!((volume - (60.0 * 40.0 - 44.0 * 24.0) * 30.0).abs() < 1e-6);
    pd
}

#[test]
fn a_lid_on_a_body_drawn_with_its_opening_depends_on_no_cut_beside_the_rim() {
    let ring = drawn_ring();
    let mut screwed = ring.clone();
    add_screw(&mut screwed);
    let mut cut = ring.clone();
    add_cut(&mut cut, SCREW, (3.0, 3.0), (5.0, 5.0));
    let mut notched = ring;
    add_cut(&mut notched, SCREW, (20.0, -1.0), (30.0, 4.0));
    for mut pd in [screwed, cut, notched] {
        let rim = top(&pd, false);
        add_lid(&mut pd, rim);
        let (lid, screw) = (pd.steps().len() - 1, pd.steps().len() - 2);
        assert!(pd.dependents(&[SCREW]).is_empty());
        assert_eq!(pd.order_blocker(lid..lid + 1, screw), None);
    }
}

#[test]
fn a_lid_depends_on_the_hole_that_opened_its_rim_and_on_no_notch() {
    let mut pd = block();
    add_cut(&mut pd, SCREW, (20.0, -1.0), (30.0, 4.0));
    let bore = Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: vec![Point2D::new(30.0, 20.0)],
        extent: ExtrudeExtent::ThroughAll,
        drill: None,
        ..Hole::new(24.0)
    };
    add(&mut pd, OPENING, ModelingOperation::Hole(bore));
    let rim = top(&pd, false);
    add_lid(&mut pd, rim);
    assert!(pd.dependents(&[SCREW]).is_empty());
    assert_eq!(pd.dependents(&[OPENING]), [LID]);
}

#[test]
fn a_cut_needs_its_import_unless_another_body_stays() {
    let (files, mut pd) = common::plates::imported(&common::plates::block([0.0; 3], [3.0; 3]));
    let import = pd.steps()[0].id;
    assert_eq!(pd.steps()[0].operation.mode(), None, "it offers no choice");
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
