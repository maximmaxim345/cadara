use modeling_module::operation::sketch::{
    compute_regions, Point2D, Sketch, SketchEntity, SketchPoint,
};
use modeling_module::profile::build_profile;
use uuid::Uuid;

fn pt(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

fn sketch_id() -> Uuid {
    Uuid::from_u128(2000)
}

fn overlapping_circles() -> Sketch {
    Sketch {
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
    }
}

fn square_with_hole() -> Sketch {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let mut sketch = Sketch {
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
    };
    sketch.points.push((Uuid::from_u128(5), pt(0.5, 0.5)));
    sketch.entities.push((
        Uuid::from_u128(15),
        SketchEntity::Circle {
            center: Uuid::from_u128(5),
            radius: 0.25,
        },
    ));
    sketch
}

#[test]
fn overlapping_circles_expose_three_regions() {
    let sketch = overlapping_circles();
    let regions = compute_regions(sketch_id(), &sketch).unwrap();
    assert_eq!(regions.len(), 3);

    // Boundaries carry the exact profile fragment keys of each region.
    let profile = build_profile(sketch_id(), &sketch).unwrap();
    for (computed, profiled) in regions.iter().zip(&profile.regions) {
        assert_eq!(computed.key, profiled.key);
        assert_eq!(computed.boundary, profiled.key.boundary);
        assert_eq!(
            computed.boundary.len(),
            2,
            "lens and crescents have two arcs"
        );
    }
}

#[test]
fn square_with_hole_boundaries_are_attributed() {
    let sketch = square_with_hole();
    let regions = compute_regions(sketch_id(), &sketch).unwrap();
    assert_eq!(regions.len(), 2);

    let circle = Uuid::from_u128(15);
    let ring = regions
        .iter()
        .find(|r| r.boundary.len() == 5)
        .expect("ring bounded by 4 lines and the circle");
    assert_eq!(
        ring.boundary.iter().filter(|k| k.entity == circle).count(),
        1
    );
    assert_eq!(
        ring.boundary.iter().filter(|k| k.entity != circle).count(),
        4
    );
    let disk = regions
        .iter()
        .find(|r| r.boundary.len() == 1)
        .expect("disk bounded by the circle only");
    assert_eq!(disk.boundary[0].entity, circle);
}

#[test]
fn region_computation_is_deterministic() {
    let sketch = overlapping_circles();
    let first = compute_regions(sketch_id(), &sketch).unwrap();
    let second = compute_regions(sketch_id(), &sketch).unwrap();
    let keys: Vec<_> = first
        .iter()
        .map(|r| (r.key.clone(), r.boundary.clone()))
        .collect();
    let keys_again: Vec<_> = second
        .iter()
        .map(|r| (r.key.clone(), r.boundary.clone()))
        .collect();
    assert_eq!(keys, keys_again);
}
