use modeling_module::operation::{
    sketch::{Point2D, Sketch, SketchConstraint},
    sketch_commit::{set_dimension_value, solve_edit},
    sketch_rectangle::{dimensioned, Anchor},
    sketch_solve::solve_sketch,
    Operation,
};
use sketch_solver::{ConstraintState, SolveStatus};
use uuid::Uuid;

#[test]
fn a_rectangle_keeps_its_anchor_when_either_dimension_changes() {
    for anchor in [Anchor::Corner, Anchor::Center] {
        for (x, y) in [(0., 0.), (0., -3.), (-5., 0.), (7., -9.)] {
            let at = Point2D::new(x, y);
            let command =
                dimensioned(anchor, (Uuid::new_v4(), at), 40., 20., Uuid::new_v4).unwrap();
            let mut s = Sketch::default();
            for c in solve_edit(&s, None, command.changes, true).unwrap() {
                s.apply_change(c);
            }
            assert!(s.points.iter().all(|(_, p)| !p.fixed));
            assert!(!s
                .constraints
                .iter()
                .any(|(_, c)| matches!(c, SketchConstraint::Fix { .. })));
            assert_eq!(
                s.construction.len(),
                if anchor == Anchor::Center { 2 } else { 0 }
            );
            for (dim, width, height, size) in [
                (command.width_constraint, 64., 20., 64.),
                (command.height_constraint, 64., 12., 12.),
            ] {
                let resize = set_dimension_value(&s, dim, size).unwrap();
                for c in solve_edit(&s, None, resize, true).unwrap() {
                    s.apply_change(c);
                }
                let solved = solve_sketch(&s, None);
                assert_eq!(solved.status, SolveStatus::Converged);
                assert_eq!(solved.state, Some(ConstraintState::FullyConstrained));
                assert!(s.point_position(command.anchor).unwrap().distance(at) < 1e-6);
                let (left, bottom) = match anchor {
                    Anchor::Center => (x - width / 2., y - height / 2.),
                    Anchor::Corner => (x, y),
                };
                for (id, (dx, dy)) in command.rectangle.corners.into_iter().zip([
                    (0., 0.),
                    (width, 0.),
                    (width, height),
                    (0., height),
                ]) {
                    let expected = Point2D::new(left + dx, bottom + dy);
                    let actual = s.point_position(id).unwrap();
                    assert!(
                        actual.distance(expected) < 1e-6,
                        "{actual:?}, expected {expected:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn invalid_sizes_and_unrepresentable_corners_are_refused() {
    for (x, w, h) in [
        (0., -1., 5.),
        (0., 5., 0.),
        (0., f64::INFINITY, 5.),
        (0., 5., f64::NAN),
        (f64::MAX, 1., 1.),
        (f64::NAN, 1., 1.),
    ] {
        assert!(dimensioned(
            Anchor::Corner,
            (Uuid::new_v4(), Point2D::new(x, 0.)),
            w,
            h,
            Uuid::new_v4
        )
        .is_none());
    }
}
