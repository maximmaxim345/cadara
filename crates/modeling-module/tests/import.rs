mod common;
use common::{add, cube};
use modeling_module::inputs::{NoProject, ProjectInputs};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeChange, ExtrudeExtent, RegionSelection};
use modeling_module::operation::import::Import;
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::revolve::Revolve;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::{ImportError, WalkError};
use modeling_module::topo::name::{NameTag, RefSelector, SubshapeKind, TopoName, TopoRef};
use module::DataSection;
use occara::geom::{Point, Vector};
use occara::shape::{Edge, Shape, Wire};
use std::sync::Arc;
use uuid::Uuid;

const IMPORT: u128 = 1;

struct Files(Arc<project::Attachment>);

impl ProjectInputs for Files {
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
            &Edge::line(&a, &b).unwrap(),
            &Edge::line(&b, &c).unwrap(),
            &Edge::line(&c, &d).unwrap(),
            &Edge::line(&d, &a).unwrap(),
        ])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 1.0))
        .unwrap()
    };
    let split = unit_box(0.0).fuse(&unit_box(1.0)).unwrap();
    assert_eq!(split.faces().count(), 10);
    occara::step::write(&occara::step::Product {
        name: "Split box".into(),
        content: occara::step::Content::Part(split),
    })
    .unwrap()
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

/// What the only error of `built` says.
fn only_error(built: &BuiltModel) -> String {
    let [error] = built.errors.as_slice() else {
        panic!("one step fails: {:?}", built.errors);
    };
    error.error.to_string()
}

#[test]
fn an_extrude_without_its_only_face_asks_for_a_region_or_a_face() {
    let (files, id) = bracket();
    let mut pd = imported(id);
    let plate = pd.build_with(&files);
    let flat = plate
        .shape
        .faces()
        .find(|f| f.surface().as_plane().is_some());
    let flat = Shape::from_face(&flat.expect("the plate has flat faces"));
    let face = plate.names.reference(&flat, &plate.shape);
    let extrude = Extrude {
        extent: ExtrudeExtent::Blind { depth: 5.0 },
        regions: RegionSelection::Regions(vec![]),
        faces: vec![face.expect("the face is named")],
        ..Extrude::default()
    };
    add(&mut pd, 2, ModelingOperation::Extrude(extrude));
    let built = pd.build_with(&files);
    assert!(built.errors.is_empty(), "{:?}", built.errors);

    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(2),
        change: ModelingChange::Extrude(ExtrudeChange::SetFaces(vec![])),
    });
    let built = pd.build_with(&files);
    assert_eq!(
        only_error(&built),
        "Pick a sketch region or a face to extrude."
    );
    assert_eq!(built.bodies.len(), 3);
}

#[test]
fn a_revolve_without_a_sketch_asks_for_a_region() {
    let mut pd = PersistentData::default();
    let revolve = Revolve {
        axis: Some(Axis::world(WorldAxis::X)),
        regions: RegionSelection::Regions(vec![]),
        ..Revolve::default()
    };
    add(&mut pd, 2, ModelingOperation::Revolve(revolve));
    assert_eq!(only_error(&pd.build()), "Pick a sketch region to revolve.");
}

#[test]
fn an_extrude_whose_sketch_is_gone_still_says_so() {
    let mut pd = PersistentData::default();
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(77),
        extent: ExtrudeExtent::Blind { depth: 5.0 },
        ..Extrude::default()
    };
    add(&mut pd, 2, ModelingOperation::Extrude(extrude));
    assert_eq!(
        only_error(&pd.build()),
        "The sketch of this extrude was deleted. Pick other regions."
    );
}
