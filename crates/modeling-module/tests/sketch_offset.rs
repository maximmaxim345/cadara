// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
    Y_AXIS,
};
use modeling_module::operation::sketch_edit::{extend_changes, trim_changes};
use modeling_module::operation::sketch_pattern::{
    mixed_copy_id, PatternKind, PatternRow, SketchPattern,
};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::sketch_solve::{converged_moves, solve_sketch};
use modeling_module::operation::Operation;
use modeling_module::profile::{build_profile, Profile, ProfileRegion};
use uuid::Uuid;

const OFFSET: u128 = 100;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn add_point(sketch: &mut Sketch, n: u128, x: f64, y: f64) {
    sketch.apply_change(SketchChange::AddPoint {
        id: id(n),
        point: SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    });
}

fn add_line(sketch: &mut Sketch, n: u128, start: u128, end: u128) {
    sketch.apply_change(SketchChange::AddEntity {
        id: id(n),
        entity: SketchEntity::Line {
            start: id(start),
            end: id(end),
        },
    });
}

/// A 10 x 6 rectangle from the origin, corners 1 to 4 and lines 11 to 14, run counterclockwise or not.
fn rectangle(counterclockwise: bool) -> Sketch {
    let mut sketch = Sketch::default();
    for (n, (x, y)) in [(0.0, 0.0), (10.0, 0.0), (10.0, 6.0), (0.0, 6.0)]
        .into_iter()
        .enumerate()
    {
        add_point(&mut sketch, 1 + n as u128, x, y);
    }
    for i in 0..4u128 {
        let (a, b) = (1 + i, 1 + (i + 1) % 4);
        let (start, end) = if counterclockwise { (a, b) } else { (b, a) };
        add_line(&mut sketch, 11 + i, start, end);
    }
    sketch
}

fn offset(sketch: &mut Sketch, sources: Vec<Uuid>, distance: f64) {
    offset_as(sketch, OFFSET, sources, distance);
}

fn offset_as(sketch: &mut Sketch, pattern_id: u128, sources: Vec<Uuid>, distance: f64) {
    let mut pattern = SketchPattern::new(
        sources,
        PatternKind::Offset {
            distance,
            right: Vec::new(),
        },
    );
    pattern.resolve_offset_sides(sketch, None);
    sketch.apply_change(SketchChange::SetPattern {
        id: id(pattern_id),
        pattern,
    });
}

fn copy_of(sketch: &Sketch, point: u128) -> Point2D {
    sketch
        .point_position(mixed_copy_id(id(OFFSET), id(point), 1))
        .expect("the offset copies every end point")
}

fn near(a: Point2D, x: f64, y: f64) -> bool {
    a.distance(Point2D::new(x, y)) < 1e-9
}

#[test]
fn positive_distance_grows_a_rectangle_with_sharp_corners_whichever_way_it_runs() {
    for counterclockwise in [true, false] {
        let mut sketch = rectangle(counterclockwise);
        let before = solve_sketch(&sketch, None).state;
        offset(&mut sketch, (11..15).map(id).collect(), 2.0);
        assert!(near(copy_of(&sketch, 1), -2.0, -2.0));
        assert!(near(copy_of(&sketch, 3), 12.0, 8.0));
        assert_eq!(solve_sketch(&sketch, None).state, before);
    }
}

#[test]
fn a_positive_offset_grows_an_arc_even_when_its_chords_reverse_the_chain() {
    for reverse in [false, true] {
        let mut sketch = Sketch::default();
        add_point(&mut sketch, 1, 10.0, 0.0);
        add_point(&mut sketch, 2, -10.0, 0.0);
        add_point(&mut sketch, 3, -7.0, 6.0);
        add_point(&mut sketch, 4, 7.0, 6.0);
        add_point(&mut sketch, 5, 0.0, 0.0);
        sketch.apply_change(SketchChange::AddEntity {
            id: id(11),
            entity: SketchEntity::Arc {
                center: id(5),
                start: id(1),
                end: id(2),
            },
        });
        add_line(&mut sketch, 12, 2, 3);
        add_line(&mut sketch, 13, 3, 4);
        add_line(&mut sketch, 14, 1, 4);
        // The first source sets the traversal direction.
        let mut sources: Vec<_> = (11..15).map(id).collect();
        if reverse {
            sources.reverse();
        }
        offset(&mut sketch, sources, 0.1);
        for end in [1, 2] {
            let radius = copy_of(&sketch, end).distance(Point2D::new(0.0, 0.0));
            assert!((radius - 10.1).abs() < 1e-9, "reverse {reverse}, {radius}");
        }
    }
}

#[test]
fn deleting_a_side_of_a_closed_chain_keeps_the_copies_outside() {
    let mut sketch = rectangle(true);
    offset(&mut sketch, (11..15).map(id).collect(), 2.0);
    sketch.apply_change(SketchChange::DeleteEntity { id: id(14) });
    assert!(near(copy_of(&sketch, 2), 12.0, -2.0));
    assert!(near(copy_of(&sketch, 1), 0.0, -2.0));
}

#[test]
fn a_dimension_on_a_copy_resizes_the_source() {
    let mut sketch = rectangle(true);
    for (n, constraint) in [
        SketchConstraint::Horizontal { line: id(11) },
        SketchConstraint::Vertical { line: id(12) },
        SketchConstraint::Horizontal { line: id(13) },
        SketchConstraint::Vertical { line: id(14) },
    ]
    .into_iter()
    .enumerate()
    {
        sketch.apply_change(SketchChange::AddConstraint {
            id: id(40 + n as u128),
            constraint,
        });
    }
    offset(&mut sketch, (11..15).map(id).collect(), 2.0);
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(50),
        constraint: SketchConstraint::Distance {
            a: mixed_copy_id(id(OFFSET), id(1), 1),
            b: mixed_copy_id(id(OFFSET), id(2), 1),
            value: 20.0,
            axis: DistanceAxis::Horizontal,
        },
    });
    for change in converged_moves(&sketch) {
        sketch.apply_change(change);
    }
    let width = sketch.point_position(id(2)).unwrap().x - sketch.point_position(id(1)).unwrap().x;
    assert!((width - 16.0).abs() < 1e-6, "width {width}");
}

#[test]
fn a_circle_copy_follows_its_source_radius() {
    let mut sketch = Sketch::default();
    add_point(&mut sketch, 1, 0.0, 0.0);
    sketch.apply_change(SketchChange::AddEntity {
        id: id(11),
        entity: SketchEntity::Circle {
            center: id(1),
            radius: 5.0,
        },
    });
    offset(&mut sketch, vec![id(11)], 2.0);
    sketch.apply_change(SketchChange::SetCircleRadius {
        id: id(11),
        radius: 3.0,
    });
    let Some(SketchEntity::Circle { center, radius }) =
        sketch.entity(mixed_copy_id(id(OFFSET), id(11), 1))
    else {
        panic!("the offset copies the circle");
    };
    assert_eq!(center, id(1));
    assert!((radius - 5.0).abs() < 1e-12);
}

#[test]
fn a_tangent_chain_offset_toward_an_arc_center_shrinks_the_arc_and_stays_joined() {
    let mut sketch = Sketch::default();
    for (n, (x, y)) in [
        (1, (0.0, 0.0)),
        (2, (10.0, 0.0)),
        (3, (10.0, 5.0)),
        (4, (15.0, 5.0)),
        (5, (15.0, 15.0)),
    ] {
        add_point(&mut sketch, n, x, y);
    }
    add_line(&mut sketch, 11, 1, 2);
    sketch.apply_change(SketchChange::AddEntity {
        id: id(12),
        entity: SketchEntity::Arc {
            center: id(3),
            start: id(2),
            end: id(4),
        },
    });
    add_line(&mut sketch, 13, 4, 5);
    offset(&mut sketch, vec![id(11), id(12), id(13)], 1.0);
    assert!(near(copy_of(&sketch, 2), 10.0, 1.0));
    assert!(near(copy_of(&sketch, 4), 14.0, 5.0));
    assert!(near(copy_of(&sketch, 5), 14.0, 15.0));
    assert_eq!(sketch.offset_too_large(id(OFFSET)), None);
}

#[test]
fn an_inward_distance_past_half_the_height_is_too_large() {
    let mut sketch = rectangle(true);
    offset(&mut sketch, (11..15).map(id).collect(), -2.0);
    assert_eq!(sketch.offset_too_large(id(OFFSET)), None);
    offset(&mut sketch, (11..15).map(id).collect(), -4.0);
    assert!(sketch.offset_too_large(id(OFFSET)).is_some());
}

#[test]
fn a_mirror_has_no_offset_span() {
    let mut sketch = rectangle(true);
    sketch.apply_change(SketchChange::SetPattern {
        id: id(OFFSET),
        pattern: SketchPattern::new(vec![id(12)], PatternKind::Mirror { axis: Y_AXIS }),
    });
    assert!(sketch
        .entity(mixed_copy_id(id(OFFSET), id(12), 1))
        .is_some());
    assert_eq!(sketch.offset_span(id(OFFSET)), None);
}

#[test]
fn the_offset_span_sits_on_the_top_source_whatever_the_pick_order() {
    for first in 11..15u128 {
        let mut sketch = rectangle(true);
        let sources = (0..4).map(|k| id(11 + (first - 11 + k) % 4)).collect();
        offset(&mut sketch, sources, 2.0);
        let (from, to) = sketch.offset_span(id(OFFSET)).unwrap();
        assert!(
            near(from, 5.0, 6.0) && near(to, 5.0, 8.0),
            "picked from {first}"
        );
    }
}

fn add_arc(sketch: &mut Sketch, n: u128, center: u128, start: u128, end: u128) {
    sketch.apply_change(SketchChange::AddEntity {
        id: id(n),
        entity: SketchEntity::Arc {
            center: id(center),
            start: id(start),
            end: id(end),
        },
    });
}

fn edit(sketch: &mut Sketch, changes: Option<Vec<SketchChange>>) {
    for change in changes.expect("the edit applies") {
        sketch.apply_change(change);
    }
}

fn trim(sketch: &mut Sketch, entity: u128, x: f64, y: f64) {
    let mut next = 500u128;
    let changes = trim_changes(sketch, id(entity), Point2D::new(x, y), || {
        next += 1;
        id(next)
    });
    edit(sketch, changes);
}

/// The distances from `center` of both ends of the copy of `source`.
fn copy_radii(sketch: &Sketch, source: u128, center: Point2D) -> Vec<f64> {
    let copy = sketch
        .entity(mixed_copy_id(id(OFFSET), id(source), 1))
        .expect("the offset copies the curve");
    copy.points()
        .into_iter()
        .filter_map(|p| sketch.point_position(p))
        .filter(|p| p.distance(center) > 1e-9)
        .map(|p| p.distance(center))
        .collect()
}

#[test]
fn trimming_a_source_circle_keeps_its_copy_outside() {
    let mut sketch = Sketch::default();
    add_point(&mut sketch, 1, 0.0, 0.0);
    add_point(&mut sketch, 2, -20.0, 0.0);
    add_point(&mut sketch, 3, 20.0, 0.0);
    sketch.apply_change(SketchChange::AddEntity {
        id: id(11),
        entity: SketchEntity::Circle {
            center: id(1),
            radius: 10.0,
        },
    });
    add_line(&mut sketch, 12, 2, 3);
    offset(&mut sketch, vec![id(11)], 4.0);
    trim(&mut sketch, 11, 0.0, -10.0);
    assert!(matches!(
        sketch.entity(id(11)),
        Some(SketchEntity::Arc { .. })
    ));
    let radii = copy_radii(&sketch, 11, Point2D::new(0.0, 0.0));
    assert_eq!(radii.len(), 2);
    assert!(radii.iter().all(|r| (r - 14.0).abs() < 1e-9), "{radii:?}");
}

#[test]
fn trimming_and_extending_a_source_line_keeps_its_copy_side() {
    let mut sketch = Sketch::default();
    for (n, (x, y)) in [
        (1, (0.0, 0.0)),
        (2, (10.0, 0.0)),
        (3, (5.0, -5.0)),
        (4, (5.0, 5.0)),
        (5, (-5.0, -5.0)),
        (6, (-5.0, 5.0)),
    ] {
        add_point(&mut sketch, n, x, y);
    }
    add_line(&mut sketch, 11, 1, 2);
    add_line(&mut sketch, 12, 3, 4);
    add_line(&mut sketch, 13, 5, 6);
    offset(&mut sketch, vec![id(11)], 2.0);
    trim(&mut sketch, 11, 8.0, 0.0);
    let changes = extend_changes(&sketch, id(11), id(1), Uuid::new_v4);
    edit(&mut sketch, changes);
    let Some(SketchEntity::Line { start, end }) =
        sketch.entity(mixed_copy_id(id(OFFSET), id(11), 1))
    else {
        panic!("the offset copies the line");
    };
    let (a, b) = (
        sketch.point_position(start).unwrap(),
        sketch.point_position(end).unwrap(),
    );
    assert!(near(a, -5.0, 2.0), "{a:?}");
    assert!(near(b, 5.0, 2.0), "{b:?}");
}

#[test]
fn trimming_a_source_arc_keeps_its_copy_side() {
    let mut sketch = Sketch::default();
    add_point(&mut sketch, 1, 0.0, 0.0);
    add_point(&mut sketch, 2, 10.0, 0.0);
    add_point(&mut sketch, 3, 0.0, 10.0);
    add_point(&mut sketch, 4, 20.0, 20.0);
    add_arc(&mut sketch, 11, 1, 2, 3);
    add_line(&mut sketch, 12, 1, 4);
    offset(&mut sketch, vec![id(11)], 2.0);
    let before = copy_radii(&sketch, 11, Point2D::new(0.0, 0.0));
    trim(&mut sketch, 11, 1.0, 9.9);
    let after = copy_radii(&sketch, 11, Point2D::new(0.0, 0.0));
    assert!(
        before.iter().chain(&after).all(|r| (r - 8.0).abs() < 1e-9),
        "{after:?}"
    );
}

const POLYGON: u128 = 77;

fn hexagon_offset(distance: f64) -> Sketch {
    let mut sketch = Sketch::default();
    let part = |p| polygon_part(id(POLYGON), p);
    sketch.apply_change(SketchChange::AddPoint {
        id: part(PolygonPart::Center),
        point: SketchPoint {
            pos: Point2D::new(0.0, 0.0),
            fixed: false,
        },
    });
    sketch.apply_change(SketchChange::AddPoint {
        id: part(PolygonPart::Corner(0)),
        point: SketchPoint {
            pos: Point2D::new(20.0, 0.0),
            fixed: false,
        },
    });
    sketch.apply_change(SketchChange::SetPolygon {
        id: id(POLYGON),
        polygon: SketchPolygon {
            center: part(PolygonPart::Center),
            sides: 6,
            fit: PolygonFit::Inscribed,
        },
    });
    let sides = (0..6).map(|k| part(PolygonPart::Side(k))).collect();
    offset(&mut sketch, sides, distance);
    sketch
}

/// How far the copy of corner `k` of the polygon lies from `center`.
fn polygon_copy_radius(sketch: &Sketch, k: u32, center: Point2D) -> f64 {
    sketch
        .point_position(mixed_copy_id(
            id(OFFSET),
            polygon_part(id(POLYGON), PolygonPart::Corner(k)),
            1,
        ))
        .expect("the offset copies every corner")
        .distance(center)
}

#[test]
fn an_offset_of_a_whole_polygon_follows_its_side_count_outside() {
    let mut sketch = hexagon_offset(2.0);
    let mut polygon = *sketch.polygon(id(POLYGON)).unwrap();
    polygon.sides = 8;
    sketch.apply_change(SketchChange::SetPolygon {
        id: id(POLYGON),
        polygon,
    });
    let sources = &sketch.pattern(id(OFFSET)).unwrap().sources;
    assert_eq!(sources.len(), 8);
    // A corner of a regular octagon's copy lies the distance over the cosine of half its corner turn farther out.
    let expected = 20.0 + 2.0 / (std::f64::consts::PI / 8.0).cos();
    for k in 0..8 {
        let radius = polygon_copy_radius(&sketch, k, Point2D::new(0.0, 0.0));
        assert!((radius - expected).abs() < 1e-9, "corner {k}: {radius}");
    }
}

#[test]
fn moving_a_polygon_center_carries_the_copies_of_its_sides() {
    let mut sketch = hexagon_offset(-2.0);
    sketch.apply_change(SketchChange::MovePoint {
        id: polygon_part(id(POLYGON), PolygonPart::Center),
        pos: Point2D::new(5.0, 0.0),
    });
    let expected = 15.0 - 2.0 / (std::f64::consts::PI / 6.0).cos();
    for k in 0..6 {
        let radius = polygon_copy_radius(&sketch, k, Point2D::new(5.0, 0.0));
        assert!((radius - expected).abs() < 1e-9, "corner {k}: {radius}");
    }
}

#[test]
fn resolving_sides_again_keeps_the_side_of_curves_picked_before() {
    let mut sketch = rectangle(true);
    sketch.apply_change(SketchChange::DeleteEntity { id: id(14) });
    let mut first = SketchPattern::new(
        vec![id(11), id(12), id(13)],
        PatternKind::Offset {
            distance: 1.0,
            right: Vec::new(),
        },
    );
    first.resolve_offset_sides(&sketch, None);
    let mut more = first.clone();
    add_line(&mut sketch, 15, 4, 1);
    more.sources.push(id(15));
    more.resolve_offset_sides(&sketch, Some(&first));
    let (PatternKind::Offset { right: before, .. }, PatternKind::Offset { right: after, .. }) =
        (&first.kind, &more.kind)
    else {
        unreachable!("both are offsets");
    };
    for kept in [id(11), id(12), id(13)] {
        assert_eq!(before.contains(&kept), after.contains(&kept));
    }
}

#[test]
fn a_distance_at_an_arc_radius_within_solver_noise_is_too_large() {
    let mut sketch = Sketch::default();
    add_point(&mut sketch, 1, 0.0, 0.0);
    add_point(&mut sketch, 2, 10.0, 0.0);
    add_point(&mut sketch, 3, 10.0, 12.5);
    add_point(&mut sketch, 4, 22.5, 12.5);
    add_line(&mut sketch, 11, 1, 2);
    add_arc(&mut sketch, 12, 3, 2, 4);
    offset(&mut sketch, vec![id(11), id(12)], 12.5 - 1e-8);
    assert!(sketch.offset_too_large(id(OFFSET)).is_some());
}

#[test]
fn a_corner_whose_copies_miss_is_too_large() {
    let mut sketch = Sketch::default();
    add_point(&mut sketch, 1, 0.0, 0.0);
    add_point(&mut sketch, 2, 10.0, 0.0);
    add_point(&mut sketch, 3, 10.6, 0.8);
    add_point(&mut sketch, 4, 11.6, 0.8);
    add_line(&mut sketch, 11, 1, 2);
    add_arc(&mut sketch, 12, 3, 2, 4);
    offset(&mut sketch, vec![id(11), id(12)], 0.95);
    assert!(sketch.offset_too_large(id(OFFSET)).is_some());
}

/// Clicks the region of `sketch` around (`x`, `y`) into the offset's sources.
fn toggle_at(pattern: &mut SketchPattern, sketch: &Sketch, x: f64, y: f64) {
    let profile = build_profile(id(1000), sketch);
    let boundary = profile
        .region_containing(Point2D::new(x, y))
        .expect("the click lies in a region")
        .key
        .boundary
        .clone();
    pattern.toggle_region(sketch, &profile, &boundary);
}

#[test]
fn a_second_click_in_a_region_drops_it_past_the_strips_its_copies_bound() {
    let mut sketch = rectangle(true);
    add_point(&mut sketch, 5, 5.0, 0.0);
    add_point(&mut sketch, 6, 5.0, 6.0);
    add_line(&mut sketch, 15, 5, 6);
    let mut pattern = SketchPattern::new(
        Vec::new(),
        PatternKind::Offset {
            distance: 1.0,
            right: Vec::new(),
        },
    );
    toggle_at(&mut pattern, &sketch, 2.0, 3.0);
    assert_eq!(pattern.sources.len(), 4);
    offset(&mut sketch, pattern.sources.clone(), -1.0);
    toggle_at(&mut pattern, &sketch, 2.0, 3.0);
    assert!(pattern.sources.is_empty(), "{:?}", pattern.sources);
}

/// Clicks the region around (`x`, `y`) and stores the offset with its copies, each source keeping the side it had.
fn click_stored(pattern: &mut SketchPattern, sketch: &mut Sketch, x: f64, y: f64) {
    let before = pattern.clone();
    toggle_at(pattern, sketch, x, y);
    pattern.resolve_offset_sides(sketch, Some(&before));
    sketch.apply_change(SketchChange::SetPattern {
        id: id(OFFSET),
        pattern: pattern.clone(),
    });
}

#[test]
fn dropping_the_right_half_keeps_the_left_half_whole() {
    let mut sketch = rectangle(true);
    add_point(&mut sketch, 5, 5.0, 0.0);
    add_point(&mut sketch, 6, 5.0, 6.0);
    add_line(&mut sketch, 15, 5, 6);
    let mut pattern = SketchPattern::new(
        Vec::new(),
        PatternKind::Offset {
            distance: -1.0,
            right: Vec::new(),
        },
    );
    click_stored(&mut pattern, &mut sketch, 8.0, 3.0);
    click_stored(&mut pattern, &mut sketch, 1.0, 3.0);
    click_stored(&mut pattern, &mut sketch, 8.0, 3.0);
    let mut sources = pattern.sources.clone();
    sources.sort_unstable();
    assert_eq!(sources, [11, 13, 14, 15].map(id));
}

/// The rectangle with a hole of radius 0.5 at (3, 3), its sides offset by `distance`.
fn offset_plate_with_hole(distance: f64) -> Sketch {
    let mut sketch = rectangle(true);
    add_circle(&mut sketch, 30, (3.0, 3.0), 0.5);
    offset(&mut sketch, [11, 12, 13, 14].map(id).to_vec(), distance);
    sketch
}

/// Adds circle `n + 1` of `radius` around center point `n` at `center`.
fn add_circle(sketch: &mut Sketch, n: u128, (x, y): (f64, f64), radius: f64) {
    add_point(sketch, n, x, y);
    sketch.apply_change(SketchChange::AddEntity {
        id: id(n + 1),
        entity: SketchEntity::Circle {
            center: id(n),
            radius,
        },
    });
}

/// The keys of the regions holding `points`, sorted.
fn regions_at(profile: &Profile, points: &[(f64, f64)]) -> Vec<String> {
    let mut keys: Vec<String> = points
        .iter()
        .map(|(x, y)| {
            let region = profile
                .region_containing(Point2D::new(*x, *y))
                .expect("each point lies in a region");
            format!("{:?}", region.key)
        })
        .collect();
    keys.sort();
    keys
}

fn sorted_keys(regions: &[&ProfileRegion]) -> Vec<String> {
    let mut keys: Vec<String> = regions.iter().map(|r| format!("{:?}", r.key)).collect();
    keys.sort();
    keys
}

/// Asserts that Finish and extrude picks exactly the regions holding `points`.
fn assert_extrudes(sketch: &Sketch, points: &[(f64, f64)]) {
    let profile = build_profile(Uuid::nil(), sketch);
    assert_eq!(
        sorted_keys(&profile.drawn_filled_regions(sketch)),
        regions_at(&profile, points)
    );
}

#[test]
fn an_outward_offset_extrudes_with_its_plate_and_keeps_the_hole_open() {
    let sketch = offset_plate_with_hole(2.0);
    assert_extrudes(&sketch, &[(-1.0, 3.0), (6.0, 3.0)]);
}

#[test]
fn an_inward_offset_extrudes_its_wall_and_keeps_the_hole_open() {
    let sketch = offset_plate_with_hole(-1.0);
    assert_extrudes(&sketch, &[(0.5, 3.0)]);
}

#[test]
fn two_outward_offsets_extrude_both_rings_and_the_plate_with_the_hole_open() {
    let mut sketch = offset_plate_with_hole(2.0);
    offset_as(
        &mut sketch,
        OFFSET + 1,
        [11, 12, 13, 14].map(id).to_vec(),
        4.0,
    );
    assert_extrudes(&sketch, &[(-3.0, 3.0), (-1.0, 3.0), (6.0, 3.0)]);
}

#[test]
fn a_screw_hole_in_the_wall_of_an_inward_offset_stays_open() {
    let mut sketch = rectangle(true);
    add_circle(&mut sketch, 30, (0.5, 3.0), 0.3);
    offset(&mut sketch, [11, 12, 13, 14].map(id).to_vec(), -1.0);
    assert_extrudes(&sketch, &[(0.5, 1.5)]);
}

#[test]
fn two_holes_offset_together_stay_open() {
    let mut sketch = rectangle(true);
    add_circle(&mut sketch, 30, (3.0, 3.0), 0.5);
    add_circle(&mut sketch, 32, (7.0, 3.0), 0.5);
    offset(&mut sketch, vec![id(31), id(33)], 0.3);
    assert_extrudes(&sketch, &[(5.0, 3.0), (3.0, 3.65), (7.0, 3.65)]);
}

#[test]
fn an_inward_offset_crossing_a_hole_extrudes_only_its_wall() {
    let sketch = offset_plate_with_hole(-2.8);
    assert_extrudes(&sketch, &[(1.0, 1.0)]);
}

#[test]
fn bolt_holes_in_an_outward_flange_stay_open_and_their_islands_fill() {
    let mut sketch = rectangle(true);
    add_circle(&mut sketch, 30, (-1.5, 3.0), 0.5);
    add_circle(&mut sketch, 32, (11.5, 3.0), 0.5);
    sketch.apply_change(SketchChange::AddEntity {
        id: id(34),
        entity: SketchEntity::Circle {
            center: id(32),
            radius: 0.2,
        },
    });
    offset(&mut sketch, [11, 12, 13, 14].map(id).to_vec(), 3.0);
    assert_extrudes(&sketch, &[(-1.5, 0.5), (5.0, 3.0), (11.5, 3.0)]);
}

/// The profile of a bent sheet: a chain of two lines, its offset copy 3 mm beside it and a line
/// across each end.
fn bent_sheet() -> Sketch {
    let mut sketch = Sketch::default();
    add_point(&mut sketch, 1, 0.0, 0.0);
    add_point(&mut sketch, 2, 40.0, 0.0);
    add_point(&mut sketch, 3, 40.0, 30.0);
    add_line(&mut sketch, 11, 1, 2);
    add_line(&mut sketch, 12, 2, 3);
    offset(&mut sketch, vec![id(11), id(12)], 3.0);
    for (line, end) in [(20, 1), (21, 3)] {
        sketch.apply_change(SketchChange::AddEntity {
            id: id(line),
            entity: SketchEntity::Line {
                start: id(end),
                end: mixed_copy_id(id(OFFSET), id(end), 1),
            },
        });
    }
    sketch
}

#[test]
fn an_open_chain_closed_through_its_copies_extrudes() {
    let mut sketch = bent_sheet();
    assert_extrudes(&sketch, &[(20.0, 1.5)]);
    add_circle(&mut sketch, 30, (20.0, 1.5), 0.5);
    assert_extrudes(&sketch, &[(10.0, 1.5)]);
}

#[test]
fn an_offset_of_three_sides_of_a_plate_leaves_the_whole_plate_to_extrude() {
    let mut sketch = rectangle(true);
    offset(&mut sketch, [11, 12, 13].map(id).to_vec(), 1.0);
    assert_extrudes(&sketch, &[(5.0, 0.5), (5.0, 3.0)]);
}

#[test]
fn ends_that_nearly_meet_join_wherever_they_lie() {
    // Far from a round number, on one and at the origin, so joined ends round apart somewhere.
    for at in [0.001_234, 0.001, 0.0, -0.001, 5.0, -41.337] {
        for gap in [4e-7, -4e-7] {
            let mut sketch = Sketch::default();
            add_point(&mut sketch, 1, at - 10.0, at);
            add_point(&mut sketch, 2, at, at);
            add_point(&mut sketch, 3, at + gap, at + gap);
            add_point(&mut sketch, 4, at, at + 10.0);
            add_line(&mut sketch, 11, 1, 2);
            add_line(&mut sketch, 12, 3, 4);
            offset(&mut sketch, vec![id(11), id(12)], -2.0);
            let corner = copy_of(&sketch, 2);
            assert!(
                corner.distance(copy_of(&sketch, 3)) < 1e-12,
                "at {at}, gap {gap}"
            );
            let out = corner.distance(Point2D::new(at, at));
            assert!((out - 8f64.sqrt()).abs() < 1e-5, "at {at}, gap {gap}");
        }
    }
}

#[test]
fn ends_further_apart_and_ends_at_a_branch_do_not_join() {
    let mut apart = Sketch::default();
    add_point(&mut apart, 1, -10.0, 0.0);
    add_point(&mut apart, 2, 0.0, 0.0);
    add_point(&mut apart, 3, 2e-6, 0.0);
    add_point(&mut apart, 4, 0.0, 10.0);
    add_line(&mut apart, 11, 1, 2);
    add_line(&mut apart, 12, 3, 4);
    offset(&mut apart, vec![id(11), id(12)], 2.0);

    let mut branch = Sketch::default();
    add_point(&mut branch, 1, -10.0, 0.0);
    add_point(&mut branch, 2, 0.0, 0.0);
    add_point(&mut branch, 3, 0.0, 0.0);
    add_point(&mut branch, 4, 0.0, 10.0);
    add_point(&mut branch, 5, 0.0, 0.0);
    add_point(&mut branch, 6, 10.0, 0.0);
    add_line(&mut branch, 11, 1, 2);
    add_line(&mut branch, 12, 3, 4);
    add_line(&mut branch, 13, 5, 6);
    offset(&mut branch, vec![id(11), id(12), id(13)], 2.0);

    for sketch in [&apart, &branch] {
        for (point, source) in [(2, Point2D::new(0.0, 0.0)), (3, Point2D::new(0.0, 0.0))] {
            let moved = copy_of(sketch, point).distance(source);
            assert!((moved - 2.0).abs() < 1e-5, "point {point} moved {moved}");
        }
    }
}

#[test]
fn copyable_lists_the_curves_each_kind_can_copy() {
    let mut sketch = rectangle(true);
    add_circle(&mut sketch, 20, (5.0, 3.0), 1.0);
    offset(&mut sketch, vec![id(11), id(12), id(21)], 1.0);
    let row = |direction| PatternRow {
        direction,
        spacing: 3.0,
        count: 2,
    };
    for (kind, curves) in [
        (
            PatternKind::Offset {
                distance: 1.0,
                right: Vec::new(),
            },
            vec![11, 12, 13, 14, 21],
        ),
        (PatternKind::Mirror { axis: id(13) }, vec![11, 12, 14, 21]),
        (
            PatternKind::Linear {
                first: row(id(11)),
                second: Some(row(id(12))),
            },
            vec![13, 14, 21],
        ),
    ] {
        let pattern = SketchPattern {
            sources: Vec::new(),
            kind,
            mixed_ids: false,
        };
        let copyable = pattern.copyable(&sketch);
        assert_eq!(copyable, curves.into_iter().map(id).collect::<Vec<_>>());
        let one_by_one: Vec<Uuid> = sketch
            .entities
            .iter()
            .map(|(curve, _)| *curve)
            .filter(|curve| pattern.can_copy(&sketch, *curve))
            .collect();
        assert_eq!(copyable, one_by_one);
    }
}
