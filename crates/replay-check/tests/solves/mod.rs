//! Sketches holding constraints no baseline has solve to the same bits on every platform and on
//! the web (`docs/specs/saved-format.md` section 13), also when the change replays its stored
//! solve.

use modeling_module::expression::{Expression, Units};
use modeling_module::number::Input;
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    Create, ModelingTransaction, PersistentData, Settled, SettledPoint,
};
use module::DataSection;
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

const SKETCH: Uuid = id(1);
const LENGTH: Uuid = id(2);

fn point(n: u128, x: f64, y: f64) -> (Uuid, SketchPoint) {
    let pos = Point2D::new(x, y);
    (id(n), SketchPoint { pos, fixed: false })
}

const fn line(n: u128, start: u128, end: u128) -> (Uuid, SketchEntity) {
    let (start, end) = (id(start), id(end));
    (id(n), SketchEntity::Line { start, end })
}

const fn length(a: u128, b: u128, value: f64) -> (Uuid, SketchConstraint) {
    let (a, b, axis) = (id(a), id(b), DistanceAxis::Aligned);
    (LENGTH, SketchConstraint::Distance { a, b, value, axis })
}

/// Types `text` into the length of `sketch`, which solves it, and checks where its points settle.
fn check(sketch: Sketch, text: &str, points: &[(u128, f64, f64)]) {
    wasm_libc::init();
    let mut part = PersistentData::default();
    part.apply(ModelingTransaction::Create(Create {
        id: SKETCH,
        before: None,
        name: "Sketch".into(),
        operation: ModelingOperation::Sketch(sketch),
        part_number: None,
    }));
    let typed = ModelingTransaction::SetExpression {
        step_id: SKETCH,
        input: Input::Dimension(LENGTH),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    };
    let stored = part.settled(vec![typed.clone()]).remove(0);
    let ModelingTransaction::SetExpression {
        settled: Some(settled),
        ..
    } = &stored
    else {
        panic!("the length solved the sketch");
    };
    let points = points
        .iter()
        .map(|&(n, x, y)| SettledPoint(id(n), x, y))
        .collect();
    assert_eq!(
        *settled,
        Settled {
            points,
            radii: vec![]
        }
    );

    let mut solved = part.clone();
    solved.apply(typed);
    part.apply(stored);
    assert_eq!(solved.steps(), part.steps());
}

/// A line drawn on from a fixed one, tangent to a fixed circle.
#[wasm_bindgen_test(unsupported = test)]
fn a_fixed_line_and_circle() {
    let fix = |n, geometry| {
        (
            id(n),
            SketchConstraint::Fix {
                geometry: id(geometry),
            },
        )
    };
    let tangent = SketchConstraint::Tangent {
        a: id(21),
        b: id(22),
        internal: false,
    };
    let circle = SketchEntity::Circle {
        center: id(13),
        radius: 3.3,
    };
    let sketch = Sketch {
        points: vec![
            point(10, 0.3, 0.7),
            point(11, 11.1, 4.9),
            point(12, 25.0, 6.0),
            point(13, 20.2, 9.4),
        ],
        entities: vec![line(20, 10, 11), line(21, 11, 12), (id(22), circle)],
        constraints: vec![
            fix(30, 20),
            fix(31, 22),
            (id(32), tangent),
            length(11, 12, 14.0),
        ],
        ..Sketch::default()
    };
    check(
        sketch,
        "17.3",
        &[(12, 28.258111707428093, 7.111154141035948)],
    );
}
