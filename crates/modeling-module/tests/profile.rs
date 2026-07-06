use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::profile::{build_profile, BuildProfileError};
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
    let profile = build_profile(sketch_id(), sketch).unwrap();
    let mut counts: Vec<(Uuid, usize)> = Vec::new();
    for f in &profile.fragments {
        if let Some(slot) = counts.iter_mut().find(|(id, _)| *id == f.source_entity) {
            slot.1 += 1;
        } else {
            counts.push((f.source_entity, 1));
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
    let profile = build_profile(sketch_id(), &sketch).unwrap();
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
fn collinear_overlap_is_rejected() {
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
    assert_eq!(
        build_profile(sketch_id(), &sketch),
        Err(BuildProfileError::UnsupportedOverlap)
    );
}
