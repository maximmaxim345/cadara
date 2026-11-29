use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_collapse::Collapse;
use modeling_module::operation::sketch_solve::{apply_solution, solve_sketch};
use modeling_module::operation::Operation;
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

#[test]
fn a_line_held_horizontal_and_vertical_collapses() {
    let before = Sketch {
        points: vec![point(1, 0.0, 0.0), point(2, 5.0, 3.0)],
        entities: vec![line(11, 1, 2)],
        ..Sketch::default()
    };
    let mut after = before.clone();
    after.apply_change(add(SketchConstraint::Horizontal { line: id(11) }));
    after.apply_change(add(SketchConstraint::Vertical { line: id(11) }));
    let solved = solve_sketch(&after, None);
    apply_solution(&mut after, &solved);
    assert_eq!(after.new_collapse(&before), Some(Collapse::Curve(id(11))));
}

#[test]
fn a_flat_triangle_collapses_its_region_only_when_it_was_not_flat() {
    let triangle = |apex: f64| Sketch {
        points: vec![point(1, 0.0, 0.0), point(2, 4.0, 0.0), point(3, 2.0, apex)],
        entities: vec![line(11, 1, 2), line(12, 2, 3), line(13, 3, 1)],
        ..Sketch::default()
    };
    let flat = triangle(0.0);
    assert_eq!(
        flat.new_collapse(&triangle(3.0)),
        Some(Collapse::Region(vec![id(11), id(12), id(13)]))
    );
    assert_eq!(flat.new_collapse(&flat), None);
}
