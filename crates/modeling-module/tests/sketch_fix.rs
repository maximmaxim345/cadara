use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
    ORIGIN,
};
use modeling_module::operation::sketch_commit::{
    add_constraints, set_dimension_value, AddError, Adding, ValueError,
};
use modeling_module::operation::sketch_edit::trim_changes;
use modeling_module::operation::sketch_fillet::{fillet_changes, CornerSize};
use modeling_module::operation::sketch_solve::{
    apply_solution, sketch_definition, solve_drag, solve_sketch, DragSolve,
};
use modeling_module::operation::Operation;
use modeling_module::session_data::ConstraintKind;
use sketch_solver::SolveStatus;
use uuid::Uuid;

const BOTTOM: Uuid = id(11);
const RIGHT: Uuid = id(12);
const CIRCLE: Uuid = id(15);
const ARC: Uuid = id(16);
const LONE: Uuid = id(6);

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// A free 40 x 20 rectangle of points 1 to 4 and lines 11 to 14 with a circle around point 5, a lone point and an arc.
fn drawn() -> Sketch {
    let at = [
        (10.0, 10.0),
        (50.0, 10.0),
        (50.0, 30.0),
        (10.0, 30.0),
        (30.0, 20.0),
        (70.0, 20.0),
        (90.0, 0.0),
        (100.0, 0.0),
        (90.0, 10.0),
    ];
    let line = |n, start, end| {
        let (start, end) = (id(start), id(end));
        (id(n), SketchEntity::Line { start, end })
    };
    Sketch {
        points: (1..)
            .zip(at)
            .map(|(n, (x, y))| {
                let pos = Point2D::new(x, y);
                (id(n), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: vec![
            line(11, 1, 2),
            line(12, 2, 3),
            line(13, 3, 4),
            line(14, 4, 1),
            (
                CIRCLE,
                SketchEntity::Circle {
                    center: id(5),
                    radius: 4.0,
                },
            ),
            (
                ARC,
                SketchEntity::Arc {
                    center: id(7),
                    start: id(8),
                    end: id(9),
                },
            ),
        ],
        constraints: vec![
            (id(21), SketchConstraint::Horizontal { line: id(11) }),
            (id(22), SketchConstraint::Horizontal { line: id(13) }),
            (id(23), SketchConstraint::Vertical { line: id(12) }),
            (id(24), SketchConstraint::Vertical { line: id(14) }),
        ],
        ..Sketch::default()
    }
}

fn fix(sketch: &Sketch, geometry: &[Uuid]) -> Result<Adding, AddError> {
    let fixes = geometry
        .iter()
        .map(|id| SketchConstraint::Fix { geometry: *id })
        .collect();
    add_constraints(sketch, ConstraintKind::Fix, fixes, None, false)
}

fn fixed(mut sketch: Sketch, geometry: &[Uuid]) -> Sketch {
    let Ok(Adding::Constrains { changes, .. }) = fix(&sketch, geometry) else {
        panic!("the geometry takes a Fix");
    };
    apply(&mut sketch, changes);
    sketch
}

fn apply(sketch: &mut Sketch, changes: Vec<SketchChange>) {
    for change in changes {
        sketch.apply_change(change);
    }
}

fn width(value: f64) -> SketchConstraint {
    SketchConstraint::Distance {
        a: id(1),
        b: id(2),
        value,
        axis: DistanceAxis::Aligned,
    }
}

fn add(sketch: &mut Sketch, n: u128, constraint: SketchConstraint) {
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(n),
        constraint,
    });
}

fn at(sketch: &Sketch, n: u128) -> Point2D {
    sketch.point_position(id(n)).expect("a stored point")
}

fn after_drag(solved: &DragSolve, n: u128) -> Point2D {
    let point = solved.positions.iter().find(|(p, _)| *p == id(n));
    point.expect("a solved point").1
}

/// The sketch with `points` anchored, as projects held them before the Fix constraint.
fn anchored(points: &[u128]) -> Sketch {
    let mut sketch = drawn();
    for n in points {
        sketch.apply_change(SketchChange::SetPointFixed {
            id: id(*n),
            fixed: true,
        });
    }
    sketch
}

#[test]
fn a_fixed_line_circle_arc_and_point_count_as_defined() {
    assert_eq!(sketch_definition(&drawn()).defined, Vec::<Uuid>::new());
    let sketch = fixed(drawn(), &[BOTTOM, CIRCLE, ARC, LONE]);
    let definition = sketch_definition(&sketch);
    assert_eq!(definition.defined, [BOTTOM, CIRCLE, ARC, LONE]);
    assert_eq!(definition.free_points, [id(3), id(4)]);
}

#[test]
fn a_fixed_line_stays_while_the_rest_solves_around_it() {
    let mut sketch = fixed(drawn(), &[BOTTOM]);
    let height = SketchConstraint::Distance {
        a: id(2),
        b: id(3),
        value: 35.0,
        axis: DistanceAxis::Aligned,
    };
    add(&mut sketch, 31, height);
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    apply_solution(&mut sketch, &solved);
    assert_eq!(
        (at(&sketch, 1), at(&sketch, 2)),
        (at(&drawn(), 1), at(&drawn(), 2))
    );
    assert!((at(&sketch, 3).y - 45.0).abs() < 1e-8);
}

#[test]
fn geometry_the_dimensions_define_takes_a_fix_without_over_defining() {
    let mut sketch = drawn();
    add(&mut sketch, 31, width(40.0));
    let on_origin = SketchConstraint::Distance {
        a: ORIGIN,
        b: id(1),
        value: 200.0_f64.sqrt(),
        axis: DistanceAxis::Aligned,
    };
    add(&mut sketch, 32, on_origin);
    let sketch = fixed(sketch, &[BOTTOM, RIGHT, id(13), id(14), CIRCLE, ARC, LONE]);
    let definition = sketch_definition(&sketch);
    assert_eq!(definition.conflicts, Vec::<Uuid>::new());
    assert_eq!(definition.free_points, Vec::<Uuid>::new());
}

#[test]
fn a_dimension_that_would_move_fixed_geometry_conflicts_with_its_fix() {
    let sketch = fixed(drawn(), &[BOTTOM]);
    let (fix, _) = sketch.constraints.last().expect("the Fix was added");
    let typed = add_constraints(
        &sketch,
        ConstraintKind::Dimension,
        vec![width(60.0)],
        None,
        true,
    );
    assert_eq!(typed, Err(AddError::Conflicts(vec![*fix])));
}

#[test]
fn a_dimension_on_fixed_geometry_takes_no_other_value() {
    let mut sketch = drawn();
    add(&mut sketch, 31, width(40.0));
    let sketch = fixed(sketch, &[BOTTOM]);
    assert_eq!(
        set_dimension_value(&sketch, id(31), 60.0),
        Err(ValueError::Unreachable)
    );
}

#[test]
fn fixing_what_is_fixed_releases_it() {
    let mut sketch = fixed(drawn(), &[BOTTOM, CIRCLE]);
    let Ok(Adding::Releases(changes)) = fix(&sketch, &[BOTTOM, CIRCLE]) else {
        panic!("a second Fix lets go");
    };
    apply(&mut sketch, changes);
    assert_eq!(sketch.constraints, drawn().constraints);
}

#[test]
fn fixing_a_fixed_and_a_free_curve_fixes_the_free_one() {
    let sketch = fixed(drawn(), &[CIRCLE]);
    let Ok(Adding::Constrains { changes, .. }) = fix(&sketch, &[BOTTOM, CIRCLE]) else {
        panic!("the line takes a Fix");
    };
    assert!(matches!(
        &changes[..],
        [SketchChange::AddConstraint {
            constraint: SketchConstraint::Fix { geometry: BOTTOM },
            ..
        }]
    ));
}

#[test]
fn the_end_of_a_fixed_line_is_already_fixed() {
    let sketch = fixed(drawn(), &[BOTTOM]);
    assert_eq!(fix(&sketch, &[id(1)]), Err(AddError::Already));
}

#[test]
fn a_drag_out_of_reach_leaves_fixed_geometry_exactly_where_it_was() {
    let mut sketch = fixed(drawn(), &[BOTTOM]);
    let height = SketchConstraint::Distance {
        a: id(2),
        b: id(3),
        value: 20.0,
        axis: DistanceAxis::Aligned,
    };
    add(&mut sketch, 31, height);
    sketch.constraints.retain(|(c, _)| *c != id(23));
    let solved = solve_drag(&sketch, id(3), Point2D::new(200.0, 90.0), &[], &[])
        .expect("the corner swings about the fixed end");
    let after = |n| after_drag(&solved, n);
    assert_eq!((after(1), after(2)), (at(&sketch, 1), at(&sketch, 2)));
    assert!(after(3).x > 60.0, "{:?}", after(3));
}

#[test]
fn a_fixed_point_does_not_follow_the_point_it_snapped_onto() {
    let mut sketch = drawn();
    let meet = SketchConstraint::Coincident { a: LONE, b: id(8) };
    add(&mut sketch, 31, meet);
    sketch.apply_change(SketchChange::SetAutomatic {
        id: id(31),
        snapped: Some(LONE),
    });
    let place = at(&sketch, 8);
    sketch.apply_change(SketchChange::MovePoint {
        id: LONE,
        pos: place,
    });
    let to = Point2D::new(104.0, 6.0);
    let follows = solve_drag(&sketch, id(8), to, &[], &[]).expect("the arc's end moves");
    assert!(after_drag(&follows, 6).distance(to) < 1e-6);

    let sketch = fixed(sketch, &[LONE]);
    let solved = solve_drag(&sketch, id(8), to, &[], &[]).expect("the arc's end moves");
    let after = solved.positions.iter().find(|(p, _)| *p == LONE);
    assert!(after.is_none_or(|(_, at)| *at == place), "{after:?}");
}

#[test]
fn a_sketch_with_contradicting_dimensions_takes_no_fix() {
    let mut sketch = drawn();
    add(&mut sketch, 31, width(40.0));
    add(&mut sketch, 32, width(50.0));
    assert!(matches!(fix(&sketch, &[LONE]), Err(AddError::Inconsistent)));
}

#[test]
fn deleting_fixed_geometry_deletes_its_fix() {
    let mut sketch = fixed(drawn(), &[CIRCLE, LONE]);
    sketch.apply_change(SketchChange::DeleteEntity { id: CIRCLE });
    sketch.apply_change(SketchChange::DeletePoint { id: LONE });
    assert_eq!(sketch.constraints, drawn().constraints);
}

#[test]
fn both_pieces_of_a_split_fixed_line_stay_fixed() {
    let mut sketch = drawn();
    for (n, x) in [(41, 20.0), (43, 40.0)] {
        for (n, y) in [(n, 0.0), (n + 1, 18.0)] {
            let pos = Point2D::new(x, y);
            sketch
                .points
                .push((id(n), SketchPoint { pos, fixed: false }));
        }
        let (start, end) = (id(n), id(n + 1));
        sketch
            .entities
            .push((id(n + 10), SketchEntity::Line { start, end }));
    }
    let mut sketch = fixed(sketch, &[BOTTOM]);
    let mut next = 100;
    let changes = trim_changes(&sketch, BOTTOM, Point2D::new(30.0, 10.0), || {
        next += 1;
        id(next)
    })
    .expect("the middle trims away");
    apply(&mut sketch, changes);
    let pieces: Vec<Uuid> = sketch
        .constraints
        .iter()
        .filter_map(|(_, c)| match c {
            SketchConstraint::Fix { geometry } => Some(*geometry),
            _ => None,
        })
        .collect();
    assert_eq!(pieces.len(), 2);
    let defined = sketch_definition(&sketch).defined;
    assert!(pieces.iter().all(|piece| defined.contains(piece)));
}

#[test]
fn a_fillet_beside_a_fixed_line_still_changes_its_radius() {
    let mut sketch = fixed(drawn(), &[BOTTOM]);
    for radius in [3.0, 6.0] {
        let corner = sketch
            .corner_at(id(2))
            .or_else(|e| sketch.stored_corner(id(50), id(2)).ok_or(e))
            .expect("two lines meet");
        let changes = fillet_changes(&sketch, id(50), &[corner], CornerSize::Radius(radius))
            .expect("the size fits");
        apply(&mut sketch, changes);
        let solved = solve_sketch(&sketch, None);
        assert_eq!(solved.status, SolveStatus::Converged, "radius {radius}");
        apply_solution(&mut sketch, &solved);
    }
    let Some(SketchEntity::Line { start, end }) = sketch.entity(BOTTOM) else {
        panic!("the line stays");
    };
    let (start, end) = (
        sketch.point_position(start).unwrap(),
        sketch.point_position(end).unwrap(),
    );
    assert_eq!(start, Point2D::new(10.0, 10.0));
    assert!(end.distance(Point2D::new(44.0, 10.0)) < 1e-7, "{end:?}");
}

#[test]
fn a_fixed_line_keeps_its_filleted_corner_while_the_other_side_turns() {
    let mut sketch = fixed(drawn(), &[BOTTOM]);
    sketch.constraints.retain(|(c, _)| *c != id(23));
    let corner = sketch.corner_at(id(2)).expect("two lines meet");
    let changes =
        fillet_changes(&sketch, id(50), &[corner], CornerSize::Radius(3.0)).expect("the size fits");
    apply(&mut sketch, changes);
    let solved = solve_drag(&sketch, id(3), Point2D::new(60.0, 30.0), &[], &[])
        .expect("the side turns about the corner");
    let after = |n| after_drag(&solved, n);
    assert!(after(3).distance(Point2D::new(60.0, 30.0)) < 1e-6);
    assert_eq!(after(2), Point2D::new(50.0, 10.0));
}

#[test]
fn a_point_anchored_by_an_old_project_unfixes_like_any_fix() {
    let mut sketch = anchored(&[1]);
    let Ok(Adding::Releases(changes)) = fix(&sketch, &[id(1)]) else {
        panic!("the anchor counts as a Fix");
    };
    assert_eq!(
        changes,
        [SketchChange::SetPointFixed {
            id: id(1),
            fixed: false
        }]
    );
    apply(&mut sketch, changes);
    assert_eq!(sketch, drawn());
}

#[test]
fn a_conflict_with_an_anchored_point_names_the_point() {
    let sketch = anchored(&[1, 2]);
    let Err(AddError::Conflicts(conflicts)) = add_constraints(
        &sketch,
        ConstraintKind::Dimension,
        vec![width(60.0)],
        None,
        false,
    ) else {
        panic!("the anchors hold the width");
    };
    assert_eq!(conflicts, [id(1), id(2)]);
}

#[test]
fn a_line_between_anchored_points_is_not_projected() {
    assert!(!anchored(&[1, 2]).is_projected(BOTTOM));
}
