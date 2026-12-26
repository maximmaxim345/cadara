//! A cube with fillets of its edges.

use super::{add, rect_sketch, Stopped};
use modeling_module::expression::{Expression, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::fillet::{
    ChainEnd, EndRadius, Fillet, FilletChange, FilletTarget, RadiusSet,
};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::{extrude::Extrude, extrude::ExtrudeExtent};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, ModelingTransaction, PersistentData, Step, ToolPreview,
};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::WalkError;
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;
use web_time::Instant;

pub const FILLET: u128 = 9;

/// Where the middles of some edges of [`cube`] lie.
pub const FRONT: [f64; 3] = [5.0, 0.0, 10.0];
pub const BACK: [f64; 3] = [5.0, 10.0, 10.0];
pub const LEFT: [f64; 3] = [0.0, 5.0, 10.0];
pub const UPRIGHT: [f64; 3] = [0.0, 0.0, 5.0];
pub const BELOW: [f64; 3] = [5.0, 0.0, 0.0];

/// A cube 10 wide standing on XY with its corner at the origin.
pub fn cube() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (0.0, 0.0),
            (10.0, 10.0),
        )),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            ..Extrude::default()
        }),
    );
    pd
}

/// The cube with the upright edge at (10, 10) rounded, so its top rim there is one chain of tangent edges.
pub fn rounded_cube() -> PersistentData {
    let mut pd = cube();
    let corner = edge_at(&pd, [10.0, 10.0, 5.0]);
    add(
        &mut pd,
        3,
        ModelingOperation::Fillet(Fillet::new(4.0, FilletTarget::Edges(vec![corner]))),
    );
    pd
}

/// The rim's two straight edges and the arc between them.
pub const RIM: [[f64; 3]; 2] = [[3.0, 10.0, 10.0], [10.0, 3.0, 10.0]];

pub fn edge_at(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the model has an edge there");
    TopoRef {
        name: built.names.name_of(&edge).expect("named").clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&edge),
        adjacency: vec![],
    }
}

pub fn picked(pd: &PersistentData, edges: &[[f64; 3]]) -> Vec<TopoRef> {
    edges.iter().map(|&at| edge_at(pd, at)).collect()
}

/// The end of the chain `edges` lie on that is at `at` in `pd`.
pub fn end_at(pd: &PersistentData, edges: &[[f64; 3]], at: [f64; 3]) -> ChainEnd {
    pd.build()
        .radius_ends(&picked(pd, edges))
        .expect("the edges are one open chain")
        .into_iter()
        .find(|end| (0..3).all(|i| (end.corner.fingerprint.centroid[i] - at[i]).abs() < 1e-6))
        .expect("the chain ends there")
}

/// A fillet of `edges` whose radius goes from `radii[0]` at the end at `start` to `radii[1]` at the other.
pub fn changing(
    pd: &PersistentData,
    edges: &[[f64; 3]],
    start: [f64; 3],
    radii: [f64; 2],
) -> Fillet {
    Fillet {
        end: Some(Box::new(EndRadius {
            radius: radii[1],
            start: end_at(pd, edges, start),
        })),
        ..Fillet::new(radii[0], FilletTarget::Edges(picked(pd, edges)))
    }
}

pub const fn set_id(place: usize) -> Uuid {
    Uuid::from_u128(1000 + place as u128)
}

/// A fillet with one set per entry of `sets`: its radius and the middles of its edges in `pd`.
pub fn fillet(pd: &PersistentData, sets: &[(f64, &[[f64; 3]])]) -> Fillet {
    let mut fillet = Fillet::new(sets[0].0, FilletTarget::Edges(picked(pd, sets[0].1)));
    fillet.more_sets = sets
        .iter()
        .enumerate()
        .skip(1)
        .map(|(place, (radius, edges))| RadiusSet {
            id: set_id(place),
            radius: *radius,
            edges: picked(pd, edges),
            end: None,
        })
        .collect();
    fillet
}

pub fn with(pd: &PersistentData, fillet: Fillet) -> PersistentData {
    let mut pd = pd.clone();
    add(&mut pd, FILLET, ModelingOperation::Fillet(fillet));
    pd
}

pub fn error_of(pd: &PersistentData, fillet: Fillet) -> WalkError {
    let built = with(pd, fillet).build_with(&Stopped(Instant::now()));
    let [error] = built.errors.as_slice() else {
        panic!("{:?}", built.errors);
    };
    error.error.clone()
}

pub fn volume(built: &BuiltModel) -> f64 {
    assert_eq!(built.errors, []);
    built.shape.volume()
}

/// What rounding `length` of a square edge with `radius` takes off.
pub fn rounded_off(length: f64, radius: f64) -> f64 {
    length * radius * radius * (1.0 - PI / 4.0)
}

pub fn edit(change: FilletChange) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: Uuid::from_u128(FILLET),
        change: ModelingChange::Fillet(change),
    }
}

/// Types `text` into `number` of the fillet.
pub fn typed(pd: &mut PersistentData, number: Number, text: &str) {
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(FILLET),
        input: Input::Number(number),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    });
}

/// What the build previews of a drafted `operation` on `pd`.
pub fn previewed(pd: &PersistentData, operation: ModelingOperation) -> ToolPreview {
    let built = pd.build_session(&SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(FILLET),
                name: String::new(),
                operation,
                part_number: None,
                expressions: vec![],
                suppressed: false,
                merged: false,
                piece_marks: vec![],
                joins_touching: true,
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    });
    built.preview.expect("the session previews its draft")
}
