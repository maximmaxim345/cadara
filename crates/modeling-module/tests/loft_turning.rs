//! A loft whose sections face far apart, made since `Loft::follows_turns` and saved before it.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::loft::{Loft, LoftChange, LoftPoint};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::ProfileError;
use modeling_module::topo::name::{RefSelector, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use nalgebra::Point3;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

/// How far the middles of the sections lie from Z.
const RADIUS: f64 = 35.0;
const CENTERLINE: u128 = 500;
const LOFT: u128 = 600;
const FILLET: u128 = 700;
/// Corners the kernel joins wrong over half a turn, and the volume builds before the mark gave them.
const OLD_START: [usize; 3] = [3, 0, 0];
const OLD_VOLUME: f64 = 7619.0;

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

const fn section(i: usize) -> Uuid {
    id(100 + i as u128)
}

/// Lines joining `corners` around `middle`, the first of them `start` further on.
fn outline(
    plane: SketchPlane,
    base: u128,
    middle: Point2D,
    corners: &[(f64, f64)],
    start: usize,
) -> Sketch {
    let count = corners.len() as u128;
    let points = corners.iter().cycle().skip(start).zip(0..count);
    let points = points.map(|((x, y), i)| {
        let pos = Point2D::new(middle.x + x, middle.y + y);
        (id(base + i), SketchPoint { pos, fixed: false })
    });
    let lines = (0..count).map(|i| {
        let (start, end) = (id(base + i), id(base + (i + 1) % count));
        (id(base + 10 + i), SketchEntity::Line { start, end })
    });
    Sketch {
        points: points.collect(),
        entities: lines.collect(),
        ..rect_sketch(plane, base, (0.0, 0.0), (1.0, 1.0))
    }
}

const fn square(half: f64) -> [(f64, f64); 4] {
    [(-half, -half), (half, -half), (half, half), (-half, half)]
}

const HEXAGON: [(f64, f64); 6] = [
    (-6.0, 0.0),
    (-3.0, -5.0),
    (3.0, -5.0),
    (6.0, 0.0),
    (3.0, 5.0),
    (-3.0, 5.0),
];

/// Outlines on planes through Z, each `turn` further around it, starting at the corners `starts`.
fn sketched(outlines: [&[(f64, f64)]; 3], turn: f64, starts: [usize; 3]) -> PersistentData {
    let mut pd = PersistentData::default();
    for i in 0..3_u8 {
        let datum = DatumPlane {
            base: SketchPlane::World(Plane::XZ),
            kind: DatumKind::Angle {
                axis: Some(Axis::world(WorldAxis::Z)),
                angle: turn * f64::from(i),
            },
            ..DatumPlane::default()
        };
        add(&mut pd, u128::from(i) + 1, ModelingOperation::Datum(datum));
    }
    let planes = pd.build();
    for (i, (corners, start)) in outlines.into_iter().zip(starts).enumerate() {
        let datum = id(i as u128 + 1);
        let frame = planes.datum_frames.iter().find(|(step, _)| *step == datum);
        let (_, frame) = frame.expect("every datum builds");
        let angle = turn * i as f64;
        let middle = Point3::new(RADIUS * angle.cos(), RADIUS * angle.sin(), 0.0);
        let sketch = outline(
            SketchPlane::Datum(datum),
            1000 * (i as u128 + 1),
            frame.project(middle),
            corners,
            start,
        );
        add(&mut pd, 100 + i as u128, ModelingOperation::Sketch(sketch));
    }
    pd
}

/// The loft of a new step, or as one saved before the mark reads.
fn loft(new: bool) -> Loft {
    Loft {
        sections: (0..3).map(section).collect(),
        ..if new { Loft::new() } else { Loft::default() }
    }
}

fn build(mut pd: PersistentData, loft: Loft) -> BuiltModel {
    add(&mut pd, LOFT, ModelingOperation::Loft(loft));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    built
}

fn names(built: &BuiltModel) -> Vec<TopoName> {
    let shape = &built.shape;
    let faces = shape.faces().map(|f| Shape::from_face(&f));
    let edges = shape.edges().map(|e| Shape::from_edge(&e));
    faces
        .chain(edges)
        .map(|sub| built.names.name_of(&sub).cloned().expect("it has a name"))
        .collect()
}

fn starts() -> impl Iterator<Item = [usize; 3]> {
    (0..64).map(|i| [i % 4, i / 4 % 4, i / 16])
}

fn assert_alike(volumes: &[f64], within: f64) {
    let first = volumes[0];
    let off = |v: &f64| (v - first).abs() > within * first;
    assert!(first > 10_000.0 && !volumes.iter().any(off), "{volumes:?}");
}

#[test]
fn a_new_loft_joins_the_right_corners_wherever_its_sections_start() {
    let (wide, narrow) = (square(10.0), square(6.0));
    let quarter = std::f64::consts::FRAC_PI_2;
    let build = |start| {
        let pd = sketched([&wide, &narrow, &wide], quarter, start);
        let built = build(pd, loft(true));
        assert_eq!(built.shape.faces().count(), 6);
        assert_eq!(names(&built).len(), 6 + built.shape.edges().count());
        built.shape.volume()
    };
    assert_alike(&starts().map(build).collect::<Vec<_>>(), 1e-3);
}

#[test]
fn a_loft_saved_without_the_mark_keeps_the_shape_it_had() {
    let (wide, narrow) = (square(10.0), square(6.0));
    let quarter = std::f64::consts::FRAC_PI_2;
    let mut pd = sketched([&wide, &narrow, &wide], quarter, OLD_START);
    let read: Loft = serde_json::from_value(serde_json::json!({
        "sections": (0..3).map(section).collect::<Vec<_>>(),
        "mode": "Add",
    }))
    .expect("a loft of an older build reads");
    assert_eq!(read, loft(false));
    let old = build(pd.clone(), read.clone()).shape.volume();
    assert!((old - OLD_VOLUME).abs() < 1.0, "{old}");

    // A build of today sends only what an edit changes, so the mark stays out.
    let edited = Loft {
        sections: vec![section(2), section(1), section(0)],
        ..read.clone()
    };
    let changes = read.changes_to(&edited);
    assert_eq!(changes, [LoftChange::SetSections(edited.sections.clone())]);
    add(&mut pd, LOFT, ModelingOperation::Loft(read));
    for change in changes {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(LOFT),
            change: ModelingChange::Loft(change),
        });
    }
    let kept = pd.build().shape.volume();
    let new = build(
        sketched([&wide, &narrow, &wide], quarter, OLD_START),
        loft(true),
    );
    assert!(kept < 0.5 * new.shape.volume(), "{kept}");
}

#[test]
fn sections_that_face_less_far_apart_give_the_shape_and_names_of_before() {
    let (wide, narrow) = (square(10.0), square(6.0));
    let circle_like: &[(f64, f64)] = &HEXAGON;
    // The last section faces 79 degrees from the first.
    let turn = 39.5_f64.to_radians();
    for outlines in [[&wide[..], &narrow, &wide], [&wide, circle_like, &narrow]] {
        for start in [[0, 0, 0], [1, 2, 3], [3, 0, 2]] {
            let pd = sketched(outlines, turn, start);
            let [old, new] = [false, true].map(|new| build(pd.clone(), loft(new)));
            let (a, b) = (old.shape.volume(), new.shape.volume());
            assert!((a - b).abs() < 1e-9 * a, "{a} and {b}");
            assert_eq!(names(&old), names(&new));
        }
    }
}

#[test]
fn a_new_loft_keeps_its_names_and_a_fillet_across_80_degrees() {
    let (wide, narrow) = (square(10.0), square(6.0));
    for start in [[0, 0, 0], [1, 2, 3], [3, 0, 2]] {
        // The last section faces 79 and 81 degrees from the first.
        let [under, over] = [39.5_f64, 40.5].map(|turn| {
            let pd = sketched([&wide, &narrow, &wide], turn.to_radians(), start);
            (pd.clone(), build(pd, loft(true)))
        });
        assert_eq!(names(&under.1), names(&over.1));

        // The first section lies on XZ.
        let side = |edge: &Shape| {
            let ends: Vec<_> = edge.vertices().map(|v| v.get_coordinates().1).collect();
            ends.len() == 2 && (ends[0].abs() < 1e-6) != (ends[1].abs() < 1e-6)
        };
        let edges = under.1.shape.edges().map(|e| Shape::from_edge(&e));
        let sides: Vec<Shape> = edges.filter(side).collect();
        assert_eq!(sides.len(), 4);
        for edge in sides {
            let target = TopoRef {
                name: under.1.names.name_of(&edge).expect("named").clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&edge),
                adjacency: vec![],
            };
            let [a, b] = [&under, &over].map(|(pd, sharp)| {
                let mut pd = pd.clone();
                add(&mut pd, LOFT, ModelingOperation::Loft(loft(true)));
                let fillet = Fillet {
                    radius: 1.0,
                    target: FilletTarget::Edges(vec![target.clone()]),
                    end: None,
                    more_sets: Vec::new(),
                };
                add(&mut pd, FILLET, ModelingOperation::Fillet(fillet));
                let built = pd.build();
                assert!(built.errors.is_empty(), "{:?}", built.errors);
                sharp.shape.volume() - built.shape.volume()
            });
            assert!(a > 1.0 && (a - b).abs() < 0.1 * a, "{a} and {b}");
        }
    }
}

#[test]
fn just_over_80_degrees_a_new_loft_has_the_names_the_kernel_gives() {
    let (wide, narrow) = (square(10.0), square(6.0));
    let circle_like: &[(f64, f64)] = &HEXAGON;
    let turn = 40.5_f64.to_radians();
    for outlines in [[&wide[..], &narrow, &wide], [&wide, circle_like, &narrow]] {
        for start in [[0, 0, 0], [1, 2, 3], [3, 0, 2]] {
            let pd = sketched(outlines, turn, start);
            let [old, new] = [false, true].map(|new| names(&build(pd.clone(), loft(new))));
            assert_eq!(old, new, "{start:?}");
        }
    }
}

#[test]
fn a_new_loft_that_turns_far_takes_other_corners_and_a_point() {
    let (wide, narrow) = (square(10.0), square(6.0));
    let quarter = std::f64::consts::FRAC_PI_2;
    let mixed = |start| {
        let pd = sketched([&wide, &HEXAGON, &wide], quarter, start);
        build(pd, loft(true)).shape.volume()
    };
    let few = || starts().step_by(7);
    assert_alike(&few().map(mixed).collect::<Vec<_>>(), 0.02);

    let pointed = |start| {
        let pd = sketched([&wide, &narrow, &wide], quarter, start);
        let mut end = loft(true);
        end.points = vec![LoftPoint {
            sketch: section(2),
            point: id(3000 + (4 - start[2] as u128) % 4),
        }];
        let built = build(pd, end);
        assert_eq!(built.shape.faces().count(), 5);
        built.shape.volume()
    };
    // Beside a point the kernel's surfaces depend a little on the edge a section starts with.
    assert_alike(&few().map(pointed).collect::<Vec<_>>(), 0.02);
}

#[test]
fn a_centerline_joins_the_same_corners_with_and_without_the_mark() {
    let (wide, narrow) = (square(10.0), square(6.0));
    let mut volumes = Vec::new();
    for start in starts().step_by(9) {
        let mut pd = sketched([&wide, &narrow, &wide], std::f64::consts::FRAC_PI_2, start);
        let frame = ResolvedFrame::world(Plane::XY);
        let point = |x: f64, y: f64| SketchPoint {
            pos: frame.project(Point3::new(x, y, 0.0)),
            fixed: false,
        };
        let mut arc = rect_sketch(SketchPlane::World(Plane::XY), 50, (0.0, 0.0), (1.0, 1.0));
        arc.points = [
            (id(50), point(0.0, 0.0)),
            (id(51), point(RADIUS, 0.0)),
            (id(52), point(-RADIUS, 0.0)),
        ]
        .into_iter()
        .collect();
        let (center, start, end) = (id(50), id(51), id(52));
        let half = SketchEntity::Arc { center, start, end };
        arc.entities = std::iter::once((id(53), half)).collect();
        add(&mut pd, CENTERLINE, ModelingOperation::Sketch(arc));
        for new in [false, true] {
            let centerline = CurveChain {
                sketch: id(CENTERLINE),
                curves: vec![id(53)],
            };
            let along = Loft {
                centerline,
                ..loft(new)
            };
            volumes.push(build(pd.clone(), along).shape.volume());
        }
    }
    assert_alike(&volumes, 1e-3);
}

#[test]
fn a_section_with_a_hole_is_refused_as_before() {
    let (wide, narrow) = (square(10.0), square(6.0));
    let mut pd = sketched([&wide, &narrow, &wide], std::f64::consts::FRAC_PI_2, [0; 3]);
    let last = pd.steps().last().expect("the sketches were added").clone();
    let ModelingOperation::Sketch(mut sketch) = last.operation else {
        panic!("the last step is a sketch");
    };
    let first = sketch.points[0].1.pos;
    let (center, radius) = (id(3500), 2.0);
    let pos = Point2D::new(first.x + 10.0, first.y + 10.0);
    sketch
        .points
        .push((center, SketchPoint { pos, fixed: false }));
    sketch
        .entities
        .push((id(3501), SketchEntity::Circle { center, radius }));
    add(&mut pd, 400, ModelingOperation::Sketch(sketch));
    let mut holed = loft(true);
    holed.sections[2] = id(400);
    add(&mut pd, LOFT, ModelingOperation::Loft(holed));
    let errors = pd.build().errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].error, ProfileError::LoftSection.into());
}

#[test]
fn a_new_loft_saves_the_mark_and_one_without_it_saves_as_before() {
    let saved = |loft: &Loft| serde_json::to_value(loft).expect("the loft serializes");
    assert!(saved(&loft(false)).get("follows_turns").is_none());
    let new = loft(true);
    assert_eq!(saved(&new)["follows_turns"], true);
    let read: Loft = serde_json::from_value(saved(&new)).expect("the loft reads");
    assert_eq!(read, new);
}
