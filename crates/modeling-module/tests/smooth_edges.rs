use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::step_error::{ChamferError, FilletError, StepError, WalkError};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

/// A 2 x 2 x 2 box standing on the XY plane with its edge at x = y = 2 rounded by 0.5.
fn rounded_cube() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (0.0, 0.0),
            (2.0, 2.0),
        )),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 2.0 },
            ..Extrude::default()
        }),
    );
    let corner = edge_at(&pd, [2.0, 2.0, 1.0]);
    add(
        &mut pd,
        3,
        ModelingOperation::Fillet(Fillet {
            radius: 0.5,
            target: FilletTarget::Edges(vec![corner]),
        }),
    );
    pd
}

fn edge_at(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the box has an edge there");
    TopoRef {
        name: built.names.name_of(&edge).expect("named").clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&edge),
        adjacency: vec![],
    }
}

const SMOOTH: [f64; 3] = [1.5, 2.0, 1.0];
const SHARP: [f64; 3] = [1.0, 0.0, 2.0];

fn errors_with(
    edges: &[[f64; 3]],
    operation: impl FnOnce(Vec<TopoRef>) -> ModelingOperation,
) -> Vec<StepError> {
    let mut pd = rounded_cube();
    let picked = edges.iter().map(|&at| edge_at(&pd, at)).collect();
    add(&mut pd, 4, operation(picked));
    pd.build().errors
}

fn failure(error: impl Into<WalkError>) -> Vec<StepError> {
    vec![StepError {
        step: Uuid::from_u128(4),
        error: error.into(),
        suppressed: None,
    }]
}

#[test]
fn a_fillet_on_the_side_of_a_fillet_names_the_smooth_edge() {
    let errors = errors_with(&[SMOOTH], |edges| {
        ModelingOperation::Fillet(Fillet {
            radius: 0.2,
            target: FilletTarget::Edges(edges),
        })
    });
    assert_eq!(errors, failure(FilletError::SmoothEdge));
}

#[test]
fn a_chamfer_on_the_side_of_a_fillet_names_the_smooth_edge() {
    let errors = errors_with(&[SMOOTH], |edges| {
        ModelingOperation::Chamfer(Chamfer {
            distance: 0.2,
            target: ChamferTarget::Edges(edges),
        })
    });
    assert_eq!(errors, failure(ChamferError::SmoothEdge));
}

#[test]
fn a_fillet_too_large_for_its_sharp_edge_blames_the_kernel_beside_a_smooth_edge() {
    let errors = errors_with(&[SMOOTH, SHARP], |edges| {
        ModelingOperation::Fillet(Fillet {
            radius: 5.0,
            target: FilletTarget::Edges(edges),
        })
    });
    assert_eq!(errors, failure(FilletError::Kernel));
}
