use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint, Y_AXIS,
};
use modeling_module::operation::sketch_solve::{implying_automatic, taking_freedom};
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn point(n: u128, x: f64, y: f64) -> (Uuid, SketchPoint) {
    (
        id(n),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    )
}

fn line(n: u128, start: u128, end: u128) -> (Uuid, SketchEntity) {
    (
        id(n),
        SketchEntity::Line {
            start: id(start),
            end: id(end),
        },
    )
}

fn add(constraint: SketchConstraint) -> SketchChange {
    SketchChange::AddConstraint {
        id: Uuid::new_v4(),
        constraint,
    }
}

/// A free rectangle right of the Y axis: corners 1 to 4 from the bottom left, sides 11 to 14 from the bottom.
fn rectangle() -> Sketch {
    let side = |n, line| match n % 2 {
        1 => SketchConstraint::Horizontal { line: id(line) },
        _ => SketchConstraint::Vertical { line: id(line) },
    };
    Sketch {
        points: vec![
            point(1, 10.0, 8.0),
            point(2, 30.0, 8.0),
            point(3, 30.0, 20.0),
            point(4, 10.0, 20.0),
        ],
        entities: vec![
            line(11, 1, 2),
            line(12, 2, 3),
            line(13, 3, 4),
            line(14, 4, 1),
        ],
        constraints: (11..15).map(|n| (id(n + 10), side(n, n))).collect(),
        ..Sketch::default()
    }
}

fn symmetric(a: u128, b: u128) -> SketchConstraint {
    SketchConstraint::Symmetric {
        a: id(a),
        b: id(b),
        axis: Y_AXIS,
    }
}

#[test]
fn mirroring_two_sides_keeps_only_the_pair_the_rectangle_does_not_imply() {
    let first = add(symmetric(1, 2));
    let kept = taking_freedom(&rectangle(), vec![first.clone(), add(symmetric(4, 3))]);
    assert_eq!(kept, (vec![first], false));
}

#[test]
fn an_automatic_symmetric_stands_for_the_pair_it_implies() {
    let mut sketch = rectangle();
    sketch.constraints.push((id(31), symmetric(4, 3)));
    let implied = [add(symmetric(1, 2))];
    assert!(
        implying_automatic(&sketch, &implied).is_empty(),
        "user constraints stand for themselves"
    );
    sketch.automatic.push((id(31), id(4)));
    assert_eq!(implying_automatic(&sketch, &implied), vec![id(31)]);
}
