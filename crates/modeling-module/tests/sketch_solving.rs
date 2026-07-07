use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::Operation;
use sketch_solver::{ConstraintState, SolveStatus};
use uuid::Uuid;

/// Fully constrained unit square: fixed origin corner, horizontal and
/// vertical sides, both side lengths dimensioned.
fn constrained_square() -> Sketch {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let points = corners
        .iter()
        .enumerate()
        .map(|(i, (x, y))| {
            (
                Uuid::from_u128(1 + i as u128),
                SketchPoint {
                    pos: Point2D::new(*x, *y),
                    fixed: i == 0,
                },
            )
        })
        .collect();
    let entities = (0..4u128)
        .map(|i| {
            (
                Uuid::from_u128(11 + i),
                SketchEntity::Line {
                    start: Uuid::from_u128(1 + i),
                    end: Uuid::from_u128(1 + (i + 1) % 4),
                },
            )
        })
        .collect();
    let constraints = vec![
        (
            Uuid::from_u128(21),
            SketchConstraint::Horizontal {
                line: Uuid::from_u128(11),
            },
        ),
        (
            Uuid::from_u128(22),
            SketchConstraint::Horizontal {
                line: Uuid::from_u128(13),
            },
        ),
        (
            Uuid::from_u128(23),
            SketchConstraint::Vertical {
                line: Uuid::from_u128(12),
            },
        ),
        (
            Uuid::from_u128(24),
            SketchConstraint::Vertical {
                line: Uuid::from_u128(14),
            },
        ),
        (
            Uuid::from_u128(25),
            SketchConstraint::Distance {
                a: Uuid::from_u128(1),
                b: Uuid::from_u128(2),
                value: 1.0,
            },
        ),
        (
            Uuid::from_u128(26),
            SketchConstraint::Distance {
                a: Uuid::from_u128(1),
                b: Uuid::from_u128(4),
                value: 1.0,
            },
        ),
    ];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points,
        entities,
        constraints,
        construction: vec![],
    }
}

#[test]
fn solve_restores_perturbed_fully_constrained_square() {
    let mut sketch = constrained_square();
    sketch.apply_change(SketchChange::MovePoint {
        id: Uuid::from_u128(3),
        pos: Point2D::new(1.4, 0.7),
    });

    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    assert_eq!(solved.state, Some(ConstraintState::FullyConstrained));

    let expected = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    for (i, (x, y)) in expected.iter().enumerate() {
        let id = Uuid::from_u128(1 + i as u128);
        let (_, pos) = solved
            .positions
            .iter()
            .find(|(pid, _)| *pid == id)
            .expect("solved position for every point");
        assert!(
            (pos.x - x).abs() < 1e-8 && (pos.y - y).abs() < 1e-8,
            "point {i} off after solve: ({}, {})",
            pos.x,
            pos.y
        );
    }
}
