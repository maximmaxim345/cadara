use cadara_lib::ui::files::{deserialize_project, write_project, Autosave};
use cadara_lib::ui::library::{log_path, recovery_path};
use cadara_lib::ui::recovery;
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::session_data::{Draft, DraftOrigin, SessionChange};
use modeling_module::ModelingModule;
use std::sync::Arc;
use uuid::Uuid;

fn session(
    project: &mut project::Project,
    reg: &project::ModuleRegistry,
    data: project::DataId,
    change: SessionChange,
) -> Arc<project::ProjectView> {
    let view = project.create_view(reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    view.open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .apply_session(change, &mut cb);
    project.apply_changes(cb, reg).unwrap();
    Arc::new(project.create_view(reg).unwrap())
}

#[test]
fn an_open_draft_is_kept_reopened_and_dropped_on_close() {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data = *view
        .create_document(&mut cb, "/Part".try_into().unwrap())
        .create_data::<ModelingModule>();
    project.apply_changes(cb, &reg).unwrap();
    let dir = std::env::temp_dir().join(format!("cadara-recovery-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    write_project(&log_path(&dir), &project, &reg).unwrap();
    let mut autosave = Autosave::new(dir.clone(), &project);
    let id = Uuid::new_v4();
    let draft = Draft {
        step: Step {
            id,
            name: "Sketch 1".into(),
            operation: ModelingOperation::Sketch(Sketch::default()),
            part_number: None,
            expressions: vec![],
        },
        origin: DraftOrigin::New { before: None },
        preview: true,
        history: vec![],
        redo: vec![],
    };

    session(
        &mut project,
        &reg,
        data,
        SessionChange::OpenDraft(draft.clone()),
    );
    let view = session(&mut project, &reg, data, SessionChange::EnterSketch(id));
    autosave.flush(&project, &view, &reg).unwrap();

    let kept = recovery::read(&dir, &reg).unwrap();
    assert_eq!(kept.len(), 1);
    let mut reopened = deserialize_project(&std::fs::read(log_path(&dir)).unwrap(), &reg).unwrap();
    recovery::restore(&mut reopened, &reg, kept).unwrap();
    let view = reopened.create_view(&reg).unwrap();
    let session_data = view
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .session_data;
    assert_eq!(session_data.draft.as_ref(), Some(&draft));
    assert_eq!(session_data.active_sketch, Some(id));

    let view = session(&mut project, &reg, data, SessionChange::CloseDraft);
    autosave.flush(&project, &view, &reg).unwrap();
    assert!(!recovery_path(&dir).exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
