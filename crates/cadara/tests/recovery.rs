use cadara_lib::ui::files::{deserialize_project, write_project, Autosave};
use cadara_lib::ui::library::{log_path, opening_path, recovery_path};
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
    let data = view
        .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
        .primary;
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
            suppressed: false,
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
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&dir, &mut reopened, &reg, kept, &mut guards).unwrap();
    assert!(!opening_path(&dir).exists());
    assert!(!guards.is_guarded(&dir, data));
    let view = reopened.create_view(&reg).unwrap();
    let session_data = view
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .session_data;
    assert_eq!(session_data.draft.as_ref(), Some(&draft));
    assert_eq!(session_data.draft_notice, None);
    assert_eq!(session_data.active_sketch, Some(id));

    let view = session(&mut project, &reg, data, SessionChange::CloseDraft);
    autosave.flush(&project, &view, &reg).unwrap();
    assert!(!recovery_path(&dir).exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_open_sketch_pattern_dialog_is_kept_and_reopened_where_it_opened() {
    use modeling_module::operation::sketch_pattern::{PatternKind, SketchPattern};
    use modeling_module::session_data::PatternDraft;
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
        .primary;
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
            suppressed: false,
        },
        origin: DraftOrigin::New { before: None },
        preview: true,
        history: vec![],
        redo: vec![],
    };
    session(&mut project, &reg, data, SessionChange::OpenDraft(draft));
    session(&mut project, &reg, data, SessionChange::EnterSketch(id));
    let opened_at = recovery::KEPT_CHECKPOINTS + 1;
    for _ in 0..=opened_at {
        session(&mut project, &reg, data, SessionChange::CheckpointDraft);
    }
    let mirror = SketchPattern {
        sources: vec![Uuid::new_v4()],
        kind: PatternKind::Mirror {
            axis: Uuid::new_v4(),
        },
    };
    let dialog = PatternDraft {
        id: Uuid::new_v4(),
        pattern: mirror.clone(),
        opened: mirror.clone(),
        existing: false,
        layouts: [mirror.kind.clone(), mirror.kind.clone(), mirror.kind],
        texts: std::collections::BTreeMap::new(),
        history: opened_at,
        preview_from: Some(opened_at),
    };
    let view = session(
        &mut project,
        &reg,
        data,
        SessionChange::SetSketchPattern(Some(dialog.clone())),
    );
    autosave.flush(&project, &view, &reg).unwrap();

    let kept = recovery::read(&dir, &reg).unwrap();
    let mut reopened = deserialize_project(&std::fs::read(log_path(&dir)).unwrap(), &reg).unwrap();
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&dir, &mut reopened, &reg, kept, &mut guards).unwrap();
    let view = reopened.create_view(&reg).unwrap();
    let session_data = view
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .session_data;
    let dropped = opened_at + 1 - recovery::KEPT_CHECKPOINTS;
    assert_eq!(
        session_data.sketch_pattern,
        Some(PatternDraft {
            history: opened_at - dropped,
            preview_from: Some(opened_at - dropped),
            ..dialog
        })
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_open_joint_draft_of_an_assembly_is_kept_and_reopened() {
    use assembly_module::joint::{Joint, JointKind};
    use assembly_module::session::{AssemblyDraft, DraftItem, DraftOrigin, SessionChange};
    use assembly_module::AssemblyModule;
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register_references::<AssemblyModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data = view
        .create_document::<AssemblyModule>(&mut cb, "/Table".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    let dir = std::env::temp_dir().join(format!("cadara-recovery-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    write_project(&log_path(&dir), &project, &reg).unwrap();
    let mut autosave = Autosave::new(dir.clone(), &project);
    let draft = AssemblyDraft {
        item: DraftItem::Joint(Joint {
            id: Uuid::new_v4(),
            name: "Revolute 1".into(),
            kind: JointKind::Revolute,
            ..Joint::default()
        }),
        origin: DraftOrigin::New,
        preview: true,
        history: vec![],
        redo: vec![],
        parameters_only: false,
    };
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    view.open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .apply_session(SessionChange::OpenDraft(draft.clone()), &mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let view = Arc::new(project.create_view(&reg).unwrap());
    autosave.flush(&project, &view, &reg).unwrap();

    let kept = recovery::read(&dir, &reg).unwrap();
    assert_eq!(kept.len(), 1);
    let mut reopened = deserialize_project(&std::fs::read(log_path(&dir)).unwrap(), &reg).unwrap();
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&dir, &mut reopened, &reg, kept, &mut guards).unwrap();
    let view = reopened.create_view(&reg).unwrap();
    let session_data = view
        .open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .session_data;
    assert_eq!(session_data.draft.as_ref(), Some(&draft));
    assert_eq!(session_data.draft_notice, None);
    std::fs::remove_dir_all(&dir).unwrap();
}

struct Parts {
    reg: project::ModuleRegistry,
    project: project::Project,
    parts: Vec<(project::DocumentId, project::DataId)>,
    dir: std::path::PathBuf,
}

/// A project with two parts, each keeping a sketch draft, and its folder.
fn two_parts() -> (Parts, Vec<recovery::KeptDraft>) {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut parts = Vec::new();
    for name in ["/Part 1", "/Part 2"] {
        let doc = view.create_document::<ModelingModule>(&mut cb, name.try_into().unwrap());
        parts.push((doc.id, doc.primary));
    }
    project.apply_changes(cb, &reg).unwrap();
    let dir = std::env::temp_dir().join(format!("cadara-recovery-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    for &(_, data) in &parts {
        let draft = Draft {
            step: Step {
                id: Uuid::new_v4(),
                name: "Sketch 1".into(),
                operation: ModelingOperation::Sketch(Sketch::default()),
                part_number: None,
                expressions: vec![],
                suppressed: false,
            },
            origin: DraftOrigin::New { before: None },
            preview: true,
            history: vec![],
            redo: vec![],
        };
        session(&mut project, &reg, data, SessionChange::OpenDraft(draft));
    }
    let kept = recovery::kept_drafts(&project.create_view(&reg).unwrap()).unwrap();
    for &(_, data) in &parts {
        session(&mut project, &reg, data, SessionChange::CloseDraft);
    }
    (
        Parts {
            reg,
            project,
            parts,
            dir,
        },
        kept,
    )
}

fn mark_crashed(dir: &std::path::Path, data: project::DataId) {
    std::fs::write(opening_path(dir), serde_json::to_vec(&[data]).unwrap()).unwrap();
}

fn session_of(p: &Parts, data: project::DataId) -> modeling_module::session_data::SessionData {
    let view = p.project.create_view(&p.reg).unwrap();
    view.open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .session_data
        .clone()
}

#[test]
fn only_the_draft_named_by_the_marker_reopens_held() {
    let (mut p, kept) = two_parts();
    let (crashed, other) = (p.parts[0].1, p.parts[1].1);
    mark_crashed(&p.dir, crashed);
    let mut guards = recovery::PreviewGuards::default();

    recovery::reopen(&p.dir, &mut p.project, &p.reg, kept, &mut guards).unwrap();

    let held = session_of(&p, crashed);
    assert!(held.draft.as_ref().is_some_and(|d| !d.preview));
    assert!(held.draft_notice.is_some());
    assert_eq!(
        recovery::notice_without_hold(held.draft_notice.as_deref()),
        None
    );
    let shown = session_of(&p, other);
    assert!(shown.draft.as_ref().is_some_and(|d| d.preview));
    assert_eq!(shown.draft_notice, None);
    assert!(guards.is_held(&p.dir, crashed));
    assert!(!guards.is_guarded(&p.dir, other));
    std::fs::remove_dir_all(&p.dir).unwrap();
}

#[test]
fn an_ended_hold_keeps_the_marker_until_a_build_with_the_preview_is_drawn() {
    let (mut p, kept) = two_parts();
    let crashed = p.parts[0].1;
    mark_crashed(&p.dir, crashed);
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&p.dir, &mut p.project, &p.reg, kept, &mut guards).unwrap();
    let view = p.project.create_view(&p.reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(crashed).unwrap();
    let held = Arc::new(data.persistent.build_session(data.session_data));
    let mut previewed = data.session_data.clone();
    if let Some(draft) = &mut previewed.draft {
        draft.preview = true;
    }
    let previewed = Arc::new(data.persistent.build_session(&previewed));

    assert!(guards.release(&p.dir, crashed, Some(&held)));
    assert!(opening_path(&p.dir).exists());
    guards.drawn(&p.dir, crashed, Some(&held), true);
    assert!(opening_path(&p.dir).exists());
    let rebuilt = Arc::new(data.persistent.build_session(data.session_data));
    guards.drawn(&p.dir, crashed, Some(&rebuilt), true);
    assert!(opening_path(&p.dir).exists());
    guards.drawn(&p.dir, crashed, Some(&previewed), true);
    assert!(!opening_path(&p.dir).exists());
    std::fs::remove_dir_all(&p.dir).unwrap();
}

#[test]
fn a_renamed_project_keeps_its_hold_and_clears_the_moved_marker() {
    let (mut p, kept) = two_parts();
    let crashed = p.parts[0].1;
    mark_crashed(&p.dir, crashed);
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&p.dir, &mut p.project, &p.reg, kept, &mut guards).unwrap();
    let renamed = p.dir.with_extension("renamed");
    std::fs::rename(&p.dir, &renamed).unwrap();

    guards.rename(&p.dir, &renamed);
    assert!(guards.is_held(&renamed, crashed));
    guards.forget(&renamed, crashed);
    assert!(!opening_path(&renamed).exists());
    assert!(!p.dir.exists());
    std::fs::remove_dir_all(&renamed).unwrap();
}
