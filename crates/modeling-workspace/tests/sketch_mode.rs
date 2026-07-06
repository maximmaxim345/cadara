use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_workspace::viewport::sketch_mode::tessellate_entity;
use uuid::Uuid;

fn pt(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

fn circle_sketch() -> Sketch {
    Sketch {
        points: vec![(Uuid::from_u128(1), pt(1.0, 2.0))],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Circle {
                center: Uuid::from_u128(1),
                radius: 0.5,
            },
        )],
        ..Sketch::default()
    }
}

#[test]
fn circle_tessellation_closes_the_loop() {
    let polyline = tessellate_entity(&circle_sketch(), Uuid::from_u128(11), &[]).unwrap();
    assert_eq!(polyline.len(), 65, "64 segments need 65 points");
    let first = polyline.first().unwrap();
    let last = polyline.last().unwrap();
    assert!((first.x - last.x).abs() < 1e-9 && (first.y - last.y).abs() < 1e-9);
}

#[test]
fn override_moves_only_affected_polylines() {
    let mut sketch = circle_sketch();
    sketch.points.push((Uuid::from_u128(2), pt(0.0, 0.0)));
    sketch.points.push((Uuid::from_u128(3), pt(1.0, 0.0)));
    sketch.entities.push((
        Uuid::from_u128(12),
        SketchEntity::Line {
            start: Uuid::from_u128(2),
            end: Uuid::from_u128(3),
        },
    ));

    let moved = [(Uuid::from_u128(3), Point2D::new(2.0, 5.0))];
    let line = tessellate_entity(&sketch, Uuid::from_u128(12), &moved).unwrap();
    assert_eq!(line[1], Point2D::new(2.0, 5.0));
    // The circle does not reference the moved point and stays put.
    let circle_before = tessellate_entity(&sketch, Uuid::from_u128(11), &[]).unwrap();
    let circle_after = tessellate_entity(&sketch, Uuid::from_u128(11), &moved).unwrap();
    assert_eq!(circle_before, circle_after);
}
