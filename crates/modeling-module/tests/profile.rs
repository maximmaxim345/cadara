// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::profile::{build_profile, Profile, ProfileRegion};
use uuid::Uuid;

fn pt(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

fn sketch_id() -> Uuid {
    Uuid::from_u128(1000)
}

/// Fragment counts per entity id.
fn fragment_counts(sketch: &Sketch) -> Vec<(Uuid, usize)> {
    let profile = build_profile(sketch_id(), sketch);
    let mut counts: Vec<(Uuid, usize)> = Vec::new();
    for f in &profile.fragments {
        if let Some(slot) = counts.iter_mut().find(|(id, _)| *id == f.key.entity) {
            slot.1 += 1;
        } else {
            counts.push((f.key.entity, 1));
        }
    }
    counts.sort();
    counts
}

#[test]
fn crossing_lines_split_at_shared_vertex() {
    let sketch = Sketch {
        points: vec![
            (Uuid::from_u128(1), pt(-1.0, 0.0)),
            (Uuid::from_u128(2), pt(1.0, 0.0)),
            (Uuid::from_u128(3), pt(0.0, -1.0)),
            (Uuid::from_u128(4), pt(0.0, 1.0)),
        ],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Line {
                    start: Uuid::from_u128(1),
                    end: Uuid::from_u128(2),
                },
            ),
            (
                Uuid::from_u128(12),
                SketchEntity::Line {
                    start: Uuid::from_u128(3),
                    end: Uuid::from_u128(4),
                },
            ),
        ],
        ..Sketch::default()
    };
    assert_eq!(
        fragment_counts(&sketch),
        vec![(Uuid::from_u128(11), 2), (Uuid::from_u128(12), 2)]
    );
    // The four fragments meet in one shared virtual vertex at the origin.
    let profile = build_profile(sketch_id(), &sketch);
    let mut vertices: Vec<_> = profile
        .fragments
        .iter()
        .flat_map(|f| [f.start, f.end])
        .filter(|v| v.point.is_none())
        .collect();
    vertices.dedup();
    vertices.sort();
    vertices.dedup();
    assert_eq!(vertices.len(), 1, "one shared intersection vertex");
}

#[test]
fn line_through_circle_splits_both() {
    let sketch = Sketch {
        points: vec![
            (Uuid::from_u128(1), pt(-2.0, 0.0)),
            (Uuid::from_u128(2), pt(2.0, 0.0)),
            (Uuid::from_u128(3), pt(0.0, 0.0)),
        ],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Line {
                    start: Uuid::from_u128(1),
                    end: Uuid::from_u128(2),
                },
            ),
            (
                Uuid::from_u128(12),
                SketchEntity::Circle {
                    center: Uuid::from_u128(3),
                    radius: 1.0,
                },
            ),
        ],
        ..Sketch::default()
    };
    // The line crosses the circle twice: line in 3, circle in 2 fragments.
    assert_eq!(
        fragment_counts(&sketch),
        vec![(Uuid::from_u128(11), 3), (Uuid::from_u128(12), 2)]
    );
}

#[test]
fn overlapping_circles_split_in_two_each() {
    let sketch = Sketch {
        points: vec![
            (Uuid::from_u128(1), pt(0.0, 0.0)),
            (Uuid::from_u128(2), pt(0.6, 0.0)),
        ],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Circle {
                    center: Uuid::from_u128(1),
                    radius: 1.0,
                },
            ),
            (
                Uuid::from_u128(12),
                SketchEntity::Circle {
                    center: Uuid::from_u128(2),
                    radius: 1.0,
                },
            ),
        ],
        ..Sketch::default()
    };
    assert_eq!(
        fragment_counts(&sketch),
        vec![(Uuid::from_u128(11), 2), (Uuid::from_u128(12), 2)]
    );
}

#[test]
fn tangential_touch_is_a_single_point() {
    // Line y = 1 touches the unit circle at (0, 1).
    let sketch = Sketch {
        points: vec![
            (Uuid::from_u128(1), pt(-2.0, 1.0)),
            (Uuid::from_u128(2), pt(2.0, 1.0)),
            (Uuid::from_u128(3), pt(0.0, 0.0)),
        ],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Line {
                    start: Uuid::from_u128(1),
                    end: Uuid::from_u128(2),
                },
            ),
            (
                Uuid::from_u128(12),
                SketchEntity::Circle {
                    center: Uuid::from_u128(3),
                    radius: 1.0,
                },
            ),
        ],
        ..Sketch::default()
    };
    // One touch point: line splits in 2, circle stays one fragment (a full
    // sweep anchored at the touch point).
    assert_eq!(
        fragment_counts(&sketch),
        vec![(Uuid::from_u128(11), 2), (Uuid::from_u128(12), 1)]
    );
}

#[test]
fn disjoint_entities_stay_whole() {
    let sketch = Sketch {
        points: vec![
            (Uuid::from_u128(1), pt(0.0, 0.0)),
            (Uuid::from_u128(2), pt(1.0, 0.0)),
            (Uuid::from_u128(3), pt(10.0, 10.0)),
        ],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Line {
                    start: Uuid::from_u128(1),
                    end: Uuid::from_u128(2),
                },
            ),
            (
                Uuid::from_u128(12),
                SketchEntity::Circle {
                    center: Uuid::from_u128(3),
                    radius: 1.0,
                },
            ),
        ],
        ..Sketch::default()
    };
    assert_eq!(
        fragment_counts(&sketch),
        vec![(Uuid::from_u128(11), 1), (Uuid::from_u128(12), 1)]
    );
}

#[test]
fn collinear_overlap_splits_and_shares_the_common_span() {
    let sketch = Sketch {
        points: vec![
            (Uuid::from_u128(1), pt(0.0, 0.0)),
            (Uuid::from_u128(2), pt(2.0, 0.0)),
            (Uuid::from_u128(3), pt(1.0, 0.0)),
            (Uuid::from_u128(4), pt(3.0, 0.0)),
        ],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Line {
                    start: Uuid::from_u128(1),
                    end: Uuid::from_u128(2),
                },
            ),
            (
                Uuid::from_u128(12),
                SketchEntity::Line {
                    start: Uuid::from_u128(3),
                    end: Uuid::from_u128(4),
                },
            ),
        ],
        ..Sketch::default()
    };
    // [0,2] and [1,3] split at 1 and 2; the [1,2] span belongs to the
    // first entity only.
    assert_eq!(
        fragment_counts(&sketch),
        vec![(Uuid::from_u128(11), 2), (Uuid::from_u128(12), 1)]
    );
}

/// Two unit squares side by side sharing the edge x = 1, drawn with
/// duplicate corner points like the rectangle tool produces.
fn touching_squares_sketch() -> Sketch {
    let corners = [
        (0.0, 0.0),
        (1.0, 0.0),
        (1.0, 1.0),
        (0.0, 1.0),
        (1.0, 0.0),
        (2.0, 0.0),
        (2.0, 1.0),
        (1.0, 1.0),
    ];
    Sketch {
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| (Uuid::from_u128(1 + i as u128), pt(*x, *y)))
            .collect(),
        entities: (0..8u128)
            .map(|i| {
                (
                    Uuid::from_u128(11 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(1 + i),
                        end: Uuid::from_u128(1 + (i / 4) * 4 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

#[test]
fn touching_rectangles_yield_two_regions_sharing_one_fragment() {
    let profile = build_profile(sketch_id(), &touching_squares_sketch());
    assert_eq!(profile.regions.len(), 2);
    // The coincident edges collapsed into exactly one fragment bounding
    // both regions.
    let shared: Vec<_> = profile.regions[0]
        .key
        .boundary
        .iter()
        .filter(|key| profile.regions[1].key.boundary.contains(key))
        .collect();
    assert_eq!(shared.len(), 1);
}

#[test]
fn stacked_identical_circles_collapse_into_one_region() {
    let sketch = Sketch {
        points: vec![(Uuid::from_u128(1), pt(0.0, 0.0))],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Circle {
                    center: Uuid::from_u128(1),
                    radius: 1.0,
                },
            ),
            (
                Uuid::from_u128(12),
                SketchEntity::Circle {
                    center: Uuid::from_u128(1),
                    radius: 1.0,
                },
            ),
        ],
        ..Sketch::default()
    };
    let profile = build_profile(sketch_id(), &sketch);
    assert_eq!(profile.fragments.len(), 1);
    assert_eq!(profile.regions.len(), 1);
}

fn square_sketch() -> Sketch {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    Sketch {
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| (Uuid::from_u128(1 + i as u128), pt(*x, *y)))
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(11 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(1 + i),
                        end: Uuid::from_u128(1 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

#[test]
fn square_yields_one_region() {
    let profile = build_profile(sketch_id(), &square_sketch());
    assert_eq!(profile.fragments.len(), 4);
    assert_eq!(profile.regions.len(), 1);
    let region = &profile.regions[0];
    assert!(region.holes.is_empty());
    assert_eq!(region.outer.fragments.len(), 4);
    // The probe lies inside the square.
    assert!(region.probe.x > 0.0 && region.probe.x < 1.0);
    assert!(region.probe.y > 0.0 && region.probe.y < 1.0);
}

#[test]
fn square_with_hole_yields_ring_and_disk() {
    let mut sketch = square_sketch();
    sketch.points.push((Uuid::from_u128(5), pt(0.5, 0.5)));
    sketch.entities.push((
        Uuid::from_u128(15),
        SketchEntity::Circle {
            center: Uuid::from_u128(5),
            radius: 0.25,
        },
    ));
    let profile = build_profile(sketch_id(), &sketch);
    assert_eq!(profile.regions.len(), 2);
    // Exactly one region has a hole (the ring), the other is the disk.
    let ring = profile
        .regions
        .iter()
        .find(|r| !r.holes.is_empty())
        .expect("ring region with the circle as hole");
    let disk = profile
        .regions
        .iter()
        .find(|r| r.holes.is_empty())
        .expect("disk region");
    assert_eq!(ring.outer.fragments.len(), 4);
    assert_eq!(ring.holes.len(), 1);
    assert_eq!(
        disk.outer.fragments[0].0.entity,
        Uuid::from_u128(15),
        "disk is bounded by the circle"
    );
}

#[test]
fn a_plate_with_two_holes_has_one_filled_region() {
    let mut sketch = square_sketch();
    for (i, x) in [0.25, 0.75].into_iter().enumerate() {
        let center = Uuid::from_u128(5 + i as u128);
        sketch.points.push((center, pt(x, 0.5)));
        sketch.entities.push((
            Uuid::from_u128(15 + i as u128),
            SketchEntity::Circle {
                center,
                radius: 0.1,
            },
        ));
    }
    let profile = build_profile(sketch_id(), &sketch);
    assert_eq!(profile.regions.len(), 3);
    let filled = profile.filled_regions();
    assert_eq!(filled.len(), 1, "the hole discs lie inside the plate");
    assert_eq!(filled[0].holes.len(), 2);
}

#[test]
fn an_island_inside_a_hole_is_filled() {
    let mut sketch = square_sketch();
    sketch.points.push((Uuid::from_u128(5), pt(0.5, 0.5)));
    for (i, radius) in [0.4, 0.1].into_iter().enumerate() {
        sketch.entities.push((
            Uuid::from_u128(15 + i as u128),
            SketchEntity::Circle {
                center: Uuid::from_u128(5),
                radius,
            },
        ));
    }
    let profile = build_profile(sketch_id(), &sketch);
    assert_eq!(profile.regions.len(), 3);
    let filled = profile.filled_regions();
    assert_eq!(filled.len(), 2, "the plate and the island, not the ring");
    assert!(filled
        .iter()
        .any(|r| r.holes.is_empty() && r.outer.fragments[0].0.entity == Uuid::from_u128(16)));
}

#[test]
fn overlapping_circles_yield_three_stable_regions() {
    let sketch = Sketch {
        points: vec![
            (Uuid::from_u128(1), pt(0.0, 0.0)),
            (Uuid::from_u128(2), pt(0.6, 0.0)),
        ],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Circle {
                    center: Uuid::from_u128(1),
                    radius: 1.0,
                },
            ),
            (
                Uuid::from_u128(12),
                SketchEntity::Circle {
                    center: Uuid::from_u128(2),
                    radius: 1.0,
                },
            ),
        ],
        ..Sketch::default()
    };
    let profile = build_profile(sketch_id(), &sketch);
    assert_eq!(profile.regions.len(), 3);
    // Region keys are stable across two builds.
    let again = build_profile(sketch_id(), &sketch);
    let keys: Vec<_> = profile.regions.iter().map(|r| r.key.clone()).collect();
    let keys_again: Vec<_> = again.regions.iter().map(|r| r.key.clone()).collect();
    assert_eq!(keys, keys_again);
    // The lens contains the midpoint between the centers.
    let lens = profile
        .region_containing(Point2D::new(0.3, 0.0))
        .expect("lens region");
    assert_eq!(lens.outer.fragments.len(), 2);
}

#[test]
fn open_polyline_has_fragments_but_no_regions() {
    let sketch = Sketch {
        points: vec![
            (Uuid::from_u128(1), pt(0.0, 0.0)),
            (Uuid::from_u128(2), pt(1.0, 0.0)),
            (Uuid::from_u128(3), pt(2.0, 1.0)),
        ],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Line {
                    start: Uuid::from_u128(1),
                    end: Uuid::from_u128(2),
                },
            ),
            (
                Uuid::from_u128(12),
                SketchEntity::Line {
                    start: Uuid::from_u128(2),
                    end: Uuid::from_u128(3),
                },
            ),
        ],
        ..Sketch::default()
    };
    let profile = build_profile(sketch_id(), &sketch);
    assert_eq!(profile.fragments.len(), 2);
    assert!(profile.regions.is_empty());
}

#[test]
fn region_containment_is_independent_of_entity_id_order() {
    // A clockwise rectangle, like the rect tool draws top-left to
    // bottom-right. Fragments sort by entity id, so every rotation of the
    // id assignment must agree on containment.
    let corners = [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)];
    for rotation in 0..4u128 {
        let sketch = Sketch {
            points: corners
                .iter()
                .enumerate()
                .map(|(i, (x, y))| (Uuid::from_u128(1 + i as u128), pt(*x, *y)))
                .collect(),
            entities: (0..4u128)
                .map(|i| {
                    (
                        Uuid::from_u128(11 + (i + rotation) % 4),
                        SketchEntity::Line {
                            start: Uuid::from_u128(1 + i),
                            end: Uuid::from_u128(1 + (i + 1) % 4),
                        },
                    )
                })
                .collect(),
            ..Sketch::default()
        };
        let profile = build_profile(sketch_id(), &sketch);
        assert!(
            profile.region_containing(Point2D::new(0.7, 0.9)).is_some(),
            "point inside the rectangle, id rotation {rotation}"
        );
    }
}

#[test]
fn a_cut_through_an_existing_crossing_keeps_the_later_fragment_key() {
    use modeling_module::profile::FragmentCurve;
    use modeling_module::topo::name::FragmentStart;
    let id = Uuid::from_u128;
    // Line 200 crossed twice by circle 300, at x 1 and x 3.
    let mut sketch = Sketch {
        points: vec![
            (id(10), pt(0.0, 0.0)),
            (id(11), pt(5.0, 0.0)),
            (id(12), pt(2.0, 0.0)),
        ],
        entities: vec![
            (
                id(200),
                SketchEntity::Line {
                    start: id(10),
                    end: id(11),
                },
            ),
            (
                id(300),
                SketchEntity::Circle {
                    center: id(12),
                    radius: 1.0,
                },
            ),
        ],
        ..Sketch::default()
    };
    let last_fragment = |sketch: &Sketch| {
        build_profile(sketch_id(), sketch)
            .fragments
            .into_iter()
            .find(|f| {
                f.key.entity == id(200)
                    && matches!(f.curve, FragmentCurve::Line { from, .. } if (from.x - 3.0).abs() < 1e-9)
            })
            .expect("the line has a fragment from x 3")
            .key
            .start
    };
    let before = last_fragment(&sketch);
    assert_eq!(
        before,
        FragmentStart::Cut {
            by: id(300),
            nth: 1
        }
    );
    // Line 100, with a smaller id, passes through the first crossing.
    sketch
        .points
        .extend([(id(13), pt(1.0, -1.0)), (id(14), pt(1.0, 1.0))]);
    sketch.entities.push((
        id(100),
        SketchEntity::Line {
            start: id(13),
            end: id(14),
        },
    ));
    assert_eq!(last_fragment(&sketch), before);
}

#[test]
fn halves_of_a_circle_keep_their_keys_when_the_cut_passes_angle_zero() {
    let id = Uuid::from_u128;
    // A circle at the origin cut by a horizontal line at height `y`.
    let upper_key = |y: f64| {
        let sketch = Sketch {
            points: vec![
                (id(10), pt(0.0, 0.0)),
                (id(11), pt(-2.0, y)),
                (id(12), pt(2.0, y)),
            ],
            entities: vec![
                (
                    id(300),
                    SketchEntity::Circle {
                        center: id(10),
                        radius: 1.0,
                    },
                ),
                (
                    id(200),
                    SketchEntity::Line {
                        start: id(11),
                        end: id(12),
                    },
                ),
            ],
            ..Sketch::default()
        };
        build_profile(sketch_id(), &sketch)
            .regions
            .into_iter()
            .find(|r| r.probe.y > y)
            .expect("the circle has an upper half")
            .key
    };
    assert_eq!(upper_key(0.1), upper_key(-0.1));
}

#[test]
fn a_crescent_keeps_its_key_when_a_crossing_passes_angle_zero() {
    let id = Uuid::from_u128;
    // Circle 300 at the origin, overlapped by circle 400 at `other`.
    let keys = |other: Point2D| {
        let sketch = Sketch {
            points: vec![(id(10), pt(0.0, 0.0)), (id(11), pt(other.x, other.y))],
            entities: vec![
                (
                    id(300),
                    SketchEntity::Circle {
                        center: id(10),
                        radius: 1.0,
                    },
                ),
                (
                    id(400),
                    SketchEntity::Circle {
                        center: id(11),
                        radius: 1.0,
                    },
                ),
            ],
            ..Sketch::default()
        };
        let profile = build_profile(sketch_id(), &sketch);
        let key_at = |p: Point2D| profile.region_containing(p).unwrap().key.clone();
        let lens = Point2D::new(other.x / 2.0, other.y / 2.0);
        (key_at(Point2D::new(-0.5, 0.0)), key_at(lens))
    };
    // Moving 400 down carries a crossing on 300 across its angle 0.
    assert_eq!(keys(Point2D::new(1.0, 0.0)), keys(Point2D::new(1.0, -1.2)));
}

#[test]
fn an_arc_ending_tangent_on_a_line_mid_span_closes_a_region() {
    let id = Uuid::from_u128;
    // The arc starts on the line where it touches it, a few nanometers off as
    // a solved sketch leaves it, and the loop closes over the line's right part.
    let sketch = Sketch {
        points: vec![
            (id(10), pt(0.0, 0.0)),
            (id(11), pt(10.0, 0.0)),
            (id(12), pt(10.0, 2.0)),
            (id(13), pt(7.0, 2.0)),
            (id(14), pt(5.0, 2.0)),
            (id(15), pt(5.0 + 2e-9, 3e-9)),
        ],
        entities: vec![
            (
                id(100),
                SketchEntity::Line {
                    start: id(10),
                    end: id(11),
                },
            ),
            (
                id(101),
                SketchEntity::Line {
                    start: id(11),
                    end: id(12),
                },
            ),
            (
                id(102),
                SketchEntity::Line {
                    start: id(12),
                    end: id(13),
                },
            ),
            (
                id(103),
                SketchEntity::Arc {
                    center: id(14),
                    start: id(15),
                    end: id(13),
                },
            ),
        ],
        ..Sketch::default()
    };
    assert_eq!(build_profile(sketch_id(), &sketch).regions.len(), 1);
}

#[test]
fn an_arc_ending_tangent_inside_another_arc_closes_a_region() {
    let id = Uuid::from_u128;
    // A half disc of radius 3, split by an arc of radius 1 starting where it
    // touches the big arc from inside and a line down to the base.
    let sketch = Sketch {
        points: vec![
            (id(10), pt(0.0, 0.0)),
            (id(11), pt(3.0, 0.0)),
            (id(12), pt(-3.0, 0.0)),
            (id(13), pt(0.0, 2.0 - 3e-9)),
            (id(14), pt(0.0, 3.0)),
            (id(15), pt(1.0, 2.0)),
            (id(16), pt(1.0, 0.0)),
        ],
        entities: vec![
            (
                id(100),
                SketchEntity::Arc {
                    center: id(10),
                    start: id(11),
                    end: id(12),
                },
            ),
            (
                id(101),
                SketchEntity::Line {
                    start: id(12),
                    end: id(11),
                },
            ),
            (
                id(102),
                SketchEntity::Arc {
                    center: id(13),
                    start: id(15),
                    end: id(14),
                },
            ),
            (
                id(103),
                SketchEntity::Line {
                    start: id(15),
                    end: id(16),
                },
            ),
        ],
        ..Sketch::default()
    };
    assert_eq!(build_profile(sketch_id(), &sketch).regions.len(), 2);
}

#[test]
fn a_short_arc_at_a_tangent_touch_sorts_by_curvature() {
    let id = Uuid::from_u128;
    // R1 inside R2 touches it at (2, 0). A line from inside R1 ends between
    // the circles just above the touch, so R1's piece next to the touch is short.
    let y: f64 = 0.01;
    let big = y.mul_add(-y, 4.0).sqrt();
    let small = 1.0 + y.mul_add(-y, 1.0).sqrt();
    let sketch = Sketch {
        points: vec![
            (id(1), pt(0.0, 0.0)),
            (id(2), pt(1.0, 0.0)),
            (id(3), pt(small - 0.01, y)),
            (id(4), pt(f64::midpoint(big, small), y)),
        ],
        entities: vec![
            (
                id(11),
                SketchEntity::Circle {
                    center: id(1),
                    radius: 2.0,
                },
            ),
            (
                id(12),
                SketchEntity::Circle {
                    center: id(2),
                    radius: 1.0,
                },
            ),
            (
                id(13),
                SketchEntity::Line {
                    start: id(3),
                    end: id(4),
                },
            ),
        ],
        ..Sketch::default()
    };
    assert_eq!(build_profile(sketch_id(), &sketch).regions.len(), 2);
}

/// The edges of a region's loops, arcs as the polylines its point is found on.
fn boundary_edges(profile: &Profile, region: &ProfileRegion) -> Vec<Vec<(Point2D, Point2D)>> {
    std::iter::once(&region.outer)
        .chain(&region.holes)
        .map(|of| {
            let mut corners: Vec<Point2D> = Vec::new();
            for (key, forward) in &of.fragments {
                let fragment = profile.fragments.iter().find(|f| f.key == *key).unwrap();
                let mut points = fragment.curve.points(256);
                if !forward {
                    points.reverse();
                }
                corners.extend(points);
            }
            let next = corners.iter().cycle().skip(1);
            corners.iter().copied().zip(next.copied()).collect()
        })
        .collect()
}

fn distance_to(edges: &[Vec<(Point2D, Point2D)>], p: Point2D) -> f64 {
    edges
        .iter()
        .flatten()
        .map(|(a, b)| {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let along = (p.x - a.x) * dx + (p.y - a.y) * dy;
            let t = (along / (dx * dx + dy * dy).max(1e-30)).clamp(0.0, 1.0);
            p.distance(Point2D::new(a.x + t * dx, a.y + t * dy))
        })
        .fold(f64::INFINITY, f64::min)
}

/// The largest distance to the boundary among the middles of 63 scanlines across the region.
fn farthest_middle(edges: &[Vec<(Point2D, Point2D)>]) -> f64 {
    let heights = || edges[0].iter().map(|(a, _)| a.y);
    let (low, high) = (
        heights().fold(f64::INFINITY, f64::min),
        heights().fold(f64::NEG_INFINITY, f64::max),
    );
    let mut most = 0.0f64;
    for k in 1..64 {
        let y = low + (high - low) * f64::from(k) / 64.0;
        let mut crossings: Vec<f64> = edges
            .iter()
            .flatten()
            .filter(|(a, b)| (a.y > y) != (b.y > y))
            .map(|(a, b)| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y))
            .collect();
        crossings.sort_by(f64::total_cmp);
        for pair in crossings
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|p| p[1] - p[0] > 1e-9)
        {
            let middle = Point2D::new(f64::midpoint(pair[0], pair[1]), y);
            most = most.max(distance_to(edges, middle));
        }
    }
    most
}

#[test]
fn a_regions_point_is_the_scanline_middle_farthest_from_its_boundary() {
    // Holes of many sizes, some crossing the plate's edges or each other, and shapes inside some.
    let mut sketch = square_sketch();
    for (_, point) in &mut sketch.points {
        point.pos = Point2D::new(point.pos.x * 100.0, point.pos.y * 100.0);
    }
    for i in 0..40u32 {
        let id = 1000 + 2 * u128::from(i);
        let (x, y) = (f64::from(i * 37 % 101), f64::from(i * 61 % 103));
        let radius = f64::from(i * 7 % 11).mul_add(0.9, 0.5);
        sketch.points.push((Uuid::from_u128(id), pt(x, y)));
        sketch.entities.push((
            Uuid::from_u128(id + 1),
            SketchEntity::Circle {
                center: Uuid::from_u128(id),
                radius,
            },
        ));
    }
    let profile = build_profile(sketch_id(), &sketch);
    assert!(profile.regions.len() > 40);
    assert!(profile.regions.iter().any(|r| r.holes.len() > 5));
    for region in &profile.regions {
        let edges = boundary_edges(&profile, region);
        let (room, most) = (distance_to(&edges, region.probe), farthest_middle(&edges));
        assert!(
            (room - most).abs() < 1e-6,
            "{:?}: {room} vs {most}",
            region.probe
        );
    }
}
