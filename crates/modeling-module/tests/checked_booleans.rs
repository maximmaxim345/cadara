//! What the checks of a boolean's body refuse, and what they leave as it was.

use modeling_module::internal::takes_merged;
use modeling_module::operation::combine::{Combine, CombineMode};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::session_data::{Draft, DraftOrigin, Rollback, SessionData};
use modeling_module::topo::name::{CapSide, NameTag};
use occara::geom::{Point, Vector};
use occara::shape::{Compound, Edge, Shape, Wire};
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

fn saved(json: &str) -> PersistentData {
    serde_json::from_str(json).unwrap()
}

/// Two cylinders that cross each other, and a chamfer on the edge where they do.
fn crossing_cylinders() -> PersistentData {
    saved(include_str!("data/crossing-cylinders.json"))
}

fn assert_sound(built: &BuiltModel, volume: f64) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!(built.shape.meshes_whole(0.01));
    let found = built.shape.volume();
    assert!((found - volume).abs() < 1e-3, "{found} not {volume}");
}

/// The kernel's checks refuse this body with its faces merged and pass it unmerged, but the merged one
/// holds the same volume and draws whole.
#[test]
fn a_merged_body_only_the_kernels_checks_refuse_keeps_its_faces_and_names() {
    let built = crossing_cylinders().build_until(Rollback::After(Uuid::from_u128(4)));
    assert!(!built.shape.is_valid(), "the kernel's checks pass it");
    let mut faces: Vec<(u128, &str)> = built
        .shape
        .faces()
        .map(|face| {
            let name = built.names.name_of(&Shape::from_face(&face)).unwrap();
            let face = match &name.tag {
                NameTag::ExtrudeSide { .. } => "side",
                NameTag::ExtrudeCap { side, .. } if *side == CapSide::Start => "start",
                NameTag::ExtrudeCap { .. } => "end",
                other => panic!("{other:?}"),
            };
            (name.step.as_u128(), face)
        })
        .collect();
    faces.sort_unstable();
    let of = |step| [(step, "end"), (step, "side"), (step, "start")];
    assert_eq!(faces, [of(2), of(4)].concat());
}

/// The kernel crashed on this chamfer once the body before it lost its merged faces.
#[test]
fn a_chamfer_saved_on_such_a_body_builds() {
    assert_sound(&crossing_cylinders().build(), 399.552_450_829);
}

/// A circle at `x`, `y` on `plane` as step `id`, and `operation` of it as the step after it.
fn circle_step(
    pd: &mut PersistentData,
    id: u128,
    plane: SketchPlane,
    circles: &[(f64, f64, f64)],
    operation: ModelingOperation,
) {
    let mut sketch = Sketch {
        plane,
        ..Sketch::default()
    };
    for ((x, y, radius), i) in circles.iter().zip(0..) {
        let center = Uuid::from_u128(id * 100 + i);
        let pos = Point2D::new(*x, *y);
        sketch
            .points
            .push((center, SketchPoint { pos, fixed: false }));
        let circle = SketchEntity::Circle {
            center,
            radius: *radius,
        };
        sketch
            .entities
            .push((Uuid::from_u128(id * 100 + 50 + i), circle));
    }
    add(pd, id, ModelingOperation::Sketch(sketch));
    add(pd, id + 1, operation);
}

/// Sketch `sketch` extruded `depth` in all to both sides as a body of its own.
fn symmetric(sketch: u128, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Symmetric { depth },
        picked_mode: Some(ExtrudeMode::NewBody),
        ..Extrude::default()
    })
}

/// Turns copies of step 2 around `axis`, spread over `angle`.
fn turned_copies(axis: WorldAxis, count: u32, angle: f64) -> ModelingOperation {
    ModelingOperation::Pattern(Pattern::Circular {
        source: PatternSource::Features(vec![Uuid::from_u128(2)]),
        axis: Axis::world(axis),
        count,
        angle,
    })
}

fn errors(built: &BuiltModel) -> Vec<String> {
    built.errors.iter().map(|e| e.error.to_string()).collect()
}

/// The kernel left out 46 mm3 of these three cylinders, whose axes cross 0.01 um off the pattern's.
#[test]
fn copies_of_a_cylinder_turned_through_it_keep_their_whole_volume() {
    let mut pd = PersistentData::default();
    let plane = SketchPlane::World(Plane::YZ);
    circle_step(
        &mut pd,
        1,
        plane,
        &[(1e-5, 0.0, 4.5)],
        symmetric(1, 7.500_01),
    );
    add(&mut pd, 3, turned_copies(WorldAxis::Z, 3, 1.0));
    // Points thrown at the three cylinders give 615.40 mm3 with a deviation of 0.44.
    assert_sound(&pd.build(), 615.611_53);
}

/// Merging the faces breaks this body, so it keeps the faces the kernel's boolean gave it.
#[test]
fn a_body_the_merge_breaks_keeps_its_faces_unmerged() {
    let mut pd = PersistentData::default();
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: -2.0,
    };
    let circle = (1.5, 1.4999, 3.000_000_1);
    circle_step(&mut pd, 1, plane, &[circle], symmetric(1, 8.9999));
    add(&mut pd, 3, turned_copies(WorldAxis::X, 4, TAU));
    assert_sound(&pd.build(), 644.419_84);
}

/// The kernel gives two rings that touch along a circle without one's wall.
#[test]
fn a_revolve_of_two_touching_circles_draws_whole_or_fails() {
    let mut pd = PersistentData::default();
    let revolve = ModelingOperation::Revolve(Revolve {
        sketch_id: Uuid::from_u128(1),
        axis: Some(Axis::world(WorldAxis::Z)),
        angle: 1.0,
        mode: ExtrudeMode::Add,
        regions: RegionSelection::All,
        extent: RevolveExtent::OneSide,
        owns_faces: false,
    });
    let circles = [(4.0, -1.0, 1.5), (7.5, -1.0, 2.0)];
    circle_step(&mut pd, 1, SketchPlane::World(Plane::XZ), &circles, revolve);
    let built = pd.build();
    if errors(&built).is_empty() {
        assert_sound(&built, PI * (1.5 * 1.5 * 4.0 + 2.0 * 2.0 * 7.5));
    } else {
        let refused = "The revolve could not be combined with the body. Try a slightly different size or position.";
        assert_eq!(errors(&built), [refused]);
        assert_eq!(built.shape.solids().len(), 0);
    }
}

/// The kernel turned the cylinder inside out where the block's side touches its wall.
#[test]
fn a_combine_of_a_block_touching_a_cylinder_joins_both_or_fails() {
    let mut pd = PersistentData::default();
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::YZ)),
        distance: -2.9999,
    };
    let block = rect_sketch(
        plane,
        100,
        (-3.999_999_999, -3.999_999),
        (-2.499_989_999, 1.000_001),
    );
    add(&mut pd, 1, ModelingOperation::Sketch(block));
    add(&mut pd, 2, symmetric(1, 3.0));
    let circle = [(1e-7, 1e-7, 2.499_99)];
    let plane = SketchPlane::World(Plane::YZ);
    circle_step(&mut pd, 3, plane, &circle, symmetric(3, 8.4999));
    let apart = pd.build();
    let [target, tool] = &apart.bodies[..] else {
        panic!("{} bodies", apart.bodies.len());
    };
    let combine = Combine {
        target: Some(target.id.clone()),
        tools: vec![tool.id.clone()],
        mode: CombineMode::Join,
        keep_tools: false,
        gap: 0.0,
    };
    add(&mut pd, 5, ModelingOperation::Combine(combine));
    let built = pd.build();
    if !errors(&built).is_empty() {
        let refused =
            "The bodies could not be combined. Try a slightly different size or position.";
        assert_eq!(errors(&built), [refused]);
    }
    assert!(built.shape.meshes_whole(0.01));
    let (found, volume) = (built.shape.volume(), apart.shape.volume());
    assert!((found - volume).abs() < 1e-3, "{found} not {volume}");
}

/// This cylinder touches the wall of the tube along a line at its top, where the kernel can't always join it.
#[test]
fn the_preview_of_an_add_that_fails_shows_nothing_added() {
    let mut pd = PersistentData::default();
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XZ)),
        distance: 2.0,
    };
    let tube = [(-1.0, 2.0, 2.0), (-1.0, 2.0, 1.5)];
    circle_step(&mut pd, 1, plane, &tube, symmetric(1, 5.0));
    let add_cylinder = |depth| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(3),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(ExtrudeMode::Add),
            ..Extrude::default()
        })
    };
    let mut both = pd.clone();
    let plane = SketchPlane::World(Plane::XY);
    circle_step(&mut both, 3, plane, &[(0.0, 0.0, 2.5)], add_cylinder(-7.0));
    let [.., sketch, extrude] = both.steps() else {
        panic!("four steps");
    };
    add(&mut pd, 3, sketch.operation.clone());
    let mut step = extrude.clone();
    let body = pd.build().shape.volume();
    let mut previewed = |depth| {
        step.operation = add_cylinder(depth);
        let session = SessionData {
            draft: Some(Draft {
                item: step.clone(),
                origin: DraftOrigin::New(None),
                preview: true,
                history: vec![],
                redo: vec![],
            }),
            ..SessionData::default()
        };
        let built = pd.build_session(&session);
        let added = built
            .preview
            .as_ref()
            .expect("the draft is previewed")
            .added
            .len();
        assert!((built.shape.volume() - body).abs() < 1e-6);
        (errors(&built).len(), added)
    };
    let touching = previewed(-7.0);
    assert!([(1, 0), (0, 1)].contains(&touching), "{touching:?}");
    // Extruded the other way it crosses the tube.
    assert_eq!(previewed(5.0), (0, 1));
}

/// The kernel's checks refuse this block with its faces merged. The tolerances that merge raised once stayed
/// on the block's edges, and the cut after it removed nothing.
#[test]
fn a_refused_merge_leaves_no_tolerances_for_the_next_cut() {
    let mut pd = PersistentData::default();
    let block = rect_sketch(SketchPlane::World(Plane::XZ), 100, (1.0, -0.5), (3.0, 5.5));
    add(&mut pd, 1, ModelingOperation::Sketch(block));
    add(&mut pd, 2, symmetric(1, 6.0));
    let id = |i: u128| Uuid::from_u128(300 + i);
    let [center, low, high] = [(0, 3.0), (1, 1.0), (2, 5.0)].map(|(i, z)| {
        let pos = Point2D::new(0.0, z);
        (id(i), SketchPoint { pos, fixed: false })
    });
    let arc = SketchEntity::Arc {
        center: center.0,
        start: low.0,
        end: high.0,
    };
    let line = SketchEntity::Line {
        start: high.0,
        end: low.0,
    };
    let half_disc = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: vec![center, low, high],
        entities: vec![(id(50), arc), (id(51), line)],
        ..Sketch::default()
    };
    add(&mut pd, 3, ModelingOperation::Sketch(half_disc));
    let ball = ModelingOperation::Revolve(Revolve {
        sketch_id: Uuid::from_u128(3),
        axis: Some(Axis::world(WorldAxis::Z)),
        angle: TAU,
        mode: ExtrudeMode::Subtract,
        regions: RegionSelection::All,
        extent: RevolveExtent::OneSide,
        owns_faces: false,
    });
    add(&mut pd, 4, ball);
    let bore = ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(5),
        extent: ExtrudeExtent::ThroughAll,
        picked_mode: Some(ExtrudeMode::Subtract),
        ..Extrude::default()
    });
    let plane = SketchPlane::World(Plane::YZ);
    circle_step(&mut pd, 5, plane, &[(0.0, 0.0, 4.5)], bore);
    // Integrated over the block outside the bore, less the ball.
    assert_sound(&pd.build(), 16.274_716);
}

/// The kernel's first try breaks this body, and its retry gives it back uncut.
#[test]
fn a_cut_of_a_whole_end_through_the_body_does_not_pass_in_silence() {
    let built = saved(include_str!("data/cut-of-a-whole-end.json")).build();
    let refused =
        "This cut would remove the whole body. Make it smaller, or delete the body instead.";
    assert_eq!(errors(&built), [refused]);
}

/// The kernel joins these with a disc left out, which merging the faces mends.
#[test]
fn a_combine_takes_the_merged_body_when_the_unmerged_one_is_broken() {
    let mut pd = PersistentData::default();
    let xz = || SketchPlane::World(Plane::XZ);
    let block = rect_sketch(xz(), 100, (-4.0, 2.500_001), (0.0, 8.0));
    add(&mut pd, 1, ModelingOperation::Sketch(block));
    let add_step = |sketch, extent| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(sketch),
            extent,
            picked_mode: Some(ExtrudeMode::Add),
            ..Extrude::default()
        })
    };
    let blind = ExtrudeExtent::Blind { depth: -5.000_01 };
    add(&mut pd, 2, add_step(1, blind));
    let both = add_step(3, ExtrudeExtent::Symmetric { depth: 12.0 });
    circle_step(&mut pd, 3, xz(), &[(0.0, 0.0, 3.0)], both);
    let rings = [(-2.0, -0.499_999, 3.0), (-2.0, -0.499_999, 2.0)];
    circle_step(&mut pd, 5, xz(), &rings, symmetric(5, 10.0));
    let xy = SketchPlane::World(Plane::XY);
    circle_step(&mut pd, 7, xy, &[(0.0, 0.0, 2.5)], symmetric(7, 4.0));
    let bodies = pd.build().bodies;
    let [target, tools @ ..] = &bodies[..] else {
        panic!("no body");
    };
    assert_eq!(tools.len(), 2);
    let combine = Combine {
        target: Some(target.id.clone()),
        tools: tools.iter().map(|tool| tool.id.clone()).collect(),
        mode: CombineMode::Join,
        keep_tools: false,
        gap: 0.0,
    };
    add(&mut pd, 9, ModelingOperation::Combine(combine));
    // Integrated over the union of the four.
    let volume = pd.build().shape.volume();
    assert!((volume - 567.796).abs() < 0.01, "{volume}");
}

/// A box of `size` mm with a corner at the origin.
fn cuboid(size: [f64; 3]) -> Shape {
    let corners = [
        (0.0, 0.0),
        (size[0], 0.0),
        (size[0], size[1]),
        (0.0, size[1]),
    ]
    .map(|(x, y)| Point::new(x, y, 0.0));
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let wire = Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)]).unwrap();
    let up = Vector::new(0.0, 0.0, size[2]);
    wire.face().unwrap().extrude(&up).unwrap()
}

/// The kernel's checks pass some bodies a merge of faces took volume or a drawable face from.
#[test]
fn a_combine_keeps_its_faces_unmerged_when_the_merged_body_is_broken() {
    let before = Compound::builder().build();
    let body = cuboid([1000.0; 3]);
    let with = |other: &Shape| Compound::builder().add(&body).add(other).build();
    let whole = body.volume();
    assert!(takes_merged(&body, &cuboid([1000.0; 3]), &before, whole));
    let shorter = cuboid([1000.0, 1000.0, 998.0]);
    assert!(!takes_merged(&body, &shorter, &before, whole));
    // The merged one stands when it is the unmerged one that lost volume.
    assert!(takes_merged(&shorter, &body, &before, whole));
    let broken = include_bytes!("../../occara/tests/data/broken-face.bin");
    let broken = Shape::read_binary(broken).unwrap();
    assert!(!takes_merged(&body, &with(&broken), &before, whole));
    // One that didn't draw before the merge is no worse after it.
    let copy = broken.deep_copy().unwrap();
    assert!(takes_merged(&with(&broken), &with(&copy), &before, whole));
}
