use modeling_module::body::BodyId;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::pattern::{
    Axis, AxisRef, Pattern, PatternChange, PatternSource, WorldAxis,
};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::tool::parameters::ParameterTool;
use modeling_module::topo::name::{NameTag, TopoName};
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, cube, rect_sketch};

const CUBE: u128 = 1;
const OTHER: u128 = 3;
const PATTERN: u128 = 10;
const FILLET: u128 = 11;

fn linear(bodies: Vec<BodyId>, new_body: bool, spacing: f64, count: u32) -> Pattern {
    Pattern::Linear {
        source: PatternSource::Bodies { bodies, new_body },
        direction: Axis::world(WorldAxis::X),
        count,
        spacing,
        second: None,
    }
}

/// The unit cube at the origin, its body id and the document holding it.
fn unit_cube() -> (PersistentData, BodyId) {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, CUBE);
    let body = pd.build().bodies[0].id.clone();
    (pd, body)
}

fn assert_mass(built: &BuiltModel, expected: f64) {
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

#[test]
fn touching_copies_as_new_bodies_stay_bodies_of_their_own() {
    let (mut pd, body) = unit_cube();
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(linear(vec![body], true, 1.0, 3)),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 3);
    assert_mass(&built, 3.0);
}

#[test]
fn deleting_a_third_keeps_the_three_places_of_a_pattern() {
    let (mut pd, body) = unit_cube();
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(linear(vec![body], true, 1.0, 2)),
    );
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "share", "1/3",
    )));
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(PATTERN),
        input: Input::Number(Number::Count),
        expression: Some(Expression::new("share * 9", Units::default())),
        settled: None,
    });
    assert_eq!(pd.build().bodies.len(), 3);
    for write in ParameterTool::new(&pd, &[], None).delete("share").unwrap() {
        if let module::tool::Write::Persistent(change) = write {
            pd.apply(change);
        }
    }
    assert!(pd.parameters().is_empty());
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 3);
}

#[test]
fn touching_copies_without_new_body_fuse_into_one_body() {
    let (mut pd, body) = unit_cube();
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(linear(vec![body], false, 1.0, 3)),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 1);
    assert_mass(&built, 3.0);
}

#[test]
fn mirror_keeps_a_different_copy_with_the_same_bounds() {
    // An L whose bounds, but not its shape, are symmetric about the YZ plane.
    let corners = [
        (-1.0, 0.0),
        (1.0, 0.0),
        (1.0, 1.0),
        (0.0, 1.0),
        (0.0, 2.0),
        (-1.0, 2.0),
    ];
    let count = corners.len() as u128;
    let point = |i: u128| Uuid::from_u128(100 + i % count);
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        CUBE,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: (0..count)
                .map(|i| {
                    let (x, y) = corners[i as usize];
                    (
                        point(i),
                        SketchPoint {
                            pos: Point2D::new(x, y),
                            fixed: false,
                        },
                    )
                })
                .collect(),
            entities: (0..count)
                .map(|i| {
                    (
                        Uuid::from_u128(200 + i),
                        SketchEntity::Line {
                            start: point(i),
                            end: point(i + 1),
                        },
                    )
                })
                .collect(),
            ..Sketch::default()
        }),
    );
    add(
        &mut pd,
        CUBE + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(CUBE),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let body = pd.build().bodies[0].id.clone();
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Bodies {
                bodies: vec![body],
                new_body: false,
            },
            plane: SketchPlane::World(Plane::YZ),
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 1);
    assert_mass(&built, 4.0);
}

/// Names of the faces the pattern step named, sorted.
fn copy_face_names(built: &BuiltModel) -> Vec<TopoName> {
    let mut names: Vec<TopoName> = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .filter(|n| n.step == Uuid::from_u128(PATTERN))
        .collect();
    names.sort();
    names
}

/// A cube patterned twice along X as new bodies, and a second cube at x = 10.
fn cube_pattern_beside_another() -> PersistentData {
    let (mut pd, body) = unit_cube();
    cube(&mut pd, 10.0, OTHER);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(linear(vec![body], true, 2.0, 3)),
    );
    pd
}

#[test]
fn copy_names_stay_across_a_rebuild_and_an_unrelated_edit() {
    let mut pd = cube_pattern_beside_another();
    let first = copy_face_names(&pd.build());
    assert_eq!(first.len(), 12, "{first:?}");
    assert!(first
        .iter()
        .all(|n| matches!(n.tag, NameTag::PatternInstance { .. })));
    assert_eq!(copy_face_names(&pd.build()), first);
    // Widen the other cube from 1 to 2 along Y.
    for (point, at) in [
        (OTHER * 100 + 2, (11.0, 2.0)),
        (OTHER * 100 + 3, (10.0, 2.0)),
    ] {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(OTHER),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: Uuid::from_u128(point),
                pos: Point2D::new(at.0, at.1),
            }),
        });
    }
    let edited = pd.build();
    assert!(edited.errors.is_empty(), "{:?}", edited.errors);
    assert_mass(&edited, 5.0);
    assert_eq!(copy_face_names(&edited), first);
}

#[test]
fn fillet_on_a_copy_edge_survives_a_count_change() {
    let mut pd = cube_pattern_beside_another();
    let built = pd.build();
    // A vertical edge of the first copy, which spans x 2..3.
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let (min, max) = e.bounding_box().unwrap();
            built.names.name_of(e).is_some_and(|n| {
                n.step == Uuid::from_u128(PATTERN) && n.tag == NameTag::PatternInstance { index: 1 }
            }) && (min[0] - 3.0).abs() < 1e-3
                && (max[2] - min[2] - 1.0).abs() < 1e-3
        })
        .expect("the first copy has a vertical edge at x = 3");
    let reference = built.names.reference(&edge, &built.shape).unwrap();
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet::new(0.2, FilletTarget::Edges(vec![reference]))),
    );
    let filleted = pd.build();
    assert!(filleted.errors.is_empty(), "{:?}", filleted.errors);
    let rounding = 0.2 * 0.2 * (1.0 - std::f64::consts::FRAC_PI_4);
    assert_mass(&filleted, 4.0 - rounding);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(PATTERN),
        change: ModelingChange::Pattern(PatternChange::Set(linear(
            vec![pd.build().bodies[0].id.clone()],
            true,
            2.0,
            4,
        ))),
    });
    let recounted = pd.build();
    assert!(recounted.errors.is_empty(), "{:?}", recounted.errors);
    assert_mass(&recounted, 5.0 - rounding);
}

#[test]
fn a_body_mirrored_onto_itself_says_it_adds_nothing() {
    let mut pd = PersistentData::default();
    cube(&mut pd, -0.5, CUBE);
    let body = pd.build().bodies[0].id.clone();
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Bodies {
                bodies: vec![body],
                new_body: true,
            },
            plane: SketchPlane::World(Plane::YZ),
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 1);
    assert_eq!(
        built
            .notes
            .iter()
            .filter(|n| n.step == Uuid::from_u128(PATTERN))
            .map(|n| n.message.as_str())
            .collect::<Vec<_>>(),
        ["The mirrored copy lands on the original, so this adds nothing."]
    );
}

#[test]
fn copies_as_new_bodies_came_from_their_source() {
    let (mut pd, body) = unit_cube();
    cube(&mut pd, 5.0, OTHER);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(linear(vec![body.clone()], true, 2.0, 2)),
    );
    let built = pd.build();
    let other = built
        .bodies
        .iter()
        .find(|b| b.id.step == Uuid::from_u128(OTHER + 1))
        .unwrap();
    let copy = built
        .bodies
        .iter()
        .find(|b| b.id.step == Uuid::from_u128(PATTERN))
        .unwrap();
    assert_eq!(built.came_from(&copy.id), Some(&body));
    assert_eq!(built.came_from(&body), None);
    assert_eq!(built.came_from(&other.id), None);
}

/// The body of `built` whose lowest corner lies at `x`, `y`, both within 0.1.
fn body_at(built: &BuiltModel, x: f64, y: f64) -> BodyId {
    let starts = |b: &&modeling_module::body::Body| {
        let (min, _) = b.shape.bounding_box().unwrap();
        (min[0] - x).abs() < 0.1 && (min[1] - y).abs() < 0.1
    };
    built.bodies.iter().find(starts).unwrap().id.clone()
}

/// Extrudes the rectangles from corner to corner `rects` in one step `base + 1`.
fn boxes(
    pd: &mut PersistentData,
    base: u128,
    rects: [((f64, f64), (f64, f64)); 2],
    mode: ExtrudeMode,
) {
    let plane = SketchPlane::World(Plane::XY);
    let [first, second] = rects;
    let mut sketch = rect_sketch(plane.clone(), base * 100, first.0, first.1);
    let other = rect_sketch(plane, base * 100 + 50, second.0, second.1);
    sketch.points.extend(other.points);
    sketch.entities.extend(other.entities);
    add(pd, base, ModelingOperation::Sketch(sketch));
    add(
        pd,
        base + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(base),
            extent: if mode == ExtrudeMode::Subtract {
                ExtrudeExtent::ThroughAll
            } else {
                ExtrudeExtent::Blind { depth: 1.0 }
            },
            picked_mode: Some(mode),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
}

/// Repeats the step `feature` once, 5 mm along y.
fn repeat(pd: &mut PersistentData, feature: u128) {
    add(
        pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(feature)]),
            direction: Axis::world(WorldAxis::Y),
            count: 2,
            spacing: 5.0,
            second: None,
        }),
    );
}

#[test]
fn a_piece_cut_by_a_patterned_slot_came_from_the_body_the_copy_cut() {
    let mut pd = PersistentData::default();
    let bars = [((0.0, 0.0), (5.0, 1.0)), ((0.0, 5.0), (5.0, 6.0))];
    boxes(&mut pd, 1, bars, ExtrudeMode::NewBody);
    let far = body_at(&pd.build(), 0.0, 5.0);
    let slots = [((1.0, -1.0), (1.2, 2.0)), ((3.0, -1.0), (3.2, 2.0))];
    boxes(&mut pd, 3, slots, ExtrudeMode::Subtract);
    repeat(&mut pd, 4);
    let built = pd.build();
    assert_eq!(built.bodies.len(), 6);
    let pieces = [0.0, 1.2, 3.2].map(|x| body_at(&built, x, 5.0));
    for piece in pieces.iter().filter(|id| **id != far) {
        assert_eq!(built.came_from(piece), Some(&far));
    }
}

#[test]
fn each_copy_of_a_feature_making_two_bodies_came_from_the_one_it_copies() {
    let mut pd = PersistentData::default();
    let pads = [((0.0, 0.0), (1.0, 1.0)), ((3.0, 0.0), (4.0, 1.0))];
    boxes(&mut pd, 1, pads, ExtrudeMode::NewBody);
    repeat(&mut pd, 2);
    let built = pd.build();
    assert_eq!(built.bodies.len(), 4);
    for x in [0.0, 3.0] {
        let copy = body_at(&built, x, 5.0);
        assert_eq!(built.came_from(&copy), Some(&body_at(&built, x, 0.0)));
    }
}

#[test]
fn slanted_copies_stand_where_every_version_put_them() {
    const LINE_SKETCH: u128 = 20;
    const SPACING: f64 = 2.3;
    let (mut pd, body) = unit_cube();
    let [start, end, line] = [30, 31, 32].map(Uuid::from_u128);
    let point = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    add(
        &mut pd,
        LINE_SKETCH,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: vec![(start, point(0.0, 0.0)), (end, point(3.0, 4.0))],
            entities: vec![(line, SketchEntity::Line { start, end })],
            ..Sketch::default()
        }),
    );
    let mut pattern = linear(vec![body], true, SPACING, 8);
    *pattern.direction_mut(false).unwrap() = Axis::picked(AxisRef::SketchLine {
        sketch: Uuid::from_u128(LINE_SKETCH),
        entity: line,
    });
    add(&mut pd, PATTERN, ModelingOperation::Pattern(pattern));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let corners: Vec<[f64; 3]> = (built.shape.edges())
        .filter_map(|edge| edge.ends())
        .flat_map(|(a, b)| [a, b])
        .collect();
    // Copies of the corner at the origin, to the last bit, since saved projects build the same.
    #[allow(clippy::suboptimal_flops)]
    for i in 1..8 {
        let far = f64::from(i) * SPACING;
        let at = [0.6 * far, 0.8 * far];
        assert!(
            corners.iter().any(|c| [c[0], c[1]] == at),
            "copy {i} is not at {at:?}"
        );
    }
}
