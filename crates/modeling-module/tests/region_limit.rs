use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::profile::{too_busy_for_regions, REGION_CROSSING_LIMIT};
use uuid::Uuid;

fn point(sketch: &mut Sketch, x: f64, y: f64) -> Uuid {
    let id = Uuid::from_u128(sketch.points.len() as u128 + 1);
    sketch.points.push((
        id,
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    ));
    id
}

fn line(sketch: &mut Sketch, start: Uuid, end: Uuid) {
    let id = Uuid::from_u128(1 << 64 | sketch.entities.len() as u128);
    sketch
        .entities
        .push((id, SketchEntity::Line { start, end }));
}

/// A horizontal line crossed once by each of `count` vertical lines.
fn comb(count: usize) -> Sketch {
    let mut sketch = Sketch::default();
    let (a, b) = (
        point(&mut sketch, -1.0, 0.0),
        point(&mut sketch, count as f64, 0.0),
    );
    line(&mut sketch, a, b);
    for i in 0..count {
        let (a, b) = (
            point(&mut sketch, i as f64, -1.0),
            point(&mut sketch, i as f64, 1.0),
        );
        line(&mut sketch, a, b);
    }
    sketch
}

#[test]
fn crossings_past_the_limit_make_a_sketch_too_busy() {
    assert!(!too_busy_for_regions(&comb(REGION_CROSSING_LIMIT)));
    assert!(too_busy_for_regions(&comb(REGION_CROSSING_LIMIT + 1)));
}

/// `count` circles of radius 7 along X, 0.2 apart, each pair crossing twice.
fn overlapping_circles(count: u32) -> Sketch {
    let mut sketch = Sketch::default();
    for i in 0..count {
        let center = point(&mut sketch, f64::from(i) * 0.2, 0.0);
        let id = Uuid::from_u128(2 << 64 | sketch.entities.len() as u128);
        sketch.entities.push((
            id,
            SketchEntity::Circle {
                center,
                radius: 7.0,
            },
        ));
    }
    sketch
}

#[test]
fn overlapping_circles_past_the_limit_are_busy() {
    assert!(!too_busy_for_regions(&overlapping_circles(39)));
    assert!(too_busy_for_regions(&overlapping_circles(40)));
}

#[test]
fn corners_two_lines_share_do_not_count() {
    let mut sketch = Sketch::default();
    for i in 0..REGION_CROSSING_LIMIT {
        let x = i as f64 * 20.0;
        let corners = [(x, 0.0), (x + 10.0, 0.0), (x + 10.0, 10.0), (x, 10.0)]
            .map(|(x, y)| point(&mut sketch, x, y));
        for k in 0..4 {
            line(&mut sketch, corners[k], corners[(k + 1) % 4]);
        }
    }
    assert!(!too_busy_for_regions(&sketch));
}
