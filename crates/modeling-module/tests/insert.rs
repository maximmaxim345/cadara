use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::insert::{Insert, InsertError, InsertSource, Placement};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::NameTag;
use modeling_module::ModelingModule;
use module::DataSection;
use occara::shape::Shape;
use std::sync::Arc;
use uuid::Uuid;

const INSERT: u128 = 900;

fn add(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: format!("Step {id}"),
        operation,
    }));
}

fn square_sketch(x0: f64, id_base: u128) -> Sketch {
    let corners = [(x0, 0.0), (x0 + 1.0, 0.0), (x0 + 1.0, 1.0), (x0, 1.0)];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(id_base + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(id_base + 10 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(id_base + i),
                        end: Uuid::from_u128(id_base + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
    }
}

/// A unit cube with its corner at (`x0`, 0, 0), built from steps `base` and `base + 1`.
fn cube(pd: &mut PersistentData, x0: f64, base: u128) {
    add(
        pd,
        base,
        ModelingOperation::Sketch(square_sketch(x0, base * 100)),
    );
    add(
        pd,
        base + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(base),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            mode: ExtrudeMode::Add,
            regions: RegionSelection::All,
        }),
    );
}

fn document_id() -> project::DocumentId {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    *view.create_document(&mut cb, "/source".try_into().unwrap())
}

struct Fixed(project::DocumentId, Result<Arc<BuiltModel>, InsertError>);

impl InsertSource for Fixed {
    fn built(&self, document: project::DocumentId) -> Result<Arc<BuiltModel>, InsertError> {
        if document == self.0 {
            self.1.clone()
        } else {
            Err(InsertError::Missing)
        }
    }
}

fn insert_of(source: project::DocumentId, placement: Placement) -> ModelingOperation {
    ModelingOperation::Insert(Insert {
        source,
        placement,
        grounded: false,
    })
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

fn source_cube() -> Arc<BuiltModel> {
    let mut source = PersistentData::default();
    cube(&mut source, 0.0, 1);
    Arc::new(source.build())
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
    assert_eq!(built.errors[0].message, InsertError::Cycle.to_string());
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
