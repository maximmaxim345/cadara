mod common;
use common::{add, cube};
use modeling_module::expression::LengthUnit;
use modeling_module::inputs::{NoProject, ProjectInputs};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::import::{
    contents, read_ahead, FileFormat, FilePart, Import, Scale,
};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::revolve::Revolve;
use modeling_module::operation::sketch::{
    PlaneFrame, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::{PathCurve, Sweep};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::{ImportError, PathError, ProfileError, WalkError};
use modeling_module::topo::name::{NameTag, RefSelector, SubshapeKind, TopoName, TopoRef};
use module::DataSection;
use nalgebra::{Point3, Vector3};
use occara::geom::{self, Direction, Point, Transformation, Vector};
use occara::shape::{Compound, Edge, Shape, Wire};
use occara::step::{Content, Product, ReadWatch};
use std::f64::consts::{PI, TAU};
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
        ModelingOperation::Chamfer(Chamfer::new(
            1.0,
            ChamferTarget::Edges(vec![TopoRef {
                name: edge,
                selector: RefSelector::Single,
                fingerprint,
                adjacency: vec![],
            }]),
        )),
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
        content: occara::step::Content::Part(split, None),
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
        content: occara::step::Content::Part(Shape::cylinder(&base, 1.0, 2.0).unwrap(), None),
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
        content: Content::Part(shape, None),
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
            .map(|body| body.shape.measures().map(|m| (m.center, m.volume)).unwrap())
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
        "The sketch of this extrude was deleted. Pick other profiles."
    );
}

/// The STEP file with every decimal number rounded to `digits` places, like a program writing fewer.
fn rounded_numbers(step: &[u8], digits: usize) -> Vec<u8> {
    let text = std::str::from_utf8(step).unwrap();
    let mut out = String::new();
    let mut number = String::new();
    for c in text.chars().chain([' ']) {
        // Names such as `.PCURVE_S1.` hold digits and dots too.
        let named =
            number.is_empty() && out.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
        if !named && (c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'E')) {
            number.push(c);
            continue;
        }
        match number.parse::<f64>() {
            Ok(value) if number.contains('.') => out.push_str(&format!("{value:.digits$}")),
            _ => out.push_str(&number),
        }
        number.clear();
        out.push(c);
    }
    out.into_bytes()
}

/// A 60 x 40 x 20 box with rounded upright edges, turned so that no number in its file is round.
fn turned_box_step() -> Vec<u8> {
    let corners = [(0.0, 0.0), (60.0, 0.0), (60.0, 40.0), (0.0, 40.0)];
    let point = |i: usize| {
        let (x, y) = corners[i % 4];
        Point::new(x, y, 0.0)
    };
    let sides = [0, 1, 2, 3].map(|i| Edge::line(&point(i), &point(i + 1)).unwrap());
    let sharp = Wire::new(&[&sides[0], &sides[1], &sides[2], &sides[3]])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 20.0))
        .unwrap();
    let mut fillet = sharp.fillet().unwrap();
    for edge in sharp.edges() {
        let [a, b] = edge.curve_ends().unwrap();
        if (a.point[2] - b.point[2]).abs() > 1.0 {
            fillet.add(5.0, &edge).unwrap();
        }
    }
    let axis = geom::Axis::new(
        &Point::new(3.3, -7.1, 11.7),
        &Direction::new(1.0, 2.0, 3.0).unwrap(),
    );
    let turned = fillet
        .build()
        .unwrap()
        .moved_op(&Transformation::rotation(&axis, 0.7))
        .shape()
        .unwrap();
    occara::step::write(&Product {
        name: "Box".into(),
        content: Content::Part(turned.copy_op().shape().unwrap(), None),
    })
    .unwrap()
}

/// A file with four decimal places sweeps along a rim, one with three holds its corners too loosely.
#[test]
fn a_sweep_runs_along_an_imported_rim_unless_its_edges_meet_loosely() {
    let step = turned_box_step();
    for (digits, error) in [(4, None), (3, Some(PathError::Loose))] {
        let (files, attachment) = attached(rounded_numbers(&step, digits));
        let mut pd = imported(attachment);
        let first = pd.build_with(&files);
        assert!(first.errors.is_empty(), "{:?}", first.errors);
        let straight = first
            .shape
            .edges()
            .find(|e| e.is_line() && (e.length().unwrap() - 50.0).abs() < 0.1)
            .unwrap();
        let edge = first
            .names
            .reference(&Shape::from_edge(&straight), &first.shape)
            .unwrap();
        let rim = first.edge_chain(&edge);
        assert_eq!(rim.len(), 8, "{digits} digits");
        // A disc across the middle of the straight edge, on a plane beside the box's end.
        let [a, b] = straight.curve_ends().unwrap();
        let middle = Point3::from(a.point) + (Point3::from(b.point) - Point3::from(a.point)) / 2.0;
        let hint = PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0]);
        let end = first
            .shape
            .faces()
            .filter_map(|f| first.names.reference(&Shape::from_face(&f), &first.shape))
            .find(|face| {
                first
                    .face_frame(face, &hint)
                    .is_some_and(|frame| frame.normal.dot(&Vector3::from(a.direction)).abs() > 0.99)
            })
            .unwrap();
        let frame = first.face_frame(&end, &hint).unwrap();
        let distance = (middle - frame.origin).dot(&frame.normal);
        let profile = Sketch {
            plane: SketchPlane::Offset {
                base: Box::new(SketchPlane::Face {
                    reference: Box::new(end),
                    frame_hint: hint,
                }),
                distance,
            },
            points: vec![(
                Uuid::from_u128(20),
                SketchPoint {
                    pos: frame.project(middle),
                    fixed: false,
                },
            )],
            entities: vec![(
                Uuid::from_u128(21),
                SketchEntity::Circle {
                    center: Uuid::from_u128(20),
                    radius: 1.0,
                },
            )],
            ..Sketch::default()
        };
        add(&mut pd, 2, ModelingOperation::Sketch(profile));
        let mut sweep = Sweep {
            profile_sketch: Uuid::from_u128(2),
            mode: ExtrudeMode::NewBody,
            ..Sweep::default()
        };
        sweep.set_path_curves(
            rim.into_iter()
                .zip(100..)
                .map(|(edge, id)| PathCurve::Edge {
                    id: Uuid::from_u128(id),
                    reference: Box::new(edge),
                })
                .collect(),
        );
        add(&mut pd, 3, ModelingOperation::Sweep(sweep));
        let built = pd.build_with(&files);
        let errors: Vec<WalkError> = built.errors.iter().map(|e| e.error.clone()).collect();
        assert_eq!(
            errors,
            error
                .map(|e| WalkError::Profile(ProfileError::Path(e)))
                .into_iter()
                .collect::<Vec<_>>()
        );
        if error.is_none() {
            let ring = built
                .shape
                .solids()
                .iter()
                .map(Shape::volume)
                .fold(f64::MAX, f64::min);
            let expected = PI * (160.0 + TAU * 5.0);
            assert!((ring - expected).abs() < 1e-3 * expected, "{ring}");
        }
    }
}

/// Three rods of an assembly, the one in the middle damaged when asked.
fn rods(damaged: bool) -> Vec<u8> {
    let base = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let rod = |(name, radius): (&str, f64)| Product {
        name: name.into(),
        content: Content::Part(Shape::cylinder(&base, radius, 2.0).unwrap(), None),
    };
    let rods = [("Left", 1.0), ("Middle", 7.5), ("Right", 3.0)];
    let file = occara::step::write(&Product {
        name: "Rods".into(),
        content: Content::Assembly(
            rods.map(|r| (occara::step::IDENTITY, rod(r)))
                .into_iter()
                .collect(),
        ),
    });
    let file = String::from_utf8(file.unwrap()).unwrap();
    let point = "CARTESIAN_POINT('',(7.5,";
    assert!(file.contains(point));
    let odd = if damaged {
        "CARTESIAN_POINT('',(1E400,"
    } else {
        point
    };
    file.replacen(point, odd, 1).into_bytes()
}

#[test]
fn the_other_parts_of_a_file_keep_their_names_beside_a_damaged_one() {
    let build = |damaged| {
        let (files, id) = attached(rods(damaged));
        imported(id).build_with(&files)
    };
    let (healthy, built) = (build(false), build(true));
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let messages: Vec<_> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        messages,
        ["Bodies of the file were left out, as a number in them is broken or beyond 100,000 km: Middle. Move them closer to the origin or export the file again in the program it comes from."]
    );
    let ids = |built: &BuiltModel| -> Vec<_> {
        let bodies = built.bodies.iter();
        bodies
            .map(|body| (body.id.clone(), body.default_name()))
            .collect()
    };
    let [left, _, right] = &ids(&healthy)[..] else {
        panic!("the file has three bodies");
    };
    assert_eq!(ids(&built), [left.clone(), right.clone()]);
    let face = TopoName {
        step: Uuid::from_u128(IMPORT),
        kind: SubshapeKind::Face,
        tag: NameTag::Imported { body: 2, index: 0 },
        parents: vec![],
    };
    let fingerprint = |built: &BuiltModel| built.names.resolve(&face)[0].fingerprint;
    assert_eq!(fingerprint(&built), fingerprint(&healthy));
}

#[test]
fn a_step_that_imports_the_damaged_part_of_a_file_says_so_and_the_others_build() {
    let (files, attachment) = attached(rods(true));
    let errors = |product: &str| {
        let mut pd = PersistentData::default();
        let import = Import {
            attachment,
            file_name: "rods.step".into(),
            placed_as_written: true,
            part: Some(FilePart {
                product: product.into(),
                nth: 0,
                scale: Scale::default(),
            }),
            names: None,
            format: FileFormat::Step,
        };
        add(&mut pd, IMPORT, ModelingOperation::Import(import));
        let built = pd.build_with(&files);
        let errors = built.errors.into_iter().map(|error| error.error);
        errors.collect::<Vec<_>>()
    };
    assert_eq!(errors("Middle"), [WalkError::Import(ImportError::Numbers)]);
    assert_eq!(errors("Right"), []);
}

/// One part of rods with these radii, 20 mm from each other from `x` on.
fn rods_of_one_part(x: f64, radii: &[f64]) -> Vec<u8> {
    let mut rods = Compound::builder();
    for (rod, radius) in (0u32..).zip(radii) {
        let at = Point::new(x + f64::from(20 * rod), 0.0, 0.0);
        let base = at.plane_axis_with(&Direction::z());
        rods.add(&Shape::cylinder(&base, *radius, 200.0).unwrap());
    }
    let part = Product {
        name: "Gearbox".into(),
        content: Content::Part(rods.build(), None),
    };
    occara::step::write(&part).unwrap()
}

fn gearbox(attachment: project::AttachmentId, scale: Option<f64>) -> PersistentData {
    let mut pd = PersistentData::default();
    let import = Import {
        attachment,
        file_name: "gearbox.step".into(),
        placed_as_written: true,
        part: scale.map(|scale| FilePart {
            product: "Gearbox".into(),
            nth: 0,
            scale: Scale::new(scale),
        }),
        names: None,
        format: FileFormat::Step,
    };
    add(&mut pd, IMPORT, ModelingOperation::Import(import));
    pd
}

const ONE_LEFT_OUT: &str = "Bodies of the file were left out, as a number in them is broken or beyond 100,000 km: Gearbox (1 of 3 bodies). Move them closer to the origin or export the file again in the program it comes from.";

#[test]
fn a_damaged_body_leaves_the_others_of_its_part_and_the_step_says_how_many_are_missing() {
    let whole = String::from_utf8(rods_of_one_part(0.0, &[1.0, 7.5, 3.0])).unwrap();
    assert!(whole.contains("('',(27.5,"));
    let broken = whole.replacen("('',(27.5,", "('',(1E400,", 1);
    for scale in [None, Some(1.0), Some(2.0)] {
        let build = |file: &str| {
            let (files, id) = attached(file.as_bytes().to_vec());
            gearbox(id, scale).build_with(&files)
        };
        let (healthy, built) = (build(&whole), build(&broken));
        assert!(built.errors.is_empty(), "{scale:?}: {:?}", built.errors);
        let messages: Vec<_> = built.warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(messages, [ONE_LEFT_OUT], "{scale:?}");
        let ids = |built: &BuiltModel| -> Vec<_> {
            let bodies = built.bodies.iter();
            bodies
                .map(|body| (body.id.clone(), body.default_name()))
                .collect()
        };
        let mut expected = ids(&healthy);
        assert_eq!(expected.remove(1).1, "Gearbox");
        assert_eq!(ids(&built), expected, "{scale:?}");
    }
}

#[test]
fn a_scaled_copy_beyond_what_the_kernel_works_with_is_refused_and_the_plain_one_builds() {
    let far = |x: f64| attached(rods_of_one_part(x, &[300.0, 200.0, 100.0]));
    let (files, id) = far(6e10);
    assert_eq!(gearbox(id, Some(1.0)).build_with(&files).bodies.len(), 3);
    let built = gearbox(id, Some(2.0)).build_with(&files);
    let errors: Vec<_> = built.errors.iter().map(|error| &error.error).collect();
    assert_eq!(errors, [&WalkError::Import(ImportError::Numbers)]);
    assert!(built.bodies.is_empty());
    // Twice as far, the last rod alone lies beyond the limit.
    let (files, id) = far(5e10 - 280.0);
    let built = gearbox(id, Some(2.0)).build_with(&files);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    assert_eq!(built.warnings[0].message, ONE_LEFT_OUT);
}

/// A part placed once, where a number of its placement is none.
#[test]
fn a_healthy_part_with_a_broken_placement_builds_and_the_whole_file_says_where_it_lies() {
    let base = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let mut at = occara::step::IDENTITY;
    at[1][3] = 77.25;
    let wheel = Product {
        name: "Wheel".into(),
        content: Content::Part(Shape::cylinder(&base, 7.5, 2.0).unwrap(), None),
    };
    let file = occara::step::write(&Product {
        name: "Car".into(),
        content: Content::Assembly(vec![(at, wheel)]),
    });
    let file = String::from_utf8(file.unwrap()).unwrap();
    assert!(file.contains("(0.,77.25,"));
    let (files, attachment) = attached(file.replacen("77.25", "1E400", 1).into_bytes());
    let built = |part: Option<&str>| {
        let mut pd = PersistentData::default();
        let import = Import {
            attachment,
            file_name: "car.step".into(),
            placed_as_written: true,
            part: part.map(|product| FilePart {
                product: product.into(),
                nth: 0,
                scale: Scale::default(),
            }),
            names: None,
            format: FileFormat::Step,
        };
        add(&mut pd, IMPORT, ModelingOperation::Import(import));
        let built = pd.build_with(&files);
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert_eq!(built.bodies.len(), 1);
        let warnings = built.warnings.into_iter().map(|warning| warning.message);
        warnings.collect::<Vec<_>>()
    };
    assert_eq!(built(Some("Wheel")), Vec::<String>::new());
    assert_eq!(
        built(None),
        ["Parts of the file lie at the origin of their assembly, as a number in their placement is broken or beyond 100,000 km: Wheel. Move them where they belong or export the file again in the program it comes from."]
    );
}
