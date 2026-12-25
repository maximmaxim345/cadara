//! Projected edges as sources of the Offset, Mirror, Linear and Circular pattern of a sketch.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use common::{add, rect_sketch};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    projected_point_ids, Plane, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
    SketchPlane, SketchPoint, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_fillet::CornerError;
use modeling_module::operation::sketch_pattern::{
    copy_id, AngleSpread, PatternKind, PatternRow, SketchPattern,
};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::sketch_solve::{drag_pinned, solve_drag, takes_freedom};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use module::DataSection;
use std::f64::consts::PI;
use uuid::Uuid;

const BASE_SKETCH: u128 = 100;
const BASE_EXTRUDE: u128 = 200;
const NOTCH_SKETCH: u128 = 210;
const NOTCH_EXTRUDE: u128 = 220;
const SKETCH: u128 = 300;
const EXTRUDE: u128 = 400;
const PATTERN: u128 = 500;
/// Corners of the base outline, counterclockwise from its lower left one.
const CORNERS: [(f64, f64); 4] = [(0.0, 0.0), (10.0, 0.0), (10.0, 6.0), (0.0, 6.0)];

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn change(pd: &mut PersistentData, step: u128, change: SketchChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(step),
        change: ModelingChange::Sketch(change),
    });
}

fn suppress(pd: &mut PersistentData, step: u128, suppressed: bool) {
    pd.apply(ModelingTransaction::Suppress {
        step_id: id(step),
        suppressed,
    });
}

fn extrude(sketch: u128, depth: f64, regions: RegionSelection) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::NewBody),
        regions,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    })
}

/// A 10 x 6 x 1 plate and an empty sketch on the plane of its bottom.
fn plate() -> PersistentData {
    with_base(rect_sketch(
        SketchPlane::World(Plane::XY),
        1,
        CORNERS[0],
        CORNERS[2],
    ))
}

fn with_base(base: Sketch) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, BASE_SKETCH, ModelingOperation::Sketch(base));
    add(
        &mut pd,
        BASE_EXTRUDE,
        extrude(BASE_SKETCH, 1.0, RegionSelection::All),
    );
    add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(Sketch::default()),
    );
    pd
}

/// Moves the right side of the plate's outline to `x`.
fn widen(pd: &mut PersistentData, x: f64) {
    for (corner, y) in [(2, 0.0), (3, 6.0)] {
        change(
            pd,
            BASE_SKETCH,
            SketchChange::MovePoint {
                id: id(corner),
                pos: Point2D::new(x, y),
            },
        );
    }
}

/// Projects the edges whose ends `takes` accepts, its ids sorted by their middle around the outline.
fn project(pd: &mut PersistentData, takes: impl Fn(&[Point2D]) -> bool) -> Vec<Uuid> {
    let mut stored = Vec::new();
    for edge in pd.build().projectable(id(SKETCH)) {
        let ends: Vec<Point2D> = edge.points.iter().map(|(_, at)| *at).collect();
        if edge.curve.is_some() && takes(&ends) {
            stored.push(edge.id);
            change(
                pd,
                SKETCH,
                SketchChange::AddEntity {
                    id: edge.id,
                    entity: edge.entity,
                },
            );
        }
    }
    stored
}

fn project_outline(pd: &mut PersistentData) -> Vec<Uuid> {
    let sources = project(pd, |_| true);
    assert_eq!(sources.len(), 4);
    sources
}

fn walked(built: &BuiltModel) -> &Sketch {
    &built
        .sketches
        .iter()
        .find(|(step, _)| *step == id(SKETCH))
        .expect("the sketch is walked")
        .1
}

fn stored(pd: &PersistentData) -> &Sketch {
    let ModelingOperation::Sketch(sketch) = &pd
        .steps()
        .iter()
        .find(|step| step.id == id(SKETCH))
        .expect("the fixture adds the sketch")
        .operation
    else {
        panic!("step {SKETCH} is a sketch");
    };
    sketch
}

/// Stores `kind` of `sources`, picked in the sketch as it is shown.
fn pattern(pd: &mut PersistentData, sources: Vec<Uuid>, kind: PatternKind) {
    let built = pd.build();
    let mut pattern = SketchPattern {
        sources,
        kind,
        mixed_ids: false,
    };
    for source in &pattern.sources {
        assert!(pattern.can_copy(walked(&built), *source));
    }
    pattern.resolve_offset_sides(walked(&built), None);
    change(
        pd,
        SKETCH,
        SketchChange::SetPattern {
            id: id(PATTERN),
            pattern,
        },
    );
}

fn offset(pd: &mut PersistentData, sources: Vec<Uuid>, distance: f64) {
    pattern(
        pd,
        sources,
        PatternKind::Offset {
            distance,
            right: Vec::new(),
        },
    );
}

fn row(direction: Uuid, count: u32, spacing: f64) -> PatternRow {
    PatternRow {
        direction,
        count,
        spacing,
    }
}

/// The box around copy `index` of `sources`, after checking that each has its copy.
fn copied_box(built: &BuiltModel, sources: &[Uuid], index: u32) -> [f64; 4] {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let sketch = walked(built);
    let mut around = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for source in sources {
        let copy = sketch
            .entity(copy_id(id(PATTERN), *source, index))
            .expect("every source has its copy");
        for point in copy.points() {
            let at = sketch.point_position(point).expect("a copy has its points");
            around = [
                around[0].min(at.x),
                around[1].min(at.y),
                around[2].max(at.x),
                around[3].max(at.y),
            ];
        }
    }
    around
}

fn assert_box(actual: [f64; 4], expected: [f64; 4]) {
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(a, e)| (a - e).abs() < 1e-6),
        "{actual:?} vs {expected:?}"
    );
}

/// The region holding `at`, as a pick stores it.
fn region_at(pd: &PersistentData, at: (f64, f64)) -> RegionSelection {
    let built = pd.build();
    let profile = build_profile(id(SKETCH), walked(&built));
    let probe = Point2D::new(at.0, at.1);
    let region = profile
        .region_containing(probe)
        .expect("a region is picked there");
    RegionSelection::Regions(vec![RegionRef {
        key: region.key.clone(),
        probe,
        boundary: region.key.boundary.clone(),
        pattern: None,
        accepted: Vec::new(),
    }])
}

/// Adds a circle of `radius` around (5, 3).
fn add_circle(sketch: &mut Sketch, radius: f64) -> Uuid {
    let (center, circle) = (id(60), id(61));
    sketch.apply_change(SketchChange::AddPoint {
        id: center,
        point: SketchPoint {
            pos: Point2D::new(5.0, 3.0),
            fixed: false,
        },
    });
    sketch.apply_change(SketchChange::AddEntity {
        id: circle,
        entity: SketchEntity::Circle { center, radius },
    });
    circle
}

/// A plate with a circle of `radius` around (5, 3) as its outline.
fn disc(radius: f64) -> PersistentData {
    let mut base = Sketch::default();
    add_circle(&mut base, radius);
    with_base(base)
}

#[test]
fn the_offset_of_a_projected_outline_follows_the_model_on_its_side() {
    for distance in [1.0, -1.0] {
        let mut pd = plate();
        let sources = project_outline(&mut pd);
        offset(&mut pd, sources.clone(), distance);
        let around = |x: f64| [-distance, -distance, x + distance, 6.0 + distance];
        assert_box(copied_box(&pd.build(), &sources, 1), around(10.0));
        widen(&mut pd, 14.0);
        assert_box(copied_box(&pd.build(), &sources, 1), around(14.0));
    }
}

#[test]
fn an_extruded_ring_around_a_projected_outline_follows_the_model() {
    for (distance, at) in [(1.0, (-0.5, 3.0)), (-1.0, (0.5, 3.0))] {
        let mut pd = plate();
        let sources = project_outline(&mut pd);
        offset(&mut pd, sources, distance);
        let ring = region_at(&pd, at);
        add(&mut pd, EXTRUDE, extrude(SKETCH, -2.0, ring));
        let volume = |x: f64| {
            let copy = (x + 2.0 * distance) * (6.0 + 2.0 * distance);
            2.0f64.mul_add((copy - 6.0 * x).abs(), 6.0 * x)
        };
        for x in [10.0, 14.0] {
            widen(&mut pd, x);
            let built = pd.build();
            assert!(built.errors.is_empty(), "{:?}", built.errors);
            assert!(built.warnings.is_empty(), "{:?}", built.warnings);
            let mass = built.shape.volume();
            assert!(
                (mass - volume(x)).abs() < 1e-6,
                "distance {distance}, width {x}: {mass}"
            );
        }
    }
}

#[test]
fn the_offset_of_a_projected_circle_follows_its_radius_on_its_side() {
    for distance in [1.0, -1.0] {
        let mut pd = disc(3.0);
        let sources = project(&mut pd, |_| true);
        assert_eq!(sources.len(), 1);
        offset(&mut pd, sources.clone(), distance);
        let radius = |pd: &PersistentData| {
            let built = pd.build();
            assert!(built.errors.is_empty(), "{:?}", built.errors);
            match walked(&built).entity(copy_id(id(PATTERN), sources[0], 1)) {
                Some(SketchEntity::Circle { center, radius }) => {
                    let center = walked(&built).point_position(center).unwrap();
                    assert!(center.distance(Point2D::new(5.0, 3.0)) < 1e-6);
                    radius
                }
                other => panic!("the offset copies the circle: {other:?}"),
            }
        };
        assert!((radius(&pd) - 3.0 - distance).abs() < 1e-6);
        change(
            &mut pd,
            BASE_SKETCH,
            SketchChange::SetCircleRadius {
                id: id(61),
                radius: 4.0,
            },
        );
        assert!((radius(&pd) - 4.0 - distance).abs() < 1e-6);
    }
}

#[test]
fn a_projected_curve_that_turns_from_circle_to_arc_or_back_keeps_its_offset_on_its_side() {
    let circle = id(700);
    let [start, end, center] = projected_point_ids(circle);
    let on = |entity: SketchEntity| {
        let mut sketch = Sketch::default();
        for (point, x, y) in [(center, 0.0, 0.0), (start, 3.0, 0.0), (end, 0.0, 3.0)] {
            sketch.apply_change(SketchChange::AddPoint {
                id: point,
                point: SketchPoint {
                    pos: Point2D::new(x, y),
                    fixed: true,
                },
            });
        }
        sketch.apply_change(SketchChange::AddEntity { id: circle, entity });
        sketch
    };
    let full = on(SketchEntity::Circle {
        center,
        radius: 3.0,
    });
    let arc = on(SketchEntity::Arc { center, start, end });
    for (picked, radius) in [(&full, 4.0), (&arc, 2.0)] {
        let mut pattern = SketchPattern {
            sources: vec![circle],
            kind: PatternKind::Offset {
                distance: 1.0,
                right: Vec::new(),
            },
            mixed_ids: false,
        };
        pattern.resolve_offset_sides(picked, None);
        let copied = |sketch: &Sketch| {
            let mut sketch = sketch.clone();
            sketch.apply_change(SketchChange::SetPattern {
                id: id(PATTERN),
                pattern: pattern.clone(),
            });
            sketch
        };
        assert_eq!(
            copied(&full).entity(copy_id(id(PATTERN), circle, 1)),
            Some(SketchEntity::Circle { center, radius })
        );
        let at = copied(&arc)
            .point_position(copy_id(id(PATTERN), start, 1))
            .expect("the arc's copy has its start");
        assert!(at.distance(Point2D::new(radius, 0.0)) < 1e-9, "{at:?}");
    }
}

#[test]
fn a_projected_line_that_becomes_an_arc_keeps_the_offset_outside_its_outline() {
    let mut outline = Sketch::default();
    for (i, start_at) in CORNERS.into_iter().enumerate() {
        let line = id(700 + i as u128);
        let [start, end, _] = projected_point_ids(line);
        for (point, (x, y)) in [(start, start_at), (end, CORNERS[(i + 1) % 4])] {
            outline.apply_change(SketchChange::AddPoint {
                id: point,
                point: SketchPoint {
                    pos: Point2D::new(x, y),
                    fixed: true,
                },
            });
        }
        outline.apply_change(SketchChange::AddEntity {
            id: line,
            entity: SketchEntity::Line { start, end },
        });
    }
    let mut pattern = SketchPattern {
        sources: (0..4).map(|i| id(700 + i)).collect(),
        kind: PatternKind::Offset {
            distance: 1.0,
            right: Vec::new(),
        },
        mixed_ids: false,
    };
    pattern.resolve_offset_sides(&outline, None);
    // The right side bulges out by half a circle.
    let side = id(701);
    let [start, end, center] = projected_point_ids(side);
    outline.apply_change(SketchChange::DeleteEntity { id: side });
    for (point, y) in [(start, 0.0), (end, 6.0), (center, 3.0)] {
        outline.apply_change(SketchChange::AddPoint {
            id: point,
            point: SketchPoint {
                pos: Point2D::new(10.0, y),
                fixed: true,
            },
        });
    }
    outline.apply_change(SketchChange::AddEntity {
        id: side,
        entity: SketchEntity::Arc { center, start, end },
    });
    outline.apply_change(SketchChange::SetPattern {
        id: id(PATTERN),
        pattern,
    });
    for (point, y) in [(start, -1.0), (end, 7.0)] {
        let at = outline
            .point_position(copy_id(id(PATTERN), point, 1))
            .expect("the arc's copy has its ends");
        assert!(at.distance(Point2D::new(10.0, y)) < 1e-6, "{at:?}");
    }
}

#[test]
fn a_projected_line_the_kernel_turned_around_keeps_the_offset_of_its_chain() {
    // A rebuild may hand over a projected line running the other way.
    let outline = |turned: Option<usize>, closed: bool| {
        let mut sketch = Sketch::default();
        for i in 0..if closed { 4 } else { 3 } {
            let line = id(700 + i as u128);
            let [start, end, _] = projected_point_ids(line);
            let mut ends = [CORNERS[i], CORNERS[(i + 1) % 4]];
            if turned == Some(i) {
                ends.reverse();
            }
            for (point, (x, y)) in [start, end].into_iter().zip(ends) {
                sketch.apply_change(SketchChange::AddPoint {
                    id: point,
                    point: SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: true,
                    },
                });
            }
            sketch.apply_change(SketchChange::AddEntity {
                id: line,
                entity: SketchEntity::Line { start, end },
            });
        }
        sketch
    };
    for closed in [true, false] {
        let sources: Vec<Uuid> = (0..if closed { 4 } else { 3 })
            .map(|i| id(700 + i))
            .collect();
        let mut pattern = SketchPattern {
            sources,
            kind: PatternKind::Offset {
                distance: 1.0,
                right: Vec::new(),
            },
            mixed_ids: false,
        };
        pattern.resolve_offset_sides(&outline(None, closed), None);
        let far_corner = |turned: Option<usize>| {
            let mut sketch = outline(turned, closed);
            sketch.apply_change(SketchChange::SetPattern {
                id: id(PATTERN),
                pattern: pattern.clone(),
            });
            let [start, end, _] = projected_point_ids(id(701));
            let end = if turned == Some(1) { start } else { end };
            sketch
                .point_position(copy_id(id(PATTERN), end, 1))
                .expect("the offset copies the corner")
        };
        let straight = far_corner(None);
        for turned in 0..3 {
            let at = far_corner(Some(turned));
            assert!(
                at.distance(straight) < 1e-9,
                "closed {closed}, line {turned}: {at:?} vs {straight:?}"
            );
        }
    }
}

#[test]
fn mirror_linear_and_circular_copies_of_a_projected_outline_follow_the_model() {
    type BoxAt = fn(f64) -> [f64; 4];
    let cases: [(PatternKind, u32, BoxAt); 3] = [
        (PatternKind::Mirror { axis: Y_AXIS }, 1, |x| {
            [-x, 0.0, 0.0, 6.0]
        }),
        (
            PatternKind::Linear {
                first: row(X_AXIS, 3, 20.0),
                second: None,
            },
            2,
            |x| [40.0, 0.0, 40.0 + x, 6.0],
        ),
        (
            PatternKind::Circular {
                center: modeling_module::operation::sketch::ORIGIN,
                count: 4,
                angle: 2.0 * PI,
                spread: AngleSpread::Total,
            },
            2,
            |x| [-x, -6.0, 0.0, 0.0],
        ),
    ];
    for (kind, index, expected) in cases {
        let mut pd = plate();
        let sources = project_outline(&mut pd);
        pattern(&mut pd, sources.clone(), kind);
        let copies = 4 * stored(&pd).patterns[0].1.kind.instances().len();
        for x in [10.0, 14.0] {
            widen(&mut pd, x);
            let built = pd.build();
            assert_box(copied_box(&built, &sources, index), expected(x));
            let profile = build_profile(id(SKETCH), walked(&built));
            assert!(profile.regions.len() > copies / 4, "the copies close");
        }
    }
}

#[test]
fn a_mirror_about_a_projected_edge_follows_the_model() {
    let mut pd = plate();
    let side = |x: f64| move |ends: &[Point2D]| ends.iter().all(|p| (p.x - x).abs() < 1e-9);
    let left = project(&mut pd, side(0.0));
    let right = project(&mut pd, side(10.0));
    pattern(
        &mut pd,
        left.clone(),
        PatternKind::Mirror { axis: right[0] },
    );
    for x in [10.0, 14.0] {
        widen(&mut pd, x);
        let mirrored = 2.0 * x;
        assert_box(
            copied_box(&pd.build(), &left, 1),
            [mirrored, 0.0, mirrored, 6.0],
        );
    }
}

#[test]
fn projecting_a_corner_later_keeps_the_copies_and_what_is_on_them() {
    let mut pd = plate();
    let sources = project_outline(&mut pd);
    offset(&mut pd, sources.clone(), 1.0);
    let ids = |pd: &PersistentData| -> Vec<Uuid> {
        let built = pd.build();
        let mut ids: Vec<Uuid> = walked(&built)
            .pattern_copies()
            .into_iter()
            .map(|(id, _)| id)
            .filter(|id| walked(&built).point_position(*id).is_some())
            .collect();
        ids.sort_unstable();
        ids
    };
    let before = ids(&pd);
    assert_eq!(before.len(), 8, "both ends of each line");
    let corners = pd.build().projectable(id(SKETCH));
    let ring = region_at(&pd, (-0.5, 3.0));
    add(&mut pd, EXTRUDE, extrude(SKETCH, -2.0, ring));
    let volume = pd.build().shape.volume();
    for corner in corners {
        if corner.curve.is_none() {
            change(
                &mut pd,
                SKETCH,
                SketchChange::AddEntity {
                    id: corner.id,
                    entity: corner.entity,
                },
            );
        }
    }
    assert_eq!(ids(&pd), before);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!((built.shape.volume() - volume).abs() < 1e-6);
}

/// The plate with three sides projected and the right one drawn on their ends, all offset by 1 mm.
fn mixed_chain() -> (PersistentData, Vec<Uuid>) {
    let mut pd = plate();
    let at_right = |p: &Point2D| (p.x - 10.0).abs() < 1e-9;
    let mut sources = project(&mut pd, |ends| !ends.iter().all(at_right));
    assert_eq!(sources.len(), 3);
    let built = pd.build();
    let ends: Vec<Uuid> = sources
        .iter()
        .flat_map(|source| projected_point_ids(*source).into_iter().take(2))
        .filter(|point| {
            walked(&built)
                .point_position(*point)
                .is_some_and(|at| at_right(&at))
        })
        .collect();
    let line = id(70);
    for (n, end) in ends.iter().enumerate() {
        let point = id(60 + n as u128);
        let pos = walked(&built).point_position(*end).unwrap();
        change(
            &mut pd,
            SKETCH,
            SketchChange::AddPoint {
                id: point,
                point: SketchPoint { pos, fixed: false },
            },
        );
        change(
            &mut pd,
            SKETCH,
            SketchChange::AddConstraint {
                id: id(80 + n as u128),
                constraint: SketchConstraint::Coincident { a: point, b: *end },
            },
        );
    }
    change(
        &mut pd,
        SKETCH,
        SketchChange::AddEntity {
            id: line,
            entity: SketchEntity::Line {
                start: id(60),
                end: id(61),
            },
        },
    );
    let built = pd.build();
    let mut chain = walked(&built).connected_chain(line);
    chain.sort_unstable();
    sources.push(line);
    let mut expected = sources.clone();
    expected.sort_unstable();
    assert_eq!(chain, expected);
    offset(&mut pd, sources.clone(), 1.0);
    (pd, sources)
}

#[test]
fn a_chain_of_drawn_and_projected_curves_offsets_as_one_when_the_model_moves() {
    let (mut pd, sources) = mixed_chain();
    for x in [10.0, 14.0, 7.0] {
        widen(&mut pd, x);
        let built = pd.build();
        assert_box(copied_box(&built, &sources, 1), [-1.0, -1.0, x + 1.0, 7.0]);
        let profile = build_profile(id(SKETCH), walked(&built));
        assert_eq!(profile.regions.len(), 2, "the copy closes at width {x}");
    }
}

#[test]
fn what_holds_onto_the_offset_of_a_mixed_chain_follows_the_model() {
    let (mut pd, _) = mixed_chain();
    let corner = copy_id(id(PATTERN), id(60), 1);
    hold_circle(&mut pd, corner);
    for x in [10.0, 14.0, 7.0] {
        widen(&mut pd, x);
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let copy = walked(&built).point_position(corner).unwrap();
        assert!((copy.x - x - 1.0).abs() < 1e-6, "{copy:?}");
        let center = walked(&built).point_position(id(90)).unwrap();
        assert!(center.distance(copy) < 1e-6, "{center:?} is off {copy:?}");
    }
}

#[test]
fn a_lost_projection_takes_its_copy_and_brings_it_back() {
    let mut pd = plate();
    let sources = project_outline(&mut pd);
    offset(&mut pd, sources.clone(), 1.0);
    let corner = copy_id(id(PATTERN), projected_point_ids(sources[0])[0], 1);
    hold_circle(&mut pd, corner);
    let before = pd.build();
    assert!(before.errors.is_empty(), "{:?}", before.errors);
    let kept = stored(&pd).clone();

    suppress(&mut pd, BASE_EXTRUDE, true);
    let lost = pd.build();
    assert!(lost.errors.iter().any(|e| e.step == id(SKETCH)));
    assert!(sources
        .iter()
        .all(|s| walked(&lost).entity(copy_id(id(PATTERN), *s, 1)).is_none()));
    // An edit while the edges are gone leaves the pattern and what holds onto its copies alone.
    change(
        &mut pd,
        SKETCH,
        SketchChange::MovePoint {
            id: id(90),
            pos: Point2D::new(-3.0, -3.0),
        },
    );
    assert_eq!(stored(&pd).patterns, kept.patterns);
    assert_eq!(stored(&pd).constraints, kept.constraints);

    suppress(&mut pd, BASE_EXTRUDE, false);
    let back = pd.build();
    assert_box(copied_box(&back, &sources, 1), [-1.0, -1.0, 11.0, 7.0]);
    assert_eq!(
        walked(&back).point_position(corner),
        walked(&before).point_position(corner)
    );
}

#[test]
fn a_projected_edge_that_splits_takes_its_copy_until_it_is_whole_again() {
    let mut pd = PersistentData::default();
    let plane = SketchPlane::World(Plane::XY);
    for (sketch, step, from, to, mode) in [
        (
            BASE_SKETCH,
            BASE_EXTRUDE,
            CORNERS[0],
            CORNERS[2],
            ExtrudeMode::NewBody,
        ),
        (
            NOTCH_SKETCH,
            NOTCH_EXTRUDE,
            (4.0, -1.0),
            (6.0, 1.0),
            ExtrudeMode::Subtract,
        ),
    ] {
        let outline = rect_sketch(plane.clone(), 1, from, to);
        add(&mut pd, sketch, ModelingOperation::Sketch(outline));
        let ModelingOperation::Extrude(mut cut) = extrude(sketch, 1.0, RegionSelection::All) else {
            panic!("the helper makes an extrude");
        };
        cut.picked_mode = Some(mode);
        add(&mut pd, step, ModelingOperation::Extrude(cut));
    }
    add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(Sketch::default()),
    );
    suppress(&mut pd, NOTCH_EXTRUDE, true);
    let split = project(&mut pd, |ends| ends.iter().all(|p| p.y.abs() < 1e-9));
    assert_eq!(split.len(), 1);
    offset(&mut pd, split.clone(), 1.0);
    let whole = copied_box(&pd.build(), &split, 1);
    let kept = stored(&pd).patterns.clone();

    suppress(&mut pd, NOTCH_EXTRUDE, false);
    let built = pd.build();
    assert!(built.errors.iter().any(|e| e.step == id(SKETCH)));
    assert!(walked(&built)
        .entity(copy_id(id(PATTERN), split[0], 1))
        .is_none());
    assert_eq!(stored(&pd).patterns, kept);

    suppress(&mut pd, NOTCH_EXTRUDE, true);
    assert_box(copied_box(&pd.build(), &split, 1), whole);
}

/// A pattern of each kind that copies a single edge clear of the outline.
fn kinds_of_one_edge() -> [PatternKind; 3] {
    [
        PatternKind::Mirror { axis: Y_AXIS },
        PatternKind::Linear {
            first: row(X_AXIS, 2, 20.0),
            second: None,
        },
        PatternKind::Circular {
            center: modeling_module::operation::sketch::ORIGIN,
            count: 2,
            angle: 2.0 * PI,
            spread: AngleSpread::Total,
        },
    ]
}

/// Runs `check` on the shown sketch and each corner of the copy of one edge of a projected
/// outline, for every edge and kind of pattern, with a circle held on the corner.
fn with_corners_of_single_copies(check: impl Fn(&Sketch, Uuid, &str)) {
    for kind in kinds_of_one_edge() {
        for edge in 0..4 {
            for end in 0..2 {
                let mut pd = plate();
                let source = project_outline(&mut pd)[edge];
                pattern(&mut pd, vec![source], kind.clone());
                let corner = copy_id(id(PATTERN), projected_point_ids(source)[end], 1);
                hold_circle(&mut pd, corner);
                let built = pd.build();
                assert!(built.errors.is_empty(), "{:?}", built.errors);
                check(
                    walked(&built),
                    corner,
                    &format!("{kind:?} of edge {edge}, end {end}"),
                );
            }
        }
    }
}

#[test]
fn a_drag_of_the_copy_of_one_projected_edge_or_what_it_holds_moves_nothing() {
    with_corners_of_single_copies(|sketch, corner, case| {
        for point in [corner, id(90)] {
            let from = sketch.point_position(point).expect("the corner is placed");
            assert!(drag_pinned(sketch, point, &[], &[]), "{case}");
            let target = Point2D::new(from.x + 3.0, from.y + 2.0);
            let solved = solve_drag(sketch, point, target, &[], &[]).expect("the drag solves");
            for (moved, to) in solved.positions {
                let before = sketch.point_position(moved).expect("a point of the sketch");
                assert!(before.distance(to) < 1e-6, "{case}: {before:?} to {to:?}");
            }
        }
    });
}

#[test]
fn a_direction_between_the_copy_of_one_projected_edge_and_the_origin_takes_no_freedom() {
    with_corners_of_single_copies(|sketch, corner, case| {
        let mut sketch = sketch.clone();
        for change in [
            SketchChange::AddPoint {
                id: id(95),
                point: SketchPoint {
                    pos: Point2D::default(),
                    fixed: false,
                },
            },
            SketchChange::AddConstraint {
                id: id(96),
                constraint: SketchConstraint::Coincident {
                    a: id(95),
                    b: modeling_module::operation::sketch::ORIGIN,
                },
            },
            SketchChange::AddEntity {
                id: id(97),
                entity: SketchEntity::Line {
                    start: corner,
                    end: id(95),
                },
            },
        ] {
            sketch.apply_change(change);
        }
        for constraint in [
            SketchConstraint::Horizontal { line: id(97) },
            SketchConstraint::Vertical { line: id(97) },
        ] {
            let add = SketchChange::AddConstraint {
                id: id(98),
                constraint,
            };
            assert_eq!(takes_freedom(&sketch, &add), Some(false), "{case}: {add:?}");
        }
    });
}

/// Draws a circle centered on `point`, its center 90 and its curve 91.
fn hold_circle(pd: &mut PersistentData, point: Uuid) {
    let held = stored(pd).constraints.len();
    for c in [
        SketchChange::AddPoint {
            id: id(90),
            point: SketchPoint {
                pos: Point2D::new(-2.0, -2.0),
                fixed: false,
            },
        },
        SketchChange::AddEntity {
            id: id(91),
            entity: SketchEntity::Circle {
                center: id(90),
                radius: 0.25,
            },
        },
        SketchChange::AddConstraint {
            id: id(92),
            constraint: SketchConstraint::Coincident {
                a: id(90),
                b: point,
            },
        },
    ] {
        change(pd, SKETCH, c);
    }
    assert_eq!(stored(pd).constraints.len(), held + 1, "the copy takes it");
}

/// The copy, in an offset of the outline by 1 mm, of the corner at (10, 6).
fn copied_corner(pd: &PersistentData, sources: &[Uuid]) -> Uuid {
    let built = pd.build();
    sources
        .iter()
        .flat_map(|s| projected_point_ids(*s).into_iter().take(2))
        .map(|p| copy_id(id(PATTERN), p, 1))
        .find(|copy| {
            walked(&built)
                .point_position(*copy)
                .is_some_and(|at| at.distance(Point2D::new(11.0, 7.0)) < 1e-9)
        })
        .expect("the copy has a corner there")
}

#[test]
fn a_constraint_on_a_copy_moves_what_is_drawn_on_it() {
    let mut pd = plate();
    let sources = project_outline(&mut pd);
    offset(&mut pd, sources.clone(), 1.0);
    let corner = copied_corner(&pd, &sources);
    hold_circle(&mut pd, corner);
    for x in [10.0, 14.0] {
        widen(&mut pd, x);
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let center = walked(&built).point_position(id(90)).unwrap();
        assert!(
            center.distance(Point2D::new(x + 1.0, 7.0)) < 1e-6,
            "{center:?}"
        );
    }
}

#[test]
fn a_line_drawn_from_a_copy_follows_it_and_lasts_as_long_as_its_pattern() {
    let mut pd = plate();
    let sources = project_outline(&mut pd);
    offset(&mut pd, sources.clone(), 1.0);
    let corner = copied_corner(&pd, &sources);
    let line = SketchEntity::Line {
        start: corner,
        end: id(90),
    };
    for c in [
        SketchChange::AddPoint {
            id: id(90),
            point: SketchPoint {
                pos: Point2D::new(20.0, 12.0),
                fixed: false,
            },
        },
        SketchChange::AddEntity {
            id: id(91),
            entity: line.clone(),
        },
    ] {
        change(&mut pd, SKETCH, c);
    }
    widen(&mut pd, 14.0);
    suppress(&mut pd, BASE_EXTRUDE, true);
    assert!(walked(&pd.build()).point_position(corner).is_none());
    assert_eq!(stored(&pd).entity(id(91)), Some(line.clone()));
    suppress(&mut pd, BASE_EXTRUDE, false);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(walked(&built).entity(id(91)), Some(line));
    let start = walked(&built).point_position(corner).unwrap();
    assert!(start.distance(Point2D::new(15.0, 7.0)) < 1e-9, "{start:?}");

    change(
        &mut pd,
        SKETCH,
        SketchChange::DeletePattern { id: id(PATTERN) },
    );
    assert_eq!(stored(&pd).entity(id(91)), None);
}

#[test]
fn a_radius_on_a_copy_never_resizes_the_projected_circle() {
    let mut pd = disc(3.0);
    let sources = project(&mut pd, |_| true);
    offset(&mut pd, sources.clone(), 1.0);
    // The solver checks constraints only once something can move.
    change(
        &mut pd,
        SKETCH,
        SketchChange::AddPoint {
            id: id(90),
            point: SketchPoint {
                pos: Point2D::new(20.0, 20.0),
                fixed: false,
            },
        },
    );
    change(
        &mut pd,
        SKETCH,
        SketchChange::AddConstraint {
            id: id(92),
            constraint: SketchConstraint::Radius {
                entity: copy_id(id(PATTERN), sources[0], 1),
                value: 6.0,
            },
        },
    );
    assert_eq!(stored(&pd).constraints.len(), 1);
    let built = pd.build();
    assert!(built.errors.iter().any(|e| e.step == id(SKETCH)));
    let radius = |entity: Uuid| match walked(&built).entity(entity) {
        Some(SketchEntity::Circle { radius, .. }) => radius,
        other => panic!("a circle: {other:?}"),
    };
    assert!((radius(sources[0]) - 3.0).abs() < 1e-6);
    assert!((radius(copy_id(id(PATTERN), sources[0], 1)) - 4.0).abs() < 1e-6);
}

#[test]
fn a_polygon_centered_on_a_copy_of_a_projected_corner_follows_the_model() {
    let mut pd = plate();
    let sources = project_outline(&mut pd);
    pattern(
        &mut pd,
        sources.clone(),
        PatternKind::Linear {
            first: row(X_AXIS, 2, 20.0),
            second: None,
        },
    );
    let built = pd.build();
    let far = sources
        .iter()
        .flat_map(|s| projected_point_ids(*s).into_iter().take(2))
        .map(|p| copy_id(id(PATTERN), p, 1))
        .find(|copy| {
            walked(&built)
                .point_position(*copy)
                .is_some_and(|at| at.distance(Point2D::new(30.0, 6.0)) < 1e-9)
        })
        .expect("the copy has a corner there");
    change(
        &mut pd,
        SKETCH,
        SketchChange::AddPoint {
            id: polygon_part(id(600), PolygonPart::Corner(0)),
            point: SketchPoint {
                pos: Point2D::new(31.0, 6.0),
                fixed: false,
            },
        },
    );
    change(
        &mut pd,
        SKETCH,
        SketchChange::SetPolygon {
            id: id(600),
            polygon: SketchPolygon {
                center: far,
                sides: 6,
                fit: PolygonFit::Inscribed,
            },
        },
    );
    widen(&mut pd, 14.0);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(
        walked(&built).point_position(far).map(|p| p.x.round()),
        Some(34.0)
    );
    let circles = walked(&built)
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, SketchEntity::Circle { center, .. } if *center == far))
        .count();
    assert_eq!(circles, 1);
}

#[test]
fn deleting_a_projected_source_takes_its_copy_and_what_holds_onto_it() {
    let mut pd = plate();
    let sources = project_outline(&mut pd);
    offset(&mut pd, sources.clone(), 1.0);
    hold_circle(
        &mut pd,
        copy_id(id(PATTERN), projected_point_ids(sources[0])[0], 1),
    );
    change(
        &mut pd,
        SKETCH,
        SketchChange::DeleteEntity { id: sources[0] },
    );
    assert!(stored(&pd).constraints.is_empty());
    assert_eq!(stored(&pd).patterns[0].1.sources, sources[1..]);
    let built = pd.build();
    copied_box(&built, &sources[1..], 1);
    for source in &sources[1..] {
        change(&mut pd, SKETCH, SketchChange::DeleteEntity { id: *source });
    }
    assert!(stored(&pd).patterns.is_empty());
}

#[test]
fn copies_of_a_projected_construction_edge_are_construction() {
    let mut pd = plate();
    let sources = project_outline(&mut pd);
    offset(&mut pd, sources.clone(), 1.0);
    for source in &sources {
        change(
            &mut pd,
            SKETCH,
            SketchChange::SetConstruction {
                id: *source,
                construction: true,
            },
        );
    }
    let built = pd.build();
    assert_box(copied_box(&built, &sources, 1), [-1.0, -1.0, 11.0, 7.0]);
    for source in &sources {
        let copy = copy_id(id(PATTERN), *source, 1);
        assert!(walked(&built).construction.contains(&copy));
    }
    let profile = build_profile(id(SKETCH), walked(&built));
    assert!(profile.regions.is_empty());
}

#[test]
fn an_offset_too_large_for_a_projected_edge_names_it() {
    let mut pd = plate();
    let sources = project_outline(&mut pd);
    offset(&mut pd, sources, -2.0);
    assert_eq!(
        walked(&pd.build()).offset_too_large(id(PATTERN)),
        None,
        "it fits"
    );
    offset_again(&mut pd, -3.5);
    let built = pd.build();
    assert!(walked(&built).offset_too_large(id(PATTERN)).is_some());
    assert!(built.warnings.iter().any(|w| w.step == id(SKETCH)));
}

/// Gives the stored offset `distance`.
fn offset_again(pd: &mut PersistentData, distance: f64) {
    let mut pattern = stored(pd).patterns[0].1.clone();
    let PatternKind::Offset { distance: held, .. } = &mut pattern.kind else {
        panic!("the pattern is an offset");
    };
    *held = distance;
    change(
        pd,
        SKETCH,
        SketchChange::SetPattern {
            id: id(PATTERN),
            pattern,
        },
    );
}

#[test]
fn the_wall_an_offset_draws_beside_a_projected_outline_fills_by_default() {
    for (distance, probe) in [(1.0, (-0.5, 3.0)), (-1.0, (0.5, 3.0))] {
        let mut pd = plate();
        let sources = project_outline(&mut pd);
        offset(&mut pd, sources, distance);
        change(
            &mut pd,
            SKETCH,
            SketchChange::AddPoint {
                id: id(90),
                point: SketchPoint {
                    pos: Point2D::new(30.0, 3.0),
                    fixed: false,
                },
            },
        );
        change(
            &mut pd,
            SKETCH,
            SketchChange::AddEntity {
                id: id(91),
                entity: SketchEntity::Circle {
                    center: id(90),
                    radius: 1.0,
                },
            },
        );
        let built = pd.build();
        let profile = build_profile(id(SKETCH), walked(&built));
        let filled = profile.drawn_filled_regions(walked(&built));
        let holds = |x: f64, y: f64| {
            let region = profile.region_containing(Point2D::new(x, y)).unwrap();
            filled.iter().any(|f| f.key == region.key)
        };
        assert!(holds(probe.0, probe.1), "the wall at {distance}");
        assert!(holds(30.0, 3.0), "the drawn circle beside it");
    }
}

/// Asserts that Finish and extrude picks exactly the regions at `points`.
fn assert_picks(pd: &PersistentData, points: &[(f64, f64)], case: &str) {
    let built = pd.build();
    let sketch = walked(&built);
    let profile = build_profile(id(SKETCH), sketch);
    let picked: Vec<_> = profile
        .drawn_filled_regions(sketch)
        .into_iter()
        .map(|region| &region.key)
        .collect();
    assert_eq!(picked.len(), points.len(), "{case}");
    for (x, y) in points {
        let region = profile.region_containing(Point2D::new(*x, *y));
        let region = region.expect("the point lies in a region");
        assert!(picked.contains(&&region.key), "{case}: ({x}, {y})");
    }
}

#[test]
fn an_offset_circle_or_rectangle_fills_alike_drawn_or_projected() {
    // Inside the source around (5, 3), and in the walls at 2 to 3 and 3 to 4 from it.
    let (inside, inner, outer) = ((5.0, 3.0), (7.5, 3.0), (8.5, 3.0));

    let plane = SketchPlane::World(Plane::XY);
    let mut round = Sketch::default();
    add_circle(&mut round, 2.0);
    let mut hole = PersistentData::default();
    for (sketch, step, outline, mode) in [
        (
            BASE_SKETCH,
            BASE_EXTRUDE,
            rect_sketch(plane, 1, CORNERS[0], CORNERS[2]),
            ExtrudeMode::NewBody,
        ),
        (NOTCH_SKETCH, NOTCH_EXTRUDE, round, ExtrudeMode::Subtract),
    ] {
        add(&mut hole, sketch, ModelingOperation::Sketch(outline));
        let ModelingOperation::Extrude(mut cut) = extrude(sketch, 1.0, RegionSelection::All) else {
            panic!("the helper makes an extrude");
        };
        cut.picked_mode = Some(mode);
        add(&mut hole, step, ModelingOperation::Extrude(cut));
    }
    add(
        &mut hole,
        SKETCH,
        ModelingOperation::Sketch(Sketch::default()),
    );
    let edge = project(&mut hole, |points| points.len() == 1);
    assert_eq!(edge.len(), 1, "the edge of the hole");
    offset(&mut hole, edge, 1.0);
    assert_picks(&hole, &[inside, inner], "the edge of a hole, outward");

    let mut drawn = PersistentData::default();
    let mut circle = Sketch::default();
    let source = add_circle(&mut circle, 3.0);
    add(&mut drawn, SKETCH, ModelingOperation::Sketch(circle));
    offset(&mut drawn, vec![source], 1.0);
    assert_picks(&drawn, &[inside, outer], "a drawn circle, outward");

    let mut rectangle = plate();
    let sides = project_outline(&mut rectangle);
    offset(&mut rectangle, sides, 3.0);
    assert_picks(&rectangle, &[inside, (-1.5, 3.0)], "a rectangle, outward");

    for (distance, picks) in [(1.0, &[inside, outer][..]), (-1.0, &[inner][..])] {
        let mut round = disc(3.0);
        let edge = project(&mut round, |_| true);
        offset(&mut round, edge, distance);
        assert_picks(&round, picks, &format!("a round plate, {distance} mm"));
    }
}

#[test]
fn a_copy_of_a_projected_curve_is_not_projected() {
    let kinds = [
        PatternKind::Offset {
            distance: 1.0,
            right: Vec::new(),
        },
        PatternKind::Mirror { axis: Y_AXIS },
        PatternKind::Linear {
            first: row(X_AXIS, 2, 20.0),
            second: None,
        },
    ];
    for base in [plate(), disc(3.0)] {
        for kind in &kinds {
            let mut pd = base.clone();
            let sources = project(&mut pd, |_| true);
            pattern(&mut pd, sources.clone(), kind.clone());
            let built = pd.build();
            let sketch = walked(&built);
            for source in sources {
                let copy = copy_id(id(PATTERN), source, 1);
                assert!(sketch.entity(copy).is_some(), "{kind:?}");
                assert!(sketch.is_projected(source), "{kind:?}");
                assert!(!sketch.is_projected(copy), "{kind:?}");
            }
        }
    }
}

#[test]
fn a_curve_along_all_of_a_projected_edge_takes_its_picks() {
    let (pd, sources) = mixed_chain();
    let built = pd.build();
    let mut sketch = walked(&built).clone();
    assert!(sources.iter().all(|s| sketch.coverings().of(*s).is_none()));
    for (n, (x, y)) in [
        (95, (0.0, 0.0)),
        (96, (12.0, 0.0)),
        (97, (5.0, 6.0)),
        (98, (0.0, 6.0)),
    ] {
        sketch.apply_change(SketchChange::AddPoint {
            id: id(n),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        });
    }
    for (n, start, end) in [(105, 95, 96), (106, 97, 98)] {
        sketch.apply_change(SketchChange::AddEntity {
            id: id(n),
            entity: SketchEntity::Line {
                start: id(start),
                end: id(end),
            },
        });
    }
    let covering: Vec<Uuid> = sources
        .iter()
        .filter_map(|s| sketch.coverings().of(*s))
        .collect();
    assert_eq!(
        covering,
        [id(105)],
        "over the bottom edge, not the half of the top one"
    );
}

#[test]
fn the_first_of_two_projections_of_one_edge_takes_its_picks() {
    let mut pd = plate();
    let first = project_outline(&mut pd);
    for (n, source) in first.iter().enumerate() {
        let entity = stored(&pd).entities[n].1.clone();
        assert_eq!(stored(&pd).entities[n].0, *source);
        change(
            &mut pd,
            SKETCH,
            SketchChange::AddEntity {
                id: id(800 + n as u128),
                entity,
            },
        );
    }
    let built = pd.build();
    for (n, source) in first.iter().enumerate() {
        assert_eq!(walked(&built).coverings().of(*source), None);
        assert_eq!(
            walked(&built).coverings().of(id(800 + n as u128)),
            Some(*source)
        );
    }
}

/// Checks that both ways to pick a corner of the copies of `sources` name their pattern.
fn assert_corners_name_the_pattern(pd: &PersistentData, sources: &[Uuid], index: u32) {
    let built = pd.build();
    let sketch = walked(&built);
    let copies: Vec<Uuid> = sources
        .iter()
        .map(|source| copy_id(id(PATTERN), *source, index))
        .collect();
    let ends = |copy: &Uuid| match sketch.entity(*copy) {
        Some(SketchEntity::Line { start, end }) => [start, end],
        other => panic!("the copy is a line, not {other:?}"),
    };
    for end in copies.iter().flat_map(ends) {
        assert_eq!(
            sketch.corner_at(end),
            Err(CornerError::ProjectedPattern(id(PATTERN))),
            "{end}"
        );
    }
    let picked = copies.iter().enumerate().flat_map(|(n, a)| {
        copies[n + 1..]
            .iter()
            .map(move |b| sketch.corner_of(*a, *b))
    });
    let (corners, apart): (Vec<_>, Vec<_>) =
        picked.partition(|corner| *corner == Err(CornerError::ProjectedPattern(id(PATTERN))));
    assert_eq!(corners.len(), 4);
    assert_eq!(apart, vec![Err(CornerError::NotACorner); 2]);
}

#[test]
fn a_corner_of_copies_of_projected_edges_names_the_pattern_that_owns_it() {
    let offset_kind = PatternKind::Offset {
        distance: 1.0,
        right: Vec::new(),
    };
    for kind in kinds_of_one_edge().into_iter().chain([offset_kind]) {
        let mut pd = plate();
        let sources = project_outline(&mut pd);
        pattern(&mut pd, sources.clone(), kind);
        assert_corners_name_the_pattern(&pd, &sources, 1);
    }
}

#[test]
fn the_open_end_of_the_copy_of_one_projected_edge_is_no_corner() {
    let mut pd = plate();
    let source = project_outline(&mut pd)[0];
    offset(&mut pd, vec![source], 1.0);
    for point in projected_point_ids(source).into_iter().take(2) {
        let end = copy_id(id(PATTERN), point, 1);
        assert_eq!(
            walked(&pd.build()).corner_at(end),
            Err(CornerError::NotACorner)
        );
    }
}
