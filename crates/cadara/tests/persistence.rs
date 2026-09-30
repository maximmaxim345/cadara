use cadara_lib::ui::files::{deserialize_project, serialize_project};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::insert::{Insert, InsertTarget, Placement};
use modeling_module::operation::pattern::Pattern;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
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
    }
}

#[test]
fn project_round_trips_through_json() {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view.create_document(&mut cb, "/doc".try_into().unwrap());
    let mut data = doc.create_data::<ModelingModule>();
    let sketch_id = Uuid::from_u128(100);
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: sketch_id,
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(square_sketch()),
        part_number: None,
    }));
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(200),
        before: None,
        name: "extrude".into(),
        operation: ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 0.5 },
            mode: ExtrudeMode::Add,
            regions: RegionSelection::All,
            faces: Vec::new(),
        }),
        part_number: None,
    }));
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(300),
        before: None,
        name: "fillet".into(),
        operation: ModelingOperation::Fillet(Fillet {
            radius: 0.05,
            target: FilletTarget::WholeBody,
        }),
        part_number: None,
    }));
    project.apply_changes(cb, &reg).unwrap();

    let original_view = project.create_view(&reg).unwrap();
    let original = original_view
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap();
    let original_steps: Vec<_> = original.persistent.steps().to_vec();
    let original_mass = original.persistent.shape().mass();

    let bytes = serialize_project(&project).unwrap();
    let loaded = deserialize_project(&bytes, &reg).unwrap();
    let loaded_view = loaded.create_view(&reg).unwrap();
    let loaded_data = loaded_view
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap();

    assert_eq!(loaded_data.persistent.steps(), original_steps.as_slice());
    assert!((loaded_data.persistent.shape().mass() - original_mass).abs() < 1e-9);
}

#[test]
fn small_part_round_trips_through_cadara_format() {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view.create_document(&mut cb, "/doc".try_into().unwrap());
    let mut data = doc.create_data::<ModelingModule>();
    let sketch_id = Uuid::from_u128(100);
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: sketch_id,
        before: None,
        name: "plate".into(),
        operation: ModelingOperation::Sketch(square_sketch()),
        part_number: None,
    }));
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(200),
        before: None,
        name: "extrude".into(),
        operation: ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 0.2 },
            mode: ExtrudeMode::Add,
            regions: RegionSelection::All,
            faces: Vec::new(),
        }),
        part_number: None,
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
        }),
        part_number: None,
    }));
    data.apply_persistent(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(400),
        before: None,
        name: "pattern".into(),
        operation: ModelingOperation::Pattern(Pattern::Linear {
            source_steps: vec![Uuid::from_u128(300)],
            direction: [1.0, 0.0, 0.0],
            along: None,
            flip: false,
            count: 2,
            spacing: 0.5,
        }),
        part_number: None,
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

    let bytes = serialize_project(&project).unwrap();
    let loaded = deserialize_project(&bytes, &reg).unwrap();
    let loaded_view = loaded.create_view(&reg).unwrap();
    let loaded_data = loaded_view
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap();

    assert_eq!(loaded_data.persistent.steps(), original_steps.as_slice());
    assert!((loaded_data.persistent.shape().mass() - original_built.shape.mass()).abs() < 1e-9);
}

#[test]
fn extrude_saved_before_face_profiles_loads() {
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(100),
        extent: ExtrudeExtent::Blind { depth: 1.0 },
        mode: ExtrudeMode::Add,
        regions: RegionSelection::All,
        faces: Vec::new(),
    };
    let mut saved = serde_json::to_value(&extrude).unwrap();
    saved.as_object_mut().unwrap().remove("faces");
    assert_eq!(serde_json::from_value::<Extrude>(saved).unwrap(), extrude);
}

#[test]
fn insert_saved_before_body_targets_loads() {
    let insert = Insert {
        source: serde_json::from_value(serde_json::json!(Uuid::from_u128(7))).unwrap(),
        placement: Placement::default(),
        grounded: true,
        target: InsertTarget::Whole,
    };
    let mut saved = serde_json::to_value(&insert).unwrap();
    saved.as_object_mut().unwrap().remove("target");
    assert_eq!(serde_json::from_value::<Insert>(saved).unwrap(), insert);
}

#[test]
fn body_rename_saved_before_seeds_loads() {
    let saved = serde_json::json!({
        "RenameBody": {
            "id": { "step": Uuid::from_u128(3), "index": 1 },
            "new_name": "Lid",
        }
    });
    let loaded = serde_json::from_value::<ModelingTransaction>(saved).unwrap();
    let ModelingTransaction::RenameBody(rename) = loaded else {
        panic!("a body rename loads as one");
    };
    assert_eq!(rename.id.seed, None);
}
