mod common;
use common::{add, cube};
use modeling_module::expression::LengthUnit;
use modeling_module::inputs::{NoProject, ProjectInputs};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::import::{
    contents, read_ahead, FileFormat, FilePart, Import, Scale,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::step_error::{ImportError, WalkError};
use modeling_module::topo::name::{NameTag, RefSelector, SubshapeKind, TopoName, TopoRef};
use occara::geom::{Direction, Point, Vector};
use occara::shape::{Compound, Edge, Shape, Wire};
use occara::step::ReadWatch;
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
            placed_as_written: true,
            part: None,
            names: None,
            format: FileFormat::Step,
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
            placed_as_written: true,
            part: None,
            names: None,
            format: FileFormat::Step,
        }),
    );
    cube(&mut pd, 5.0, 2);
    let built = pd.build_with(&files);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.shape.faces().count(), 10 + 6);
}

#[test]
fn a_file_read_ahead_is_not_read_again() {
    let bytes = include_bytes!("../../occara/tests/data/bracket.step");
    let file = Arc::new(project::Attachment::new(bytes.to_vec()));
    let outline = read_ahead(&file, &ReadWatch::new()).unwrap();
    assert!(outline.is_ok(), "{outline:?}");
    let kept = contents(&file);
    let built = imported(file.id()).build_with(&Files(Arc::clone(&file)));
    assert_eq!(built.bodies.len(), 3);
    assert!(Arc::ptr_eq(&contents(&file), &kept));
    let stopped = ReadWatch::new();
    stopped.stop();
    let again = read_ahead(&file, &stopped).expect("the kept read needs no new one");
    assert!(again.is_ok(), "{again:?}");
}

#[test]
fn a_stopped_read_keeps_nothing() {
    let bytes = include_bytes!("../../occara/tests/data/bracket.step");
    let file = project::Attachment::new(bytes.to_vec());
    let watch = ReadWatch::new();
    watch.stop();
    assert_eq!(read_ahead(&file, &watch), None);
    assert!(
        contents(&file).is_ok(),
        "a later step reads the file itself"
    );
}

#[test]
fn a_file_no_step_can_import_is_refused_before_it_is_added() {
    let file = project::Attachment::new(b"no STEP file".to_vec());
    assert_eq!(
        read_ahead(&file, &ReadWatch::new()),
        Some(Err(ImportError::Unreadable))
    );
}

/// A STEP file whose only part lies in the file `wheel.step`.
fn master_file() -> Vec<u8> {
    let base = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let file = occara::step::write(&occara::step::Product {
        name: "Wheel".into(),
        content: occara::step::Content::Part(Shape::cylinder(&base, 1.0, 2.0).unwrap()),
    })
    .unwrap();
    let text = String::from_utf8(file).unwrap();
    let (before, shape) = text
        .split_once("ADVANCED_BREP_SHAPE_REPRESENTATION('',(")
        .unwrap();
    let (frame, rest) = shape.split_once(',').unwrap();
    let (_, context) = rest.split_once(')').unwrap();
    let text = format!("{before}SHAPE_REPRESENTATION('',({frame}){context}");
    let (before, _) = text.split_once(" = PRODUCT_DEFINITION(").unwrap();
    let definition = before.rsplit('\n').next().unwrap();
    let reference = format!(
        "#90001 = DOCUMENT_TYPE('geometry');\n\
         #90002 = DOCUMENT_FILE('wheel.step','','',#90001,'',$);\n\
         #90003 = APPLIED_DOCUMENT_REFERENCE(#90002,'',({definition}));\n"
    );
    let end = text.rfind("ENDSEC;").unwrap();
    format!("{}{reference}{}", &text[..end], &text[end..]).into_bytes()
}

#[test]
fn a_file_of_parts_in_other_files_names_them() {
    let file = project::Attachment::new(master_file());
    let error = read_ahead(&file, &ReadWatch::new()).unwrap().unwrap_err();
    assert_eq!(error, ImportError::OtherFiles(vec!["wheel.step".into()]));
    assert_eq!(
        error.to_string(),
        "The parts of the imported file lie in other files: wheel.step. Import those instead."
    );
}

#[test]
fn a_part_of_a_file_warns_of_its_own_loose_surfaces_alone() {
    use occara::step::{Content, Product, IDENTITY};
    let base = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let rod = |radius| Shape::cylinder(&base, radius, 2.0).unwrap();
    let face = Shape::from_face(&rod(5.0).faces().next().unwrap());
    let plate = Compound::builder().add(&rod(1.0)).add(&face).build();
    let part = |name: &str, shape| Product {
        name: name.into(),
        content: Content::Part(shape),
    };
    let file = occara::step::write(&Product {
        name: "Rig".into(),
        content: Content::Assembly(vec![
            (IDENTITY, part("Plate", plate)),
            (IDENTITY, part("Pin", rod(2.0))),
        ]),
    })
    .unwrap();
    let (files, attachment) = attached(file);
    let warnings = |product: &str| {
        let mut pd = PersistentData::default();
        add(
            &mut pd,
            IMPORT,
            ModelingOperation::Import(Import {
                attachment,
                file_name: "rig.step".into(),
                placed_as_written: true,
                part: Some(FilePart {
                    product: product.into(),
                    nth: 0,
                    scale: Scale::default(),
                }),
                names: None,
                format: FileFormat::Step,
            }),
        );
        let built = pd.build_with(&files);
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let messages = built.warnings.into_iter().map(|warning| warning.message);
        messages.collect::<Vec<_>>()
    };
    assert_eq!(
        warnings("Plate"),
        ["Shells or faces outside of solids were left out: 1."]
    );
    assert!(warnings("Pin").is_empty());
}

#[test]
fn a_step_saved_before_keeps_its_mirrored_and_scaled_parts_and_warns() {
    let (files, attachment) =
        attached(include_bytes!("../../occara/tests/data/mirrored.step").to_vec());
    let build = |placed_as_written| {
        let mut pd = PersistentData::default();
        add(
            &mut pd,
            IMPORT,
            ModelingOperation::Import(Import {
                attachment,
                file_name: "mirrored.step".into(),
                placed_as_written,
                part: None,
                names: None,
                format: FileFormat::Step,
            }),
        );
        let built = pd.build_with(&files);
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let centers: Vec<_> = built
            .bodies
            .iter()
            .map(|body| body.shape.centroid_and_volume().unwrap())
            .collect();
        (centers, built.warnings)
    };
    let (written, warnings) = build(true);
    assert!(warnings.is_empty(), "{warnings:?}");
    let ([x, y, z], volume) = written[0];
    // The second part is mirrored in Y and moved by 40 in X, the third twice as large and moved by 40 in Y.
    for (found, center, scale) in [
        (written[1], [40.0 + x, -y, z], 1.0_f64),
        (written[2], [2.0 * x, 2.0 * (y + 20.0), 2.0 * z], 2.0),
    ] {
        for (found, expected) in found.0.iter().zip(center) {
            assert!((found - expected).abs() < 1e-6, "{written:?}");
        }
        assert!(
            (found.1 - volume * scale.powi(3)).abs() < 1e-3,
            "{written:?}"
        );
    }

    let (saved_before, warnings) = build(false);
    assert!((saved_before[1].0[1] - written[1].0[1]).abs() > 1.0);
    assert!(
        (saved_before[2].1 - volume / 8.0).abs() < 1e-3,
        "{saved_before:?}"
    );
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0].message,
        "The file mirrors or scales parts and they came in wrong. Use Replace file\u{2026} with the same file to correct them."
    );
}

#[test]
fn a_saved_import_without_a_format_is_a_step_file() {
    let saved = serde_json::json!({
        "attachment": project::AttachmentId::of(b"file"),
        "file_name": "plate.step",
    });
    let import: Import = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(import.format, FileFormat::Step);
    assert_eq!(serde_json::to_value(&import).unwrap(), saved);
    let stl = Import {
        format: FileFormat::Stl(LengthUnit::Inch),
        ..import
    };
    let saved = serde_json::to_value(&stl).unwrap();
    assert_eq!(saved["format"], serde_json::json!({ "Stl": "Inch" }));
    assert_eq!(serde_json::from_value::<Import>(saved).unwrap(), stl);
}
