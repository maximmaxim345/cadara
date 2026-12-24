//! A build from before the Part version was raised refuses a project this one saved, which may
//! hold sketch patterns of projected edges it would drop.

mod common;

use common::{add, rect_sketch, saved_part};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    projected_point_ids, Plane, Sketch, SketchChange, SketchPlane, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::ModelingModule;
use module::{DataSection, Module};
use project::{ChangeBuilder, ModuleRegistry, Project};
use uuid::Uuid;

/// The Part module as the builds before version 3 registered it.
#[derive(Clone, Default, Debug)]
struct Version2;

impl Module for Version2 {
    type PersistentData = <ModelingModule as Module>::PersistentData;
    type PersistentUserData = <ModelingModule as Module>::PersistentUserData;
    type SessionData = <ModelingModule as Module>::SessionData;
    type SharedData = <ModelingModule as Module>::SharedData;

    fn name() -> String {
        ModelingModule::name()
    }

    fn uuid() -> Uuid {
        ModelingModule::uuid()
    }

    fn version() -> u32 {
        2
    }
}

const PATTERN: Uuid = Uuid::from_u128(7);

/// A plate with a sketch that mirrors one of its projected edges, saved, and that edge.
fn saved() -> (Vec<u8>, Uuid) {
    let mut part = PersistentData::default();
    let plate = rect_sketch(SketchPlane::World(Plane::XY), 10, (0.0, 0.0), (10.0, 6.0));
    add(&mut part, 1, ModelingOperation::Sketch(plate));
    add(
        &mut part,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
    add(&mut part, 3, ModelingOperation::Sketch(Sketch::default()));
    let edge = part
        .build()
        .projectable(Uuid::from_u128(3))
        .into_iter()
        .find(|p| p.curve.is_some())
        .expect("the plate has edges");
    for change in [
        SketchChange::AddEntity {
            id: edge.id,
            entity: edge.entity,
        },
        SketchChange::SetPattern {
            id: PATTERN,
            pattern: SketchPattern {
                sources: vec![edge.id],
                kind: PatternKind::Mirror { axis: Y_AXIS },
                mixed_ids: false,
            },
        },
    ] {
        part.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(3),
            change: ModelingChange::Sketch(change),
        });
    }

    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let mut cb = ChangeBuilder::from(&data);
    for step in part.steps() {
        data.apply_persistent(
            ModelingTransaction::Create(Create {
                id: step.id,
                before: None,
                name: step.name.clone(),
                operation: step.operation.clone(),
                part_number: None,
                folder: None,
                joins_touching: true,
            }),
            &mut cb,
        );
    }
    project.apply_changes(cb, &reg).unwrap();
    (project.to_bytes(&reg).unwrap(), edge.id)
}

#[test]
fn a_mirrored_projected_edge_saves_and_reopens() {
    let (bytes, edge) = saved();
    let part = saved_part(&bytes);
    let built = part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (_, sketch) = built
        .sketches
        .iter()
        .find(|(step, _)| *step == Uuid::from_u128(3))
        .expect("the sketch is walked");
    for source in projected_point_ids(edge).into_iter().take(2) {
        let copy = copy_id(PATTERN, source, 1);
        assert!(sketch.point_position(copy).is_some());
    }
}

#[test]
fn a_build_before_projected_pattern_sources_refuses_the_file() {
    let (bytes, _) = saved();
    let mut reg = ModuleRegistry::new();
    reg.register::<Version2>();
    let error = Project::from_bytes(&bytes, &reg).expect_err("the file is newer than the build");
    assert_eq!(error.to_string(), project::format::NEWER_CADARA);
}
