use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::step_error::{
    ChamferError, FilletError, PickedEdge, StepError, StepWarning, WalkError,
};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use uuid::Uuid;
use web_time::Instant;

mod common;
use common::{add, rect_sketch, Stopped};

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
    pd.build_with(&Stopped(Instant::now())).errors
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
fn a_fillet_too_large_for_its_sharp_edge_names_the_sharp_edge_beside_a_smooth_one() {
    let errors = errors_with(&[SMOOTH, SHARP], |edges| {
        ModelingOperation::Fillet(Fillet {
            radius: 5.0,
            target: FilletTarget::Edges(edges),
        })
    });
    let [StepError { error, .. }] = errors.as_slice() else {
        panic!("{errors:?}");
    };
    assert!(
        matches!(
            error,
            WalkError::Fillet(FilletError::TooLarge {
                edge: PickedEdge(Some(1)),
                ..
            })
        ),
        "{error:?}"
    );
}

#[test]
fn a_fillet_on_a_smooth_and_a_sharp_edge_rounds_the_sharp_one_and_counts_the_smooth_one() {
    let mut pd = rounded_cube();
    let picked = vec![edge_at(&pd, SMOOTH), edge_at(&pd, SHARP)];
    add(
        &mut pd,
        4,
        ModelingOperation::Fillet(Fillet {
            radius: 0.2,
            target: FilletTarget::Edges(picked),
        }),
    );
    let built = pd.build();
    assert_eq!(built.errors, vec![]);
    assert_eq!(
        built.warnings,
        vec![StepWarning {
            step: Uuid::from_u128(4),
            message: "1 picked edge joins its faces smoothly and stays as it is.".into(),
            accept: None,
            pick_again: Some(FilletError::SmoothEdge.into()),
        }]
    );
}

#[test]
fn a_fillet_seeded_from_a_cylinder_face_takes_its_rims_without_the_seam() {
    let mut pd = PersistentData::default();
    let center = Uuid::from_u128(100);
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: vec![(
                center,
                SketchPoint {
                    pos: Point2D::new(0.0, 0.0),
                    fixed: false,
                },
            )],
            entities: vec![(
                Uuid::from_u128(110),
                SketchEntity::Circle {
                    center,
                    radius: 1.0,
                },
            )],
            ..Sketch::default()
        }),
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
    let built = pd.build();
    let side = built
        .shape
        .faces()
        .map(|f| NameRegistry::fingerprint(&Shape::from_face(&f)))
        .find(|f| (f.centroid[2] - 1.0).abs() < 1e-6)
        .expect("the cylinder has a side face");
    let rims = built.face_boundary_edges(&[side]).concat();
    assert_eq!(rims.len(), 2);
    add(
        &mut pd,
        3,
        ModelingOperation::Fillet(Fillet {
            radius: 0.1,
            target: FilletTarget::Edges(rims),
        }),
    );
    let built = pd.build();
    assert_eq!((built.errors, built.warnings), (vec![], vec![]));
}

#[test]
fn a_fillet_seeded_from_a_face_beside_a_fillet_takes_its_sharp_edges_only() {
    let mut pd = rounded_cube();
    let built = pd.build();
    let back = built
        .shape
        .faces()
        .map(|f| NameRegistry::fingerprint(&Shape::from_face(&f)))
        .find(|f| (f.centroid[1] - 2.0).abs() < 1e-6 && f.centroid[0] < 1.0)
        .expect("the box has a back face beside the fillet");
    let edges = built.face_boundary_edges(&[back]).concat();
    assert_eq!(edges.len(), 3);
    add(
        &mut pd,
        4,
        ModelingOperation::Fillet(Fillet {
            radius: 0.1,
            target: FilletTarget::Edges(edges),
        }),
    );
    let built = pd.build();
    assert_eq!((built.errors, built.warnings), (vec![], vec![]));
}
