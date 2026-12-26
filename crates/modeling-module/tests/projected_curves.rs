//! Projected edges that are no line, circle or arc on the sketch plane: the curve they become and what is built along it.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use common::add;
use modeling_module::free_curve::{Chain, FitPoint};
use modeling_module::inputs::NoProject;
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    compute_regions, projected_point_ids, Plane, Point2D, ResolvedFrame, Sketch, SketchChange,
    SketchEntity, SketchPlane, SketchPoint, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::{
    copy_id, mixed_copy_id, PatternKind, PatternRow, SketchPattern,
};
use modeling_module::operation::sketch_spline::SplinePoint;
use modeling_module::operation::sketch_text::{
    SketchFont, SketchText, TextAlign, TextChange, TextPlace,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::oval::OvalPart;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::build_profile;
use modeling_module::topo::name::{FragmentStart, RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;
use occara::shape::{Edge, Shape};
use std::f64::consts::{FRAC_PI_2, PI, SQRT_2};
use std::sync::Arc;
use uuid::Uuid;

const BASE_SKETCH: u128 = 100;
const BASE: u128 = 200;
const SKETCH: u128 = 300;
const EXTRUDE: u128 = 400;
const PATTERN: u128 = 500;
const DATUM: u128 = 600;
const DATUM_SKETCH: u128 = 700;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn free_point(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

fn sketch_on(plane: Plane, points: &[(u128, f64, f64)], lines: &[(u128, u128, u128)]) -> Sketch {
    let mut sketch = Sketch {
        plane: SketchPlane::World(plane),
        ..Sketch::default()
    };
    for (n, x, y) in points {
        sketch.points.push((id(*n), free_point(*x, *y)));
    }
    for (n, start, end) in lines {
        sketch.entities.push((
            id(*n),
            SketchEntity::Line {
                start: id(*start),
                end: id(*end),
            },
        ));
    }
    sketch
}

fn extrude(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// A square ring turned by `angle` about the line at 45 degrees below the X axis, with an empty sketch on XZ.
///
/// Its corner at (1, 1) runs round the origin, seen from XZ on the ellipse one wide and the root of two high.
fn ring(angle: f64) -> PersistentData {
    let mut square = sketch_on(
        Plane::XY,
        &[
            (1, 1.0, 1.0),
            (2, 2.0, 1.0),
            (3, 2.0, 2.0),
            (4, 1.0, 2.0),
            (5, 0.0, 0.0),
            (6, 1.0, -1.0),
        ],
        &[(10, 1, 2), (11, 2, 3), (12, 3, 4), (13, 4, 1), (14, 5, 6)],
    );
    square.construction.push(id(14));
    let mut pd = PersistentData::default();
    add(&mut pd, BASE_SKETCH, ModelingOperation::Sketch(square));
    add(
        &mut pd,
        BASE,
        ModelingOperation::Revolve(Revolve {
            sketch_id: id(BASE_SKETCH),
            axis: Some(Axis {
                reference: AxisRef::SketchLine {
                    sketch: id(BASE_SKETCH),
                    entity: id(14),
                },
                flip: false,
                oriented: false,
            }),
            angle,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    add_sketch(&mut pd, SKETCH, Plane::XZ);
    pd
}

fn add_sketch(pd: &mut PersistentData, step: u128, plane: Plane) {
    add(
        pd,
        step,
        ModelingOperation::Sketch(sketch_on(plane, &[], &[])),
    );
}

fn build(pd: &PersistentData) -> BuiltModel {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

fn change(pd: &mut PersistentData, step: u128, change: SketchChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(step),
        change: ModelingChange::Sketch(change),
    });
}

/// Adds `sketch` on the datum plane `kind` makes of `base`.
fn add_datum_sketch(pd: &mut PersistentData, base: SketchPlane, kind: DatumKind, sketch: Sketch) {
    let datum = DatumPlane {
        base,
        offset: 0.0,
        kind,
    };
    add(pd, DATUM, ModelingOperation::Datum(datum));
    let sketch = Sketch {
        plane: SketchPlane::Datum(id(DATUM)),
        ..sketch
    };
    add(pd, DATUM_SKETCH, ModelingOperation::Sketch(sketch));
}

fn project(pd: &mut PersistentData, entity: u128, takes: impl Fn(&Edge) -> bool) {
    project_into(pd, SKETCH, entity, takes);
}

/// Projects the first edge `takes` accepts into `sketch`, as a click of the Project tool stores it.
fn project_into(
    pd: &mut PersistentData,
    sketch: u128,
    entity: u128,
    takes: impl Fn(&Edge) -> bool,
) {
    let built = build(pd);
    let edge = built.shape.edges().find(takes).expect("the model has it");
    let sub = Shape::from_edge(&edge);
    let reference = TopoRef {
        name: built.names.name_of(&sub).expect("edges are named").clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&sub),
        adjacency: vec![],
    };
    change(
        pd,
        sketch,
        SketchChange::AddEntity {
            id: id(entity),
            entity: SketchEntity::Projected {
                reference: std::sync::Arc::new(reference),
            },
        },
    );
}

/// Whether `edge` is the round one the ring's corner at (1, 1) runs along.
fn inner_rim(edge: &Edge) -> bool {
    let Some((first, last)) = edge.endpoints() else {
        return false;
    };
    let from_corner =
        |p: occara::geom::Point| (p.x() - 1.0).abs() + (p.y() - 1.0).abs() + p.z().abs() < 1e-6;
    edge.circle_axis().is_some() && (from_corner(first.point()) || from_corner(last.point()))
}

fn walked(built: &BuiltModel) -> &Sketch {
    walked_step(built, SKETCH)
}

fn walked_step(built: &BuiltModel, sketch: u128) -> &Sketch {
    &built
        .sketches
        .iter()
        .find(|(step, _)| *step == id(sketch))
        .expect("the sketch is walked")
        .1
}

fn chain(sketch: &Sketch, entity: Uuid) -> Chain {
    Chain::of(
        sketch,
        &sketch.entity(entity).expect("the walk resolves it"),
    )
    .expect("the edge becomes a fixed curve")
}

/// The ellipse a projected circle seen at a slant becomes.
fn ellipse(sketch: &Sketch, entity: Uuid) -> OvalPart {
    let entity = sketch.entity(entity).expect("the walk resolves it");
    OvalPart::of(sketch, &entity).expect("the edge becomes an ellipse")
}

fn samples(chain: &Chain) -> impl Iterator<Item = Point2D> + '_ {
    (0..=200).map(|i| chain.at(chain.end() * f64::from(i) / 200.0))
}

fn areas(sketch: &Sketch, plane: Plane) -> Vec<f64> {
    compute_regions(id(SKETCH), sketch, &ResolvedFrame::world(plane), &NoProject)
        .expect("the regions build")
        .iter()
        .map(|r| {
            Shape::from_face(&r.face)
                .area()
                .expect("a flat face has an area")
        })
        .collect()
}

/// Checks up to the kernel's own error for the area beside a curved edge.
fn assert_area(actual: f64, expected: f64) {
    assert!(
        (actual / expected - 1.0).abs() < 1e-3,
        "{actual} is not {expected}"
    );
}

#[test]
fn a_circle_seen_at_a_slant_is_its_ellipse() {
    let mut pd = ring(2.0 * PI);
    project(&mut pd, 50, inner_rim);
    let built = build(&pd);
    let curve = ellipse(walked(&built), id(50));

    assert!(curve.is_whole());
    for p in curve.points(200) {
        let off = p.x.mul_add(p.x, p.y * p.y / 2.0).sqrt() - 1.0;
        assert!(off.abs() < 1e-9, "{p:?} is {off} off the ellipse");
    }
    let [area] = areas(walked(&built), Plane::XZ)[..] else {
        panic!("the ellipse bounds one area");
    };
    assert_area(area, PI * SQRT_2);
}

/// The way the model's edge runs is no part of the names.
#[test]
fn a_projected_curve_runs_counterclockwise_from_either_side_of_the_plane() {
    for (angle, turned) in [
        (2.0 * PI, 0.0),
        (2.0 * PI, PI),
        (FRAC_PI_2, 0.0),
        (FRAC_PI_2, PI),
    ] {
        let mut pd = ring(angle);
        let kind = DatumKind::Angle {
            axis: Some(Axis {
                reference: AxisRef::World(WorldAxis::Z),
                flip: false,
                oriented: false,
            }),
            angle: turned,
        };
        let line = [(60, -3.0, 0.1), (61, 3.0, 0.1)];
        let sketch = sketch_on(Plane::XZ, &line, &[(62, 60, 61)]);
        add_datum_sketch(&mut pd, SketchPlane::World(Plane::XZ), kind, sketch);
        project_into(&mut pd, DATUM_SKETCH, 50, inner_rim);
        let built = build(&pd);
        let profile = build_profile(id(DATUM_SKETCH), walked_step(&built, DATUM_SKETCH));
        let pieces = profile.fragments.iter().filter(|f| f.key.entity == id(50));
        for piece in pieces {
            let along = piece.curve.points(64);
            let swept: f64 = along
                .windows(2)
                .map(|p| p[0].x.mul_add(p[1].y, -(p[0].y * p[1].x)))
                .sum();
            assert!(swept > 0.0, "{:?} runs clockwise", piece.key);
            // The line runs to the right, so the curve goes on below it from where they meet first.
            let first = FragmentStart::Cut { by: id(62), nth: 0 };
            if angle > PI && piece.key.start == first {
                assert!(along[along.len() / 2].y < 0.0);
            }
        }
    }
}

#[test]
fn an_extrusion_along_a_projected_ellipse_holds_its_volume() {
    let mut pd = ring(2.0 * PI);
    project(&mut pd, 50, inner_rim);
    add(&mut pd, EXTRUDE, extrude(SKETCH, 1.0, ExtrudeMode::NewBody));
    let built = build(&pd);

    assert_eq!(built.bodies.len(), 2);
    let volume = built.bodies[1].shape.volume();
    assert!((volume - PI * SQRT_2).abs() < 1e-8, "{volume}");
}

#[test]
fn drawn_lines_close_the_part_of_an_ellipse_between_its_ends() {
    let mut pd = ring(FRAC_PI_2);
    project(&mut pd, 50, inner_rim);
    let built = build(&pd);
    let curve = ellipse(walked(&built), id(50));
    assert!(!curve.is_whole());
    let [start, end, _] = projected_point_ids(id(50));
    for (point, param) in [(start, 0.0), (end, curve.sweep)] {
        let stored = walked(&built)
            .point_position(point)
            .expect("the edge has ends");
        assert!(stored.distance(curve.at(param)) < 1e-9);
    }

    change(
        &mut pd,
        SKETCH,
        SketchChange::AddPoint {
            id: id(60),
            point: free_point(0.0, 0.0),
        },
    );
    for (line, to) in [(61, start), (62, end)] {
        change(
            &mut pd,
            SKETCH,
            SketchChange::AddEntity {
                id: id(line),
                entity: SketchEntity::Line {
                    start: id(60),
                    end: to,
                },
            },
        );
    }
    let [area] = areas(walked(&build(&pd)), Plane::XZ)[..] else {
        panic!("the lines and the curve bound one area");
    };
    assert_area(area, PI * SQRT_2 / 4.0);
}

#[test]
fn a_drawn_line_across_a_projected_ellipse_splits_its_area() {
    let mut pd = ring(2.0 * PI);
    project(&mut pd, 50, inner_rim);
    for (point, x) in [(60, -3.0), (61, 3.0)] {
        change(
            &mut pd,
            SKETCH,
            SketchChange::AddPoint {
                id: id(point),
                point: free_point(x, 0.0),
            },
        );
    }
    change(
        &mut pd,
        SKETCH,
        SketchChange::AddEntity {
            id: id(62),
            entity: SketchEntity::Line {
                start: id(60),
                end: id(61),
            },
        },
    );
    let halves = areas(walked(&build(&pd)), Plane::XZ);
    assert_eq!(halves.len(), 2);
    for area in halves {
        assert_area(area, PI * SQRT_2 / 2.0);
    }
}

#[test]
fn the_rim_of_a_hole_through_a_round_wall_seen_from_the_side_runs_once() {
    let mut wall = sketch_on(Plane::XY, &[(1, 0.0, 0.0)], &[]);
    wall.entities.push((
        id(10),
        SketchEntity::Circle {
            center: id(1),
            radius: 50.0,
        },
    ));
    let mut hole = sketch_on(Plane::XZ, &[(2, 0.0, 5.0)], &[]);
    hole.entities.push((
        id(11),
        SketchEntity::Circle {
            center: id(2),
            radius: 4.0,
        },
    ));
    let mut pd = PersistentData::default();
    add(&mut pd, BASE_SKETCH, ModelingOperation::Sketch(wall));
    add(&mut pd, BASE, extrude(BASE_SKETCH, 10.0, ExtrudeMode::Add));
    add(&mut pd, 210, ModelingOperation::Sketch(hole));
    add(
        &mut pd,
        220,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(210),
            extent: ExtrudeExtent::ThroughAll,
            picked_mode: Some(ExtrudeMode::Subtract),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    add_sketch(&mut pd, SKETCH, Plane::YZ);
    project(&mut pd, 50, |e| !e.is_line() && e.circle_axis().is_none());
    let built = build(&pd);
    let curve = chain(walked(&built), id(50));

    assert!(!curve.is_closed());
    let mut ends = [curve.at(0.0).y, curve.at(curve.end()).y];
    ends.sort_by(f64::total_cmp);
    assert!(
        (ends[0] - 1.0).abs() < 1e-3 && (ends[1] - 9.0).abs() < 1e-3,
        "from the lowest to the highest point of the hole: {ends:?}"
    );
    let mut length = 0.0;
    let mut last = curve.at(0.0);
    for p in samples(&curve) {
        let across = p.y - 5.0;
        let depth = across.mul_add(across, 2500.0 - 16.0).sqrt();
        assert!((p.x.abs() - depth).abs() < 1e-4, "{p:?} is off the rim");
        length += p.distance(last);
        last = p;
    }
    assert!(length < 8.1, "the curve doesn't run back: {length}");
}

/// A body whose side bends along a spline through `wave`, its chord the X axis.
fn wavy_body(wave: &[(f64, f64)]) -> PersistentData {
    let points: Vec<_> = (1..).zip(wave).map(|(n, (x, y))| (n, *x, *y)).collect();
    let last = points[points.len() - 1].0;
    let mut base = sketch_on(Plane::XY, &points, &[(10, last, 1)]);
    base.entities.push((
        id(11),
        SketchEntity::Spline {
            through: points
                .iter()
                .map(|(n, ..)| SplinePoint::new(id(*n)))
                .collect(),
            closed: false,
        },
    ));
    let mut pd = PersistentData::default();
    add(&mut pd, BASE_SKETCH, ModelingOperation::Sketch(base));
    add(&mut pd, BASE, extrude(BASE_SKETCH, 3.0, ExtrudeMode::Add));
    add_sketch(&mut pd, SKETCH, Plane::XY);
    pd
}

const WAVE: [(f64, f64); 4] = [(0.0, 0.0), (10.0, 8.0), (22.0, 5.0), (30.0, 0.0)];

fn drawn(wave: &[(f64, f64)]) -> Chain {
    let through: Vec<_> = wave
        .iter()
        .map(|(x, y)| FitPoint {
            at: Point2D::new(*x, *y),
            arm: None,
            back: None,
        })
        .collect();
    Chain::through(&through, false).expect("the points lie apart")
}

/// Whether both curves are the same, run either way.
fn assert_same(a: &Chain, b: &Chain) {
    for p in samples(a) {
        assert!(b.nearest(p).1 < 1e-6, "{p:?} is off the other curve");
    }
    for p in samples(b) {
        assert!(a.nearest(p).1 < 1e-6, "{p:?} is off the other curve");
    }
}

fn is_curved(edge: &Edge) -> bool {
    !edge.is_line()
}

#[test]
fn a_projected_spline_is_the_drawn_one_and_follows_it() {
    let mut pd = wavy_body(&WAVE);
    project(&mut pd, 50, is_curved);
    let built = build(&pd);
    let curve = chain(walked(&built), id(50));
    assert_same(&curve, &drawn(&WAVE));
    assert_eq!(curve.pieces().len(), 3, "its pieces come back as they are");

    let mut moved = WAVE;
    moved[1].1 = 12.0;
    change(
        &mut pd,
        BASE_SKETCH,
        SketchChange::MovePoint {
            id: id(2),
            pos: Point2D::new(moved[1].0, moved[1].1),
        },
    );
    assert_same(&chain(walked(&build(&pd)), id(50)), &drawn(&moved));
}

#[test]
fn a_projected_spline_and_its_chord_share_their_ends() {
    let mut pd = wavy_body(&WAVE);
    project(&mut pd, 50, is_curved);
    project(&mut pd, 51, |e| {
        let flat = |p: occara::geom::Point| p.y().abs() < 1e-6 && p.z().abs() < 1e-6;
        e.is_line()
            && e.endpoints()
                .is_some_and(|(a, b)| flat(a.point()) && flat(b.point()))
    });
    let mirror = SketchPattern {
        sources: vec![id(50)],
        kind: PatternKind::Mirror { axis: X_AXIS },
        mixed_ids: false,
    };
    let built = build(&pd);
    assert!(mirror.can_copy(walked(&built), id(50)));
    let [area] = areas(walked(&built), Plane::XY)[..] else {
        panic!("the two projections bound one area");
    };
    change(
        &mut pd,
        SKETCH,
        SketchChange::SetPattern {
            id: id(PATTERN),
            pattern: mirror,
        },
    );
    let both = areas(walked(&build(&pd)), Plane::XY);
    assert!(both.len() >= 2, "{both:?}");
    for copy in both {
        assert_area(copy, area);
    }
}

#[test]
fn copies_of_a_projected_curve_are_moved_curves() {
    let mut pd = wavy_body(&WAVE);
    project(&mut pd, 50, is_curved);
    let row = PatternRow {
        direction: Y_AXIS,
        count: 2,
        spacing: 20.0,
    };
    let kinds = [
        (
            PatternKind::Mirror { axis: Y_AXIS },
            WAVE.map(|(x, y)| (-x, y)),
        ),
        (
            PatternKind::Linear {
                first: row,
                second: None,
            },
            WAVE.map(|(x, y)| (x, y + 20.0)),
        ),
    ];
    for (kind, expected) in kinds {
        let mut pd = pd.clone();
        change(
            &mut pd,
            SKETCH,
            SketchChange::SetPattern {
                id: id(PATTERN),
                pattern: SketchPattern {
                    sources: vec![id(50)],
                    kind,
                    mixed_ids: false,
                },
            },
        );
        let built = build(&pd);
        let copy = copy_id(id(PATTERN), id(50), 1);
        assert_same(&chain(walked(&built), copy), &drawn(&expected));
        assert!(!walked(&built).is_projected(copy));
        assert!(walked(&built).is_projected(id(50)));
    }
}

#[test]
fn an_offset_takes_a_projected_curve() {
    let mut pd = wavy_body(&WAVE);
    project(&mut pd, 50, is_curved);
    let offset = SketchPattern {
        sources: vec![],
        kind: PatternKind::Offset {
            distance: 1.0,
            right: Vec::new(),
        },
        mixed_ids: false,
    };
    assert!(offset.can_copy(walked(&build(&pd)), id(50)));
}

#[test]
fn a_text_stands_on_the_offset_copy_of_a_projected_curve() {
    let first_copy: fn(Uuid, Uuid, u32) -> Uuid = copy_id;
    for (mixed_ids, copied) in [(false, first_copy), (true, mixed_copy_id)] {
        let text = id(60);
        let mut pd = wavy_body(&WAVE);
        project(&mut pd, 50, is_curved);
        for change_to in [
            SketchChange::SetPattern {
                id: id(PATTERN),
                pattern: SketchPattern {
                    sources: vec![id(50)],
                    kind: PatternKind::Offset {
                        distance: 1.0,
                        right: Vec::new(),
                    },
                    mixed_ids,
                },
            },
            SketchChange::AddEntity {
                id: text,
                entity: SketchEntity::Text(Box::new(SketchText {
                    on: copied(id(PATTERN), id(50), 1),
                    content: "OK".to_owned(),
                    font: SketchFont::default(),
                    height: 3.0,
                    align: TextAlign::Center,
                    stands: TextPlace::OnLine,
                    mirrored: false,
                    turned: false,
                })),
            },
            // A later change to the sketch leaves the text.
            SketchChange::SetText {
                entity: text,
                change: TextChange::Height(4.0),
            },
        ] {
            change(&mut pd, SKETCH, change_to);
        }
        let built = build(&pd);
        let copy = chain(walked(&built), copied(id(PATTERN), id(50), 1));
        let placed = walked(&built)
            .placed_text(text, &NoProject)
            .expect("the letters stand");
        assert_eq!(placed.letters.len(), 2);
        let near = |p: &Point2D| copy.nearest(*p).1 < 4.5;
        assert!(placed.corners.iter().all(near), "{:?}", placed.corners);

        for gone in [
            SketchChange::DeletePattern { id: id(PATTERN) },
            SketchChange::DeleteEntity { id: id(50) },
        ] {
            let mut pd = pd.clone();
            change(&mut pd, SKETCH, gone);
            assert!(walked(&build(&pd)).text(text).is_none());
        }
    }
}

#[test]
fn a_projected_curve_reaches_the_view_from_another_thread() {
    let mut pd = ring(FRAC_PI_2);
    project(&mut pd, 50, inner_rim);
    let model = Arc::new(build(&pd));
    let mut writer = Writer::new();
    let index = writer.model(&model);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.message(&index).expect("the model writes")).expect("it reads back");
    let read = reader.model(index).expect("the model is in it");
    assert_eq!(walked(read), walked(&model));
}

#[test]
fn an_edge_seen_end_on_still_becomes_no_curve() {
    let mut pd = wavy_body(&WAVE);
    let upright = |e: &Edge| {
        e.is_line()
            && e.endpoints()
                .is_some_and(|(a, b)| (a.point().z() - b.point().z()).abs() > 1.0)
    };
    project(&mut pd, 50, upright);
    let built = pd.build();
    let resolved = walked(&built).entity(id(50));
    assert!(resolved.is_none_or(|entity| Chain::of(walked(&built), &entity).is_none()));
}

/// The rim of a cylinder of radius 2 on a plane tilted by 60 degrees about a line at `degrees` to the X axis, where it is an ellipse 2 and 1 wide.
fn tilted_rim(degrees: f64) -> PersistentData {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let points = [(1, 0.0, 0.0), (2, 10.0 * cos, 10.0 * sin)];
    let mut base = sketch_on(Plane::XY, &points, &[(10, 1, 2)]);
    base.construction.push(id(10));
    let circle = SketchEntity::Circle {
        center: id(1),
        radius: 2.0,
    };
    base.entities.push((id(11), circle));
    let mut pd = PersistentData::default();
    add(&mut pd, BASE_SKETCH, ModelingOperation::Sketch(base));
    add(&mut pd, BASE, extrude(BASE_SKETCH, 1.0, ExtrudeMode::Add));
    let kind = DatumKind::Angle {
        axis: Some(Axis {
            reference: AxisRef::SketchLine {
                sketch: id(BASE_SKETCH),
                entity: id(10),
            },
            flip: false,
            oriented: false,
        }),
        angle: 60.0f64.to_radians(),
    };
    add_datum_sketch(
        &mut pd,
        SketchPlane::World(Plane::XY),
        kind,
        Sketch::default(),
    );
    let low = |edge: &Edge| {
        let ends = edge.endpoints();
        edge.circle_axis().is_some() && ends.is_some_and(|(a, _)| a.point().z().abs() < 1e-6)
    };
    project_into(&mut pd, DATUM_SKETCH, 50, low);
    pd
}

/// The long axis passes a quarter turn of the rim on the way, which must not swap its ends.
#[test]
fn a_small_tilt_keeps_the_start_and_the_pieces_of_a_projected_rim() {
    let pieces = |degrees: f64| {
        let mut pd = tilted_rim(degrees);
        let [_, _, center] = projected_point_ids(id(50));
        let built = build(&pd);
        let walked = walked_step(&built, DATUM_SKETCH);
        let pos = walked.point_position(center).expect("it has a center");
        let start = ellipse(walked, id(50)).at(0.0);
        let point = SketchPoint { pos, fixed: false };
        change(
            &mut pd,
            DATUM_SKETCH,
            SketchChange::AddPoint { id: id(60), point },
        );
        let circle = SketchEntity::Circle {
            center: id(60),
            radius: 1.5,
        };
        let entity = SketchChange::AddEntity {
            id: id(61),
            entity: circle,
        };
        change(&mut pd, DATUM_SKETCH, entity);
        let built = build(&pd);
        let frame = built
            .sketch_frames
            .iter()
            .find(|(step, _)| *step == id(DATUM_SKETCH))
            .map(|(_, frame)| frame.clone())
            .expect("the sketch has a plane");
        let world = |p: Point2D| {
            let p = frame.lift(p);
            [p.x(), p.y(), p.z()]
        };
        let profile = build_profile(id(DATUM_SKETCH), walked_step(&built, DATUM_SKETCH));
        let middles: Vec<_> = profile
            .fragments
            .iter()
            .map(|piece| {
                let along = piece.curve.points(256);
                (piece.key, world(along[along.len() / 2]))
            })
            .collect();
        (world(start), middles)
    };
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 0.3);
    let (start, before) = pieces(89.0);
    let (moved, after) = pieces(91.0);
    assert_eq!(before.len(), 8, "both curves are cut four times");
    for ((key, was), (same, is)) in before.iter().zip(&after) {
        assert_eq!(key, same);
        assert!(near(*was, *is), "{key:?} jumps from {was:?} to {is:?}");
    }
    assert!(near(start, moved), "it starts at {start:?} and {moved:?}");
}

/// No line can hang on the end of the long axis, which swaps with the other end as the model turns.
#[test]
fn a_projected_rim_offers_its_center_alone() {
    let built = build(&tilted_rim(30.0));
    let points = walked_step(&built, DATUM_SKETCH).drawn_points();
    let offered: Vec<Uuid> = points.map(|(point, _)| *point).collect();
    let [_, _, center] = projected_point_ids(id(50));
    assert_eq!(offered, [center]);
}

#[test]
fn a_copy_of_a_projected_rim_starts_where_its_source_does() {
    let mut pd = tilted_rim(70.0);
    let pattern = SketchPattern {
        sources: vec![id(50)],
        kind: PatternKind::Linear {
            first: PatternRow {
                direction: X_AXIS,
                count: 2,
                spacing: 10.0,
            },
            second: None,
        },
        mixed_ids: false,
    };
    let pattern = SketchChange::SetPattern {
        id: id(PATTERN),
        pattern,
    };
    change(&mut pd, DATUM_SKETCH, pattern);
    let built = build(&pd);
    let walked = walked_step(&built, DATUM_SKETCH);
    let (source, copy) = (id(50), copy_id(id(PATTERN), id(50), 1));
    let (from, to) = (
        ellipse(walked, source).at(0.0),
        ellipse(walked, copy).at(0.0),
    );
    assert!(
        ellipse(walked, source).start.abs() > 0.1,
        "not at the long axis"
    );
    assert!((to.x - from.x - 10.0).abs() < 1e-9 && (to.y - from.y).abs() < 1e-9);
    assert_eq!(walked.drawn_points().count(), 2, "both centers");
}
