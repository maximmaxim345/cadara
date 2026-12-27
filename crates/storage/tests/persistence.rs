#![cfg(not(target_arch = "wasm32"))]

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use storage::files::{deserialize_project, serialize_project};
use uuid::Uuid;

fn square_sketch() -> Sketch {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(1 + i as u128),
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
                    Uuid::from_u128(11 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(1 + i),
                        end: Uuid::from_u128(1 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    }
}

#[test]
fn project_round_trips_through_saving() {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view.create_document::<ModelingModule>(&mut cb, "/doc".try_into().unwrap());
    let mut data = doc.primary_data::<ModelingModule>();
    let sketch_id = Uuid::from_u128(100);
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: sketch_id,
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(square_sketch()),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(200),
        before: None,
        name: "extrude".into(),
        operation: ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 0.5 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(300),
        before: None,
        name: "fillet".into(),
        operation: ModelingOperation::Fillet(Fillet::new(0.05, FilletTarget::WholeBody)),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    project.apply_changes(cb, &reg).unwrap();

    let original_view = project.create_view(&reg).unwrap();
    let original = original_view
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap();
    let original_steps: Vec<_> = original.persistent.steps().to_vec();
    let original_mass = original.persistent.shape().volume();

    let bytes = serialize_project(&project, &reg).unwrap();
    let loaded = deserialize_project(&bytes, &reg).unwrap();
    let loaded_view = loaded.create_view(&reg).unwrap();
    let loaded_data = loaded_view
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap();

    assert_eq!(loaded_data.persistent.steps(), original_steps.as_slice());
    assert!((loaded_data.persistent.shape().volume() - original_mass).abs() < 1e-9);
}

#[test]
fn small_part_round_trips_through_cadara_format() {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view.create_document::<ModelingModule>(&mut cb, "/doc".try_into().unwrap());
    let mut data = doc.primary_data::<ModelingModule>();
    let sketch_id = Uuid::from_u128(100);
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: sketch_id,
        before: None,
        name: "plate".into(),
        operation: ModelingOperation::Sketch(square_sketch()),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(200),
        before: None,
        name: "extrude".into(),
        operation: ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 0.2 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(300),
        before: None,
        name: "hole".into(),
        operation: ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.25, 0.5)],
            kind: HoleKind::Counterbore {
                diameter: 0.1,
                bore_diameter: 0.15,
                bore_depth: 0.05,
            },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(400),
        before: None,
        name: "pattern".into(),
        operation: ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(300)]),
            direction: Axis::world(WorldAxis::X),
            count: 2,
            spacing: 0.5,
            second: None,
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    project.apply_changes(cb, &reg).unwrap();

    let original_view = project.create_view(&reg).unwrap();
    let original = original_view
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap();
    let original_steps: Vec<_> = original.persistent.steps().to_vec();
    let original_built = original.persistent.build();
    assert!(
        original_built.errors.is_empty(),
        "{:?}",
        original_built.errors
    );

    let bytes = serialize_project(&project, &reg).unwrap();
    let loaded = deserialize_project(&bytes, &reg).unwrap();
    let loaded_view = loaded.create_view(&reg).unwrap();
    let loaded_data = loaded_view
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap();

    assert_eq!(loaded_data.persistent.steps(), original_steps.as_slice());
    assert!((loaded_data.persistent.shape().volume() - original_built.shape.volume()).abs() < 1e-9);
}

#[test]
fn archive_round_trips_attachments_and_skips_corrupt_ones() {
    use storage::files::{archive_project, unarchive_project};
    let id = project::AttachmentId::of(b"blob");
    let corrupt = project::AttachmentId::of(b"other");
    let archive =
        archive_project(b"{}", [(id, &b"blob"[..]), (corrupt, &b"tampered"[..])]).unwrap();

    let unarchived = unarchive_project(&archive).unwrap();
    assert_eq!(unarchived.project_file, b"{}");
    assert_eq!(unarchived.attachments, vec![(id, b"blob".to_vec())]);
    assert!(unarchive_project(b"{}").is_err());
}

#[test]
fn user_sections_and_visibility_survive_reopening() {
    use modeling_module::body::{BodyId, PartId};
    use modeling_module::persistent_user_data::UserChange;
    use modeling_module::section_view::{SectionChange, SectionPlane, SectionView};

    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let _ = view.create_document::<ModelingModule>(&mut cb, "/doc".try_into().unwrap());
    project.apply_changes(cb, &reg).unwrap();

    let part = PartId::Body(BodyId {
        step: Uuid::from_u128(8),
        seed: None,
        index: 0,
    });
    let section = |id, plane, shown| SectionView {
        id: Uuid::from_u128(id),
        name: format!("Section {id}"),
        plane: SectionPlane::World(plane),
        offset: 2.5,
        eye: [10.0, 10.0, 10.0],
        flip: false,
        shown,
    };
    let view = project.create_view(&reg).unwrap();
    let data = view.open_data_by_type::<ModelingModule>().next().unwrap();
    let mut cb = project::ChangeBuilder::from(&data);
    for change in [
        UserChange::Section(SectionChange::Set(section(1, Plane::XY, true))),
        UserChange::Section(SectionChange::Set(section(2, Plane::YZ, false))),
        UserChange::SetStepVisibility(Uuid::from_u128(7), Some(true)),
        UserChange::SetPartHidden(part.clone(), true),
    ] {
        data.apply_persistent_user(change, &mut cb);
    }
    project.apply_user_state(cb, &reg).unwrap();

    let bytes = serialize_project(&project, &reg).unwrap();
    let loaded = deserialize_project(&bytes, &reg).unwrap();
    let loaded_view = loaded.create_view(&reg).unwrap();
    let user = loaded_view
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap()
        .persistent_user;
    assert_eq!(
        user.sections,
        [section(1, Plane::XY, true), section(2, Plane::YZ, false)]
    );
    assert_eq!(user.step_visibility.get(&Uuid::from_u128(7)), Some(&true));
    assert!(user.hidden_parts.contains(&part));
}

/// A project with a datum 0.6 above XY and the square extruded up to it.
fn square_to_a_datum() -> (project::Project, project::ModuleRegistry) {
    use modeling_module::operation::datum::DatumPlane;
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view.create_document::<ModelingModule>(&mut cb, "/doc".try_into().unwrap());
    let mut data = doc.primary_data::<ModelingModule>();
    let datum = Uuid::from_u128(50);
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: datum,
        before: None,
        name: "datum".into(),
        operation: ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 0.6,
            ..Default::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(100),
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(square_sketch()),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(200),
        before: None,
        name: "extrude".into(),
        operation: ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(100),
            extent: ExtrudeExtent::UpToDatum(datum),
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    project.apply_changes(cb, &reg).unwrap();
    (project, reg)
}

#[test]
fn an_extrude_up_to_a_datum_round_trips_through_saving() {
    let (project, reg) = square_to_a_datum();
    let bytes = serialize_project(&project, &reg).unwrap();
    let loaded = deserialize_project(&bytes, &reg).unwrap();
    let view = loaded.create_view(&reg).unwrap();
    let data = view.open_data_by_type::<ModelingModule>().next().unwrap();
    let original = project.create_view(&reg).unwrap();
    let original = original
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap();
    assert_eq!(data.persistent.steps(), original.persistent.steps());
    let built = data.persistent.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((built.shape.volume() - 0.6).abs() < 1e-9);
    assert_eq!(serialize_project(&loaded, &reg).unwrap(), bytes);
}

/// Builds before `UpToDatum` refuse a project using it as not valid, not as from a newer
/// CADara, since the modeling module's version stays 1 for additions so far. A variant this
/// build doesn't know stands in for it.
#[test]
fn an_older_build_refuses_an_extrude_up_to_a_datum_as_not_valid() {
    let (project, reg) = square_to_a_datum();
    let body = project::format::decode(&serialize_project(&project, &reg).unwrap()).unwrap();
    let body = String::from_utf8(body).unwrap();
    assert_eq!(body.matches("\"UpToDatum\"").count(), 1, "{body}");
    let later = body.replace("\"UpToDatum\"", "\"UpToLaterDatum\"");
    let error = deserialize_project(&project::format::encode(later.as_bytes()), &reg)
        .unwrap_err()
        .to_string();
    let (message, position) = error
        .split_once(" at line 1 column ")
        .expect("serde names where it stopped");
    assert_eq!(
        message,
        "The file is not a valid Hinagata project: unknown variant `UpToLaterDatum`, expected one \
         of `Blind`, `Symmetric`, `TwoSides`, `ThroughAll`, `UpToFace`, `UpToNext`, `UpToDatum`, \
         `UpToNextBackward`"
    );
    let column = position
        .strip_suffix('.')
        .expect("the message ends with a period");
    assert!(column.parse::<u32>().is_ok(), "{error}");
}

/// A stored file with a bad checksum alongside the log, to tell whether Import read it.
fn with_damaged_file(name: &str) -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file(name, stored).unwrap();
    zip.write_all(b"damaged file").unwrap();
    zip.start_file("project.log", stored).unwrap();
    zip.write_all(b"log").unwrap();
    let mut archive = zip.finish().unwrap().into_inner();
    let offset = archive
        .windows(12)
        .position(|w| w == b"damaged file")
        .unwrap();
    archive[offset] ^= 1;
    archive
}

#[test]
fn import_reads_only_the_log_and_files_named_by_attachment_id() {
    use storage::files::unarchive_project;
    for name in ["notes.txt", "attachments/other", "backup/project.log"] {
        let read = unarchive_project(&with_damaged_file(name)).unwrap();
        assert_eq!(read.project_file, b"log");
        assert!(read.attachments.is_empty());
    }
    // An unsupported compression method fails on opening the entry, even without reading it.
    let mut archive = with_damaged_file("notes.txt");
    let header = archive.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    archive[header + 10..header + 12].copy_from_slice(&u16::MAX.to_le_bytes());
    assert_eq!(unarchive_project(&archive).unwrap().project_file, b"log");
    let file = format!("attachments/{}", project::AttachmentId::of(b"damaged file"));
    assert!(unarchive_project(&with_damaged_file(&file)).is_err());
}

#[test]
fn import_checks_the_length_of_each_file_it_reads() {
    use storage::files::{archive_project, unarchive_project};
    let id = project::AttachmentId::of(b"blob");
    let archive = archive_project(b"log", [(id, &b"blob"[..])]).unwrap();
    assert!(unarchive_project(&archive[..archive.len() / 2]).is_err());
    // Change only the uncompressed length in the central directory, keeping the CRC intact.
    let mut headers = archive
        .windows(4)
        .enumerate()
        .filter_map(|(i, w)| (w == b"PK\x01\x02").then_some(i));
    for size in [3_u32, 4] {
        let start = headers.next().unwrap() + 24;
        for wrong in [size - 1, size + 1] {
            let mut damaged = archive.clone();
            damaged[start..start + 4].copy_from_slice(&wrong.to_le_bytes());
            assert!(
                unarchive_project(&damaged).is_err(),
                "{size} declared as {wrong}"
            );
        }
    }
}
