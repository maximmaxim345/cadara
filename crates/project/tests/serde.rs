mod common;
use common::{minimal_test_module::MinimalTestModule, reload, setup_project};

use project::*;

#[test]
fn saved_project_keeps_persistent_data_only() {
    let p = setup_project();

    let loaded_project = reload(&p.project, &p.reg);

    let view = p.view();
    let loaded_view = loaded_project.create_view(&p.reg).unwrap();

    let docview = view.open_document(p.doc1).unwrap();
    let dview = docview
        .open_data_by_id::<MinimalTestModule>(p.doc1_minimal_data)
        .unwrap();

    let loaded_docview = loaded_view.open_document(p.doc1).unwrap();
    let loaded_dview = loaded_docview
        .open_data_by_id::<MinimalTestModule>(p.doc1_minimal_data)
        .unwrap();

    assert_eq!(
        dview.persistent, loaded_dview.persistent,
        "Persistent data should be serialized"
    );
    assert_eq!(
        dview.persistent_user, loaded_dview.persistent_user,
        "Persistent User data should be serialized"
    );
    assert_eq!(
        loaded_dview.session_data.num, 0,
        "Session data should not be serialized"
    );
    assert_eq!(
        loaded_dview.shared_data.num, 0,
        "Session data should not be serialized"
    );
}

#[test]
fn loading_refuses_unknown_modules() {
    let p = setup_project();

    let bytes = p.project.to_bytes(&p.reg).unwrap();

    let error = Project::from_bytes(&bytes, &ModuleRegistry::new()).unwrap_err();
    assert!(matches!(
        error,
        FromBytesError::Version(VersionError::Unknown(_))
    ));
    assert_eq!(error.to_string(), format::NEWER_CADARA);
}

#[test]
fn project_with_undo_redo_mergebranch_round_trips() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let mut project = Project::new();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let doc = *view.create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap());
    project.apply_changes(cb, &reg).unwrap();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let data_id = *view
        .open_document(doc)
        .unwrap()
        .create_data::<MinimalTestModule>(&mut cb);
    project.apply_changes(cb, &reg).unwrap();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_data_by_id::<MinimalTestModule>(data_id)
        .unwrap()
        .apply_persistent(7, &mut cb);
    project.apply_changes(cb, &reg).unwrap();
    project.undo();
    project.redo();
    project.merge_branch(BranchId::new(), project.current_branch());

    let round_tripped = reload(&project, &reg);

    let a = project.create_view(&reg).unwrap();
    let b = round_tripped.create_view(&reg).unwrap();
    assert_eq!(
        a.open_data_by_id::<MinimalTestModule>(data_id)
            .unwrap()
            .persistent
            .num,
        b.open_data_by_id::<MinimalTestModule>(data_id)
            .unwrap()
            .persistent
            .num,
    );
}

#[test]
fn project_uuid_round_trips_through_saving() {
    // The real observable property: a deserialized replica can be merged back
    // into the original. merge_remote returns DifferentProject if the uuid
    // didn't survive the round-trip.
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let mut project = Project::new();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let _ = view.create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap());
    project.apply_changes(cb, &reg).unwrap();

    let round_tripped = reload(&project, &reg);

    let mut a = project;
    let b = round_tripped;
    a.merge_remote(&b, &reg)
        .expect("uuids should match after serde round-trip");
}

#[test]
fn scoped_undo_round_trips() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let mut project = Project::new();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let mut doc = view.create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap());
    let data_id = *doc.primary_data::<MinimalTestModule>();
    let doc = doc.id;
    project.apply_changes(cb, &reg).unwrap();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_data_by_id::<MinimalTestModule>(data_id)
        .unwrap()
        .apply_persistent(7, &mut cb);
    project.apply_changes_in(cb, data_id, &reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_document(doc).unwrap().rename(&mut cb, "renamed");
    project.apply_changes(cb, &reg).unwrap();
    project.undo_in(data_id);

    let round_tripped = reload(&project, &reg);

    let view = round_tripped.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<MinimalTestModule>(data_id).unwrap();
    assert_eq!(data.persistent.num, 0);
}

/// Same id as [`MinimalTestModule`], saved by a newer CADara.
#[derive(Clone, Default, Debug)]
struct NewerMinimalTestModule;

impl module::Module for NewerMinimalTestModule {
    type PersistentData = common::minimal_test_module::MinimalTestDataSection;
    type PersistentUserData = common::minimal_test_module::MinimalTestDataSection;
    type SessionData = common::minimal_test_module::MinimalTestDataSection;
    type SharedData = common::minimal_test_module::MinimalTestDataSection;

    fn name() -> String {
        String::new()
    }
    fn uuid() -> uuid::Uuid {
        <MinimalTestModule as module::Module>::uuid()
    }
    fn version() -> u32 {
        2
    }
}

fn project_with_data(reg: &ModuleRegistry) -> Project {
    let mut project = Project::new();
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let _ = view
        .create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap())
        .primary_data::<MinimalTestModule>();
    project.apply_changes(cb, reg).unwrap();
    project
}

#[test]
fn saved_bytes_carry_the_format_and_module_versions() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let bytes = project_with_data(&reg).to_bytes(&reg).unwrap();

    assert_eq!(&bytes[..6], b"CADARA");
    assert_eq!(
        u16::from_le_bytes([bytes[6], bytes[7]]),
        format::FORMAT_VERSION
    );
    let body: serde_json::Value = serde_json::from_slice(&format::decode(&bytes).unwrap()).unwrap();
    let id = <MinimalTestModule as module::Module>::uuid().to_string();
    assert_eq!(body["modules"][id], 1);
}

#[test]
fn loading_refuses_a_newer_format() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let mut bytes = project_with_data(&reg).to_bytes(&reg).unwrap();
    bytes[6..8].copy_from_slice(&(format::FORMAT_VERSION + 1).to_le_bytes());

    assert!(matches!(
        Project::from_bytes(&bytes, &reg),
        Err(FromBytesError::Decode(format::DecodeError::NewerFormat))
    ));
}

#[test]
fn loading_refuses_a_newer_module_version() {
    let mut newer = ModuleRegistry::new();
    newer.register::<NewerMinimalTestModule>();
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let bytes = project_with_data(&reg).to_bytes(&newer).unwrap();

    assert!(matches!(
        Project::from_bytes(&bytes, &reg),
        Err(FromBytesError::Version(VersionError::Newer(_)))
    ));
}

#[test]
fn loading_refuses_transaction_args_saved_as_an_array() {
    let p = setup_project();
    let json = format::decode(&p.project.to_bytes(&p.reg).unwrap()).unwrap();
    let mut body: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let mut replaced = 0;
    for entry in body["log"].as_array_mut().unwrap() {
        let Some(changes) = entry["payload"].get_mut("Changes") else {
            continue;
        };
        for change in changes.as_array_mut().unwrap() {
            if let Some(transaction) = change.get_mut("Transaction") {
                transaction["args"] = serde_json::json!([]);
                replaced += 1;
            }
        }
    }
    assert!(replaced > 0);
    let current = format::encode(&serde_json::to_vec(&body).unwrap());
    for version in body["modules"].as_object_mut().unwrap().values_mut() {
        *version = 0.into();
    }
    let migrated = format::encode(&serde_json::to_vec(&body).unwrap());

    for bytes in [current, migrated] {
        assert!(matches!(
            Project::from_bytes(&bytes, &p.reg),
            Err(FromBytesError::Json(_))
        ));
    }
}
