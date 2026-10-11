mod common;
use common::{add, cube};
use modeling_module::inputs::{NoProject, ProjectInputs};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::import::Import;
use modeling_module::operation::insert::InsertError;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::{ImportError, WalkError};
use modeling_module::topo::name::{NameTag, RefSelector, SubshapeKind, TopoName, TopoRef};
use occara::geom::{Point, Vector};
use occara::shape::{Edge, Wire};
use std::sync::Arc;
use uuid::Uuid;

const IMPORT: u128 = 1;

struct Files(Arc<project::Attachment>);

impl ProjectInputs for Files {
    fn built(&self, _document: project::DocumentId) -> Result<Arc<BuiltModel>, InsertError> {
        Err(InsertError::Missing)
    }

    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Some(Arc::clone(&self.0))
    }
}

/// `bytes` as the only attachment of a project.
fn attached(bytes: Vec<u8>) -> (Files, project::AttachmentId) {
    let reg = project::ModuleRegistry::new();
    let mut project = project::Project::new();
    let mut cb = project::ChangeBuilder::from(&project);
    let id = cb.add_attachment(bytes);
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    (Files(Arc::clone(view.attachment(id).unwrap())), id)
}

/// The bracket fixture of occara: a plate and two pins, as an attachment.
fn bracket() -> (Files, project::AttachmentId) {
    attached(include_bytes!("../../occara/tests/data/bracket.step").to_vec())
}

fn imported(attachment: project::AttachmentId) -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        IMPORT,
        ModelingOperation::Import(Import {
            attachment,
            file_name: "bracket.step".into(),
        }),
    );
    pd
}

#[test]
fn imported_solids_become_bodies_named_by_part() {
    let (files, id) = bracket();
    let built = imported(id).build_with(&files);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let names: Vec<String> = built.bodies.iter().map(|b| b.default_name()).collect();
    assert_eq!(names, ["Plate", "Pin", "Pin"]);
}

#[test]
fn later_steps_reference_imported_edges() {
    let (files, id) = bracket();
    let mut pd = imported(id);
    let first = pd.build_with(&files);
    let edge = TopoName {
        step: Uuid::from_u128(IMPORT),
        kind: SubshapeKind::Edge,
        tag: NameTag::Imported { body: 0, index: 0 },
        parents: vec![],
    };
    let fingerprint = first.names.resolve(&edge)[0].fingerprint;
    add(
        &mut pd,
        2,
        ModelingOperation::Chamfer(Chamfer {
            distance: 1.0,
            target: ChamferTarget::Edges(vec![TopoRef {
                name: edge,
                selector: RefSelector::Single,
                fingerprint,
                adjacency: vec![],
            }]),
        }),
    );
    let built = pd.build_with(&files);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.shape.faces().count(), first.shape.faces().count() + 1);
}

#[test]
fn a_missing_file_fails_the_import() {
    let (_, id) = bracket();
    let built = imported(id).build_with(&NoProject);
    assert_eq!(built.errors.len(), 1);
    assert_eq!(
        built.errors[0].error,
        WalkError::Import(ImportError::MissingFile)
    );
    assert!(built.bodies.is_empty());
}

/// Two unit boxes side by side, fused without merging, so the solid has 10 faces.
fn split_box_step() -> Vec<u8> {
    let unit_box = |x0: f64| {
        let p = |x: f64, y: f64| Point::new(x, y, 0.0);
        let (a, b, c, d) = (p(x0, 0.0), p(x0 + 1.0, 0.0), p(x0 + 1.0, 1.0), p(x0, 1.0));
        Wire::new(&[
            &Edge::line(&a, &b),
            &Edge::line(&b, &c),
            &Edge::line(&c, &d),
            &Edge::line(&d, &a),
        ])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 1.0))
    };
    let split = unit_box(0.0).fuse(&unit_box(1.0));
    assert_eq!(split.faces().count(), 10);
    let path = std::env::temp_dir().join(format!("cadara-split-box-{}.step", std::process::id()));
    split.write_step(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    bytes
}

#[test]
fn an_unrelated_extrude_keeps_the_split_faces_of_an_import() {
    let (files, attachment) = attached(split_box_step());
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        IMPORT,
        ModelingOperation::Import(Import {
            attachment,
            file_name: "split.step".into(),
        }),
    );
    cube(&mut pd, 5.0, 2);
    let built = pd.build_with(&files);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.shape.faces().count(), 10 + 6);
}
