use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::insert::{Insert, InsertError, InsertTarget, Placement};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::step_error::WalkError;
use modeling_module::ModelingModule;
use modeling_workspace::inserts::{design_of, placement_beside, users_of, ViewInputs};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

struct Fixture {
    reg: project::ModuleRegistry,
    project: project::Project,
    documents: Vec<(project::DocumentId, project::DataId)>,
}

impl Fixture {
    fn new() -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        Self {
            reg,
            project: project::Project::new(),
            documents: vec![],
        }
    }

    fn view(&self) -> Arc<project::ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    /// Adds an empty design document and returns its index.
    fn document(&mut self) -> usize {
        let view = self.view();
        let mut cb = project::ChangeBuilder::from(&*view);
        let path = format!("/doc{}", self.documents.len());
        let doc =
            view.create_document::<ModelingModule>(&mut cb, path.as_str().try_into().unwrap());
        let (id, data) = (doc.id, doc.primary);
        self.project.apply_changes(cb, &self.reg).unwrap();
        self.documents.push((id, data));
        self.documents.len() - 1
    }

    fn id(&self, document: usize) -> project::DocumentId {
        self.documents[document].0
    }

    fn add(&mut self, document: usize, step: u128, operation: ModelingOperation) {
        let view = self.view();
        let data = view
            .open_data_by_id::<ModelingModule>(self.documents[document].1)
            .unwrap();
        let mut cb = project::ChangeBuilder::from(&data);
        data.apply_persistent(
            ModelingTransaction::Create(Create {
                id: Uuid::from_u128(step),
                before: None,
                name: format!("Step {step}"),
                operation,
                part_number: None,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// Adds a unit cube with its corner at (`x0`, 0, 0) as steps `step` and `step + 1`.
    fn cube(&mut self, document: usize, x0: f64, step: u128) {
        let corners = [(x0, 0.0), (x0 + 1.0, 0.0), (x0 + 1.0, 1.0), (x0, 1.0)];
        let base = step * 100;
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: corners
                .iter()
                .enumerate()
                .map(|(i, (x, y))| {
                    (
                        Uuid::from_u128(base + i as u128),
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
                        Uuid::from_u128(base + 10 + i),
                        SketchEntity::Line {
                            start: Uuid::from_u128(base + i),
                            end: Uuid::from_u128(base + (i + 1) % 4),
                        },
                    )
                })
                .collect(),
            constraints: vec![],
            construction: vec![],
            dimension_labels: vec![],
            driven: vec![],
            patterns: vec![],
        };
        self.add(document, step, ModelingOperation::Sketch(sketch));
        self.add(
            document,
            step + 1,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(step),
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(ExtrudeMode::Add),
                regions: RegionSelection::All,
                faces: Vec::new(),
            }),
        );
    }

    fn insert(&mut self, document: usize, step: u128, source: usize, dx: f64) {
        let source = self.id(source);
        self.add(
            document,
            step,
            ModelingOperation::Insert(Insert {
                source,
                placement: Placement {
                    translation: [dx, 0.0, 0.0],
                    rotation_deg: [0.0; 3],
                },
                grounded: false,
                target: InsertTarget::Whole,
            }),
        );
    }
}

fn min_x(shape: &occara::shape::Shape) -> f64 {
    shape
        .mesh()
        .vertices()
        .iter()
        .fold(f64::INFINITY, |lo, v| lo.min(v.x()))
}

/// A cube, a document inserting it, and one inserting that, plus an unrelated cube.
fn chain() -> (Fixture, [usize; 4]) {
    let mut f = Fixture::new();
    let [part, sub, top, other] = [f.document(), f.document(), f.document(), f.document()];
    f.cube(part, 0.0, 1);
    f.insert(sub, 10, part, 2.0);
    f.insert(top, 20, sub, 3.0);
    f.cube(other, 0.0, 1);
    (f, [part, sub, top, other])
}

#[test]
fn users_include_documents_inserting_through_others() {
    let (f, [part, sub, top, _]) = chain();
    let view = f.view();
    assert_eq!(
        users_of(&view, f.id(part)),
        BTreeSet::from([f.id(sub), f.id(top)])
    );
    assert!(users_of(&view, f.id(top)).is_empty());
}

#[test]
fn nested_inserts_add_up_their_placements() {
    let (f, [_, _, top, _]) = chain();
    let view = f.view();
    let inserts = ViewInputs::of_view(&view, f.id(top));
    let built = design_of(&view, f.id(top)).unwrap().build_with(&inserts);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((min_x(&built.shape) - 5.0).abs() < 1e-6);
}

#[test]
fn new_inserts_sit_beside_earlier_parts() {
    let (mut f, [part, sub, _, other]) = chain();
    let empty = f.document();
    let view = f.view();
    let built = |document: usize| {
        let inserts = ViewInputs::of_view(&view, f.id(document));
        design_of(&view, f.id(document))
            .unwrap()
            .build_with(&inserts)
    };
    assert_eq!(
        placement_beside(&built(empty), &built(part)),
        Placement::default()
    );
    let beside = placement_beside(&built(sub), &built(other));
    assert_eq!(beside.translation, [13.0, 0.0, 0.0]);
}

#[test]
fn editing_an_inserted_document_invalidates_its_users() {
    let (mut f, [part, _, top, other]) = chain();
    let before = f.view();
    let (tracked, recorder) = project::TrackedProjectView::new(Arc::clone(&before));
    let inserts = ViewInputs::of_tracked(&tracked, f.id(top));
    let _ = design_of(&before, f.id(top)).unwrap().build_with(&inserts);
    let validator = recorder.freeze();

    f.cube(other, 4.0, 3);
    assert!(validator.is_cache_valid(&before, &f.view()));
    let unrelated = f.view();
    f.cube(part, 4.0, 3);
    assert!(!validator.is_cache_valid(&unrelated, &f.view()));
}

#[test]
fn inserting_a_user_fails_as_a_cycle() {
    let (mut f, [part, _, top, _]) = chain();
    f.insert(part, 30, top, 0.0);
    let view = f.view();
    let inserts = ViewInputs::of_view(&view, f.id(part));
    let built = design_of(&view, f.id(part)).unwrap().build_with(&inserts);
    assert_eq!(built.errors.len(), 1);
    assert_eq!(built.errors[0].step, Uuid::from_u128(30));
    assert_eq!(built.errors[0].error, WalkError::Insert(InsertError::Cycle));
}
