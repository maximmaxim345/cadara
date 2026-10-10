use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::insert::{InsertError, Placement};
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::WalkError;
use modeling_module::topo::name::NameTag;
use occara::shape::Shape;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{add, cube, document_id, insert_of, source_cube};

const INSERT: u128 = 900;

struct Fixed(project::DocumentId, Result<Arc<BuiltModel>, InsertError>);

impl ProjectInputs for Fixed {
    fn built(&self, document: project::DocumentId) -> Result<Arc<BuiltModel>, InsertError> {
        if document == self.0 {
            self.1.clone()
        } else {
            Err(InsertError::Missing)
        }
    }
}

fn bounds(shape: &Shape) -> ([f64; 3], [f64; 3]) {
    shape.mesh().vertices().iter().fold(
        ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]),
        |(lo, hi), v| {
            let p = [v.x(), v.y(), v.z()];
            (
                std::array::from_fn(|i| lo[i].min(p[i])),
                std::array::from_fn(|i| hi[i].max(p[i])),
            )
        },
    )
}

fn assert_near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, e) in actual.iter().zip(expected) {
        assert!((a - e).abs() < 1e-6, "{actual:?} != {expected:?}");
    }
}

#[test]
fn placement_moves_and_turns_the_inserted_model() {
    let id = document_id();
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        INSERT,
        insert_of(
            id,
            Placement {
                translation: [5.0, 0.0, 0.0],
                rotation_deg: [0.0, 0.0, 90.0],
            },
        ),
    );
    let built = pd.build_with(&Fixed(id, Ok(source_cube())));
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (lo, hi) = bounds(&built.shape);
    assert_near(lo, [4.0, 0.0, 0.0]);
    assert_near(hi, [5.0, 1.0, 1.0]);
}

#[test]
fn later_features_leave_the_inserted_model_alone() {
    let id = document_id();
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        INSERT,
        insert_of(
            id,
            Placement {
                translation: [3.5, 0.0, 0.0],
                rotation_deg: [0.0; 3],
            },
        ),
    );
    cube(&mut pd, 3.0, 2);
    let built = pd.build_with(&Fixed(id, Ok(source_cube())));
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.shape.faces().count(), 12);
    let (lo, hi) = bounds(&built.shape);
    assert_near(lo, [3.0, 0.0, 0.0]);
    assert_near(hi, [4.5, 1.0, 1.0]);
}

#[test]
fn unbuildable_source_fails_only_the_insert_step() {
    let id = document_id();
    let mut pd = PersistentData::default();
    add(&mut pd, INSERT, insert_of(id, Placement::default()));
    cube(&mut pd, 3.0, 2);
    let built = pd.build_with(&Fixed(id, Err(InsertError::Cycle)));
    assert_eq!(built.errors.len(), 1);
    assert_eq!(built.errors[0].step, Uuid::from_u128(INSERT));
    assert_eq!(built.errors[0].error, WalkError::Insert(InsertError::Cycle));
    let (lo, _) = bounds(&built.shape);
    assert_near(lo, [3.0, 0.0, 0.0]);
}

#[test]
fn inserted_faces_are_named_after_their_source_faces() {
    let id = document_id();
    let source = source_cube();
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        INSERT,
        insert_of(
            id,
            Placement {
                translation: [0.0, 2.0, 0.0],
                rotation_deg: [30.0, 0.0, 0.0],
            },
        ),
    );
    let built = pd.build_with(&Fixed(id, Ok(Arc::clone(&source))));
    let faces: Vec<Shape> = built.shape.faces().map(|f| Shape::from_face(&f)).collect();
    assert_eq!(faces.len(), 6);
    for face in faces {
        let name = built
            .names
            .name_of(&face)
            .expect("every inserted face is named");
        assert_eq!(name.step, Uuid::from_u128(INSERT));
        assert_eq!(name.tag, NameTag::Inserted);
        assert!(!source.names.resolve(&name.parents[0]).is_empty());
    }
}

#[test]
fn occurrences_keep_the_source_model_and_its_placement() {
    let id = document_id();
    let source = source_cube();
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        INSERT,
        insert_of(
            id,
            Placement {
                translation: [5.0, 0.0, 0.0],
                rotation_deg: [0.0, 0.0, 90.0],
            },
        ),
    );
    let built = pd.build_with(&Fixed(id, Ok(Arc::clone(&source))));
    let [occurrence] = built.occurrences.as_slice() else {
        panic!("one insert gives one occurrence");
    };
    assert_eq!(occurrence.step, Uuid::from_u128(INSERT));
    assert!(Arc::ptr_eq(&occurrence.source, &source));
    let corner = occurrence.placement * nalgebra::Point3::new(1.0, 1.0, 1.0);
    assert!((corner - nalgebra::Point3::new(4.0, 1.0, 1.0)).norm() < 1e-9);
}
