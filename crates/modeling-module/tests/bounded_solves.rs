//! A sketch that takes more than `sketch_solver::MAX_WORK` to solve keeps its geometry, and
//! whoever asked for the solve is told (`docs/specs/saved-format.md` section 11).

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::Input;
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_commit::{set_dimension_value, ValueError};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::sketch_solve::{
    classify_addition, converged_moves, solve_sketch, Addition, TOO_LARGE_TO_SOLVE,
};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use module::DataSection;
use sketch_solver::SolveStatus;
use uuid::Uuid;

const START: Uuid = Uuid::from_u128(1);
const END: Uuid = Uuid::from_u128(2);
const APART: Uuid = Uuid::from_u128(4);

const fn stored(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

/// `levels` construction triangles, each around the mirror image of a corner of the one before
/// about a line of its own. Gives the last image, which reads hundreds of points.
fn images(sketch: &mut Sketch, levels: u32, first: u128, x: f64) -> Uuid {
    let id = |k: u128| Uuid::from_u128(first + k);
    let mut image = (id(0), stored(x, 1.0));
    for level in 1..=levels {
        let own = u128::from(level) * 100;
        let (polygon, axis, pattern) = (id(own), id(own + 1), id(own + 2));
        let (start, end) = (id(own + 3), id(own + 4));
        let part = |part| polygon_part(polygon, part);
        // Each change places all polygons and patterns of its sketch anew, so every level is made
        // in a sketch of its own.
        let (at, mut alone) = (image.1.pos, Sketch::default());
        // Corner 1 lies 3 mm right of the center and the line halfway, so the image is on the center.
        alone.points.extend([
            image,
            (part(PolygonPart::Corner(0)), stored(at.x - 1.5, at.y - 2.6)),
            (start, stored(at.x + 1.5, at.y - 5.0)),
            (end, stored(at.x + 1.5, at.y + 5.0)),
        ]);
        let line = SketchEntity::Line { start, end };
        alone.entities.push((axis, line));
        alone.apply_change(SketchChange::SetPolygon {
            id: polygon,
            polygon: SketchPolygon {
                center: image.0,
                sides: 3,
                fit: PolygonFit::Inscribed,
            },
        });
        alone.apply_change(SketchChange::SetPattern {
            id: pattern,
            pattern: SketchPattern {
                sources: vec![part(PolygonPart::Side(1))],
                kind: PatternKind::Mirror { axis },
                mixed_ids: false,
            },
        });
        // The next level brings its center, the last one has none after it.
        let next = copy_id(pattern, part(PolygonPart::Corner(1)), 1);
        let pos = alone.point_position(next).expect("the image is placed");
        image = (next, SketchPoint { pos, fixed: false });
        alone.points.retain(|(id, _)| *id != next);
        sketch.points.append(&mut alone.points);
        sketch.entities.append(&mut alone.entities);
        sketch.polygons.append(&mut alone.polygons);
        sketch.patterns.append(&mut alone.patterns);
    }
    sketch.points.push(image);
    // Hundreds of closed curves across each other would take minutes to split into regions.
    sketch.construction = sketch.entities.iter().map(|(id, _)| *id).collect();
    image.0
}

fn distance(a: Uuid, b: Uuid, value: f64) -> SketchConstraint {
    SketchConstraint::Distance {
        a,
        b,
        value,
        axis: DistanceAxis::Aligned,
    }
}

/// Two images held apart by one dimension, so its equation reads every point of both, with a
/// line of its own beside them.
fn heavy(levels: u32) -> Sketch {
    let mut sketch = Sketch::default();
    let a = images(&mut sketch, levels, 100_000, 0.0);
    let b = images(&mut sketch, levels, 200_000, 200.0);
    sketch.constraints.push((APART, distance(a, b, 150.0)));
    sketch.points.push((START, stored(300.0, 0.0)));
    sketch.points.push((END, stored(340.0, 9.0)));
    let line = SketchEntity::Line {
        start: START,
        end: END,
    };
    sketch.entities.push((Uuid::from_u128(3), line));
    sketch
}

#[test]
fn a_sketch_too_large_to_solve_stays_as_it_was() {
    let sketch = heavy(165);
    assert_eq!(solve_sketch(&sketch, None).status, SolveStatus::TooLarge);
    assert!(converged_moves(&sketch).is_empty());
    let added = SketchChange::AddConstraint {
        id: Uuid::from_u128(5),
        constraint: distance(START, END, 9.0),
    };
    assert_eq!(classify_addition(&sketch, &[added]), Addition::TooLarge);
    assert_eq!(
        set_dimension_value(&sketch, APART, 149.0),
        Err(ValueError::TooLarge)
    );
}

#[test]
fn a_step_too_large_to_solve_fails_and_keeps_its_geometry() {
    let sketch = heavy(165);
    let mut data = PersistentData::default();
    let step = Uuid::from_u128(9);
    data.apply(ModelingTransaction::Create(Create {
        id: step,
        before: None,
        name: "Sketch".into(),
        operation: ModelingOperation::Sketch(sketch),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    data.apply(ModelingTransaction::SetParameter(Parameter::new(
        "apart", "149 mm",
    )));
    data.apply(ModelingTransaction::SetExpression {
        step_id: step,
        input: Input::Dimension(APART),
        expression: Some(Expression::new("apart", Units::default())),
        settled: None,
    });
    let built = data.build();
    let errors: Vec<String> = built.errors.iter().map(|e| e.error.to_string()).collect();
    assert!(errors.iter().any(|e| e == TOO_LARGE_TO_SOLVE));
}

#[test]
fn a_smaller_sketch_of_the_same_kind_solves() {
    let sketch = heavy(2);
    assert_eq!(solve_sketch(&sketch, None).status, SolveStatus::Converged);
    assert!(!converged_moves(&sketch).is_empty());
}
