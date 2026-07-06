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

use glam::Vec3;
use modeling_module::operation::sketch::{lift, Plane};
use modeling_workspace::viewport::picking::Ray;
use modeling_workspace::viewport::sketch_mode::{cursor_on_plane, snap, Snap};

#[test]
fn cursor_on_plane_round_trips_lift() {
    let p2d = Point2D::new(0.7, -0.3);
    for plane in [Plane::XY, Plane::YZ, Plane::XZ] {
        let world = lift(plane, p2d);
        let target = Vec3::new(world.x() as f32, world.y() as f32, world.z() as f32);
        let origin = target
            + match plane {
                Plane::XY => Vec3::Z,
                Plane::YZ => Vec3::X,
                Plane::XZ => Vec3::Y,
            } * 5.0;
        let ray = Ray {
            origin,
            dir: (target - origin).normalize(),
        };
        let mapped = cursor_on_plane(&ray, plane).expect("ray hits the plane");
        assert!(
            (mapped.x - p2d.x).abs() < 1e-5 && (mapped.y - p2d.y).abs() < 1e-5,
            "{plane:?}: {mapped:?}"
        );
    }
}

#[test]
fn snapping_prefers_points_within_radius() {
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
    // 100 px per world unit: point radius 0.1, entity radius 0.06.
    let px = 100.0;

    // Exactly on the endpoint.
    assert_eq!(
        snap(&sketch, Point2D::new(1.0, 0.0), px),
        Snap::Point(Uuid::from_u128(3), Point2D::new(1.0, 0.0))
    );
    // Near the endpoint AND on the line: the point wins.
    assert!(matches!(
        snap(&sketch, Point2D::new(0.95, 0.0), px),
        Snap::Point(id, _) if id == Uuid::from_u128(3)
    ));
    // On the line, far from both endpoints.
    assert!(matches!(
        snap(&sketch, Point2D::new(0.5, 0.03), px),
        Snap::OnEntity(id, p) if id == Uuid::from_u128(12) && p.y.abs() < 1e-9
    ));
    // 11 px away from everything: free.
    assert!(matches!(
        snap(&sketch, Point2D::new(0.5, 0.11), px),
        Snap::Free(_)
    ));
}
