//! What a build leaves out of an assembly too large to show or to solve.

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::build::{BuiltAssembly, JointError, SourceError, MAX_FACES};
use assembly_module::joint::{Joint, JointAxis, JointKind, Snap};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::geom::{Transformation, Vector};
use occara::shape::Compound;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{assembly_of, data_id, edge_at, face_at, source_cube, Fixed};

/// A model of `count` times `source` in a row, unnamed.
fn copies(source: &BuiltModel, count: usize) -> Arc<BuiltModel> {
    let mut shape = Compound::builder();
    for i in 0..count {
        let shift = Transformation::translation(&Vector::new(2.0 * i as f64, 0.0, 0.0));
        shape.add(&source.shape.moved_op(&shift).shape().unwrap());
    }
    Arc::new(BuiltModel {
        shape: shape.build(),
        names: NameRegistry::default().into(),
        ..source.clone()
    })
}

#[test]
fn parts_past_the_most_faces_are_not_shown() {
    let cube = source_cube();
    let faces = MAX_FACES - 8;
    let many = copies(&cube, faces / 6);
    assert_eq!(many.shape.faces().count(), faces);
    let (large, small) = (data_id(), data_id());
    let mut assembly = assembly_of(large, &[(1, 0.0, false), (2, 5.0, false)]);
    assembly.apply(AssemblyTransaction::AddInstance(common::instance(
        3, small, 9.0, false,
    )));
    let sources = Fixed::of(&[(large, many), (small, cube)]);
    let built = assembly.build(None, &sources);
    assert_eq!(
        built.instance_errors,
        [(Uuid::from_u128(2), SourceError::TooManyFaces)]
    );
    assert_eq!(built.model.shape.faces().count(), faces + 6);
    let placed: Vec<f64> = built
        .model
        .occurrences
        .iter()
        .map(|o| o.placement.translation.x)
        .collect();
    assert_eq!(placed, [0.0, 5.0, 9.0], "a part not shown keeps its place");
    assert_eq!(
        SourceError::TooManyFaces.to_string(),
        "Not shown, since an assembly shows at most 200,000 faces. Hide or delete other parts to make room."
    );
}

/// `count` cubes in a chain of hinges along their edges bent into an arc, the last hinged onto the first.
fn ring(count: u32) -> BuiltAssembly {
    let (data, cube) = (data_id(), source_cube());
    let instances: Vec<_> = (0..count)
        .map(|id| (u128::from(id) + 1, f64::from(id), id == 0))
        .collect();
    let mut assembly = assembly_of(data, &instances);
    let snap = |instance: u32, edge| {
        Some(Box::new(Snap::new(
            Uuid::from_u128(u128::from(instance) + 1),
            SnapGeometry::EdgeMidpoint(edge_at(&cube, edge)),
            Some(face_at(&cube, [0.5, 0.0, 0.5])),
        )))
    };
    for i in 0..count {
        assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: Uuid::from_u128(10_000 + u128::from(i)),
            name: format!("Hinge {i}"),
            kind: JointKind::Revolute,
            axis: JointAxis::Y,
            flip: true,
            angle_deg: 180.0 - 180.0 / f64::from(count),
            first: snap((i + 1) % count, [0.0, 0.0, 0.5]),
            second: snap(i, [1.0, 0.0, 0.5]),
            ..Joint::default()
        }));
    }
    assembly.build(None, &Fixed::of(&[(data, cube)]))
}

#[test]
fn a_joint_closing_a_loop_of_too_many_parts_says_so() {
    let built = ring(450);
    assert_eq!(
        built.joint_errors,
        [(Uuid::from_u128(10_449), JointError::TooLarge)]
    );
    assert_eq!(built.model.occurrences.len(), 450);
    assert!(built.instance_errors.is_empty());
}

#[test]
fn a_loop_of_twenty_parts_closes() {
    let built = ring(20);
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
}
