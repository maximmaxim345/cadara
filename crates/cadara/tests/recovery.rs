use cadara_lib::workspaces::kinds;
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::session_data::{Draft, DraftOrigin, SessionChange};
use modeling_module::ModelingModule;
use std::sync::Arc;
use storage::files::{deserialize_project, write_project, Autosave};
use storage::layout::{log_path, opening_path, recovery_path};
use uuid::Uuid;
use workspace_kit::ui::recovery;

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
    let mut autosave = Autosave::new(dir.clone(), &project, cadara_lib::workspaces::shell_drafts);
    let id = Uuid::new_v4();
    let draft = Draft {
        item: Step {
            id,
            name: "Sketch 1".into(),
            operation: ModelingOperation::Sketch(Sketch::default()),
            part_number: None,
            expressions: vec![],
            suppressed: false,
        },
        origin: DraftOrigin::New(None),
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

    let kept = storage::recovery::read(&dir, &reg).unwrap();
    assert_eq!(kept.len(), 1);
    let mut reopened = deserialize_project(&std::fs::read(log_path(&dir)).unwrap(), &reg).unwrap();
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&dir, &mut reopened, &reg, &kinds(), kept, &mut guards).unwrap();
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
    let mut autosave = Autosave::new(dir.clone(), &project, cadara_lib::workspaces::shell_drafts);
    let id = Uuid::new_v4();
    let draft = Draft {
        item: Step {
            id,
            name: "Sketch 1".into(),
            operation: ModelingOperation::Sketch(Sketch::default()),
            part_number: None,
            expressions: vec![],
            suppressed: false,
        },
        origin: DraftOrigin::New(None),
        preview: true,
        history: vec![],
        redo: vec![],
    };
    session(&mut project, &reg, data, SessionChange::OpenDraft(draft));
    session(&mut project, &reg, data, SessionChange::EnterSketch(id));
    let opened_at = storage::recovery::KEPT_CHECKPOINTS + 1;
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

    let kept = storage::recovery::read(&dir, &reg).unwrap();
    let mut reopened = deserialize_project(&std::fs::read(log_path(&dir)).unwrap(), &reg).unwrap();
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&dir, &mut reopened, &reg, &kinds(), kept, &mut guards).unwrap();
    let view = reopened.create_view(&reg).unwrap();
    let session_data = view
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .session_data;
    let dropped = opened_at + 1 - storage::recovery::KEPT_CHECKPOINTS;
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
    use assembly_module::session::{
        AssemblyDraft, DraftItem, DraftOrigin, ItemDraft, SessionChange,
    };
    use assembly_module::AssemblyModule;
    let reg = modules::registry();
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
    let mut autosave = Autosave::new(dir.clone(), &project, cadara_lib::workspaces::shell_drafts);
    let draft = AssemblyDraft {
        draft: ItemDraft {
            item: DraftItem::Joint(Joint {
                id: Uuid::new_v4(),
                name: "Revolute 1".into(),
                kind: JointKind::Revolute,
                ..Joint::default()
            }),
            origin: DraftOrigin::New(()),
            preview: true,
            history: vec![],
            redo: vec![],
        },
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

    let kept = storage::recovery::read(&dir, &reg).unwrap();
    assert_eq!(kept.len(), 1);
    let mut reopened = deserialize_project(&std::fs::read(log_path(&dir)).unwrap(), &reg).unwrap();
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&dir, &mut reopened, &reg, &kinds(), kept, &mut guards).unwrap();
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
fn two_parts() -> (Parts, Vec<storage::recovery::KeptDraft>) {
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
            item: Step {
                id: Uuid::new_v4(),
                name: "Sketch 1".into(),
                operation: ModelingOperation::Sketch(Sketch::default()),
                part_number: None,
                expressions: vec![],
                suppressed: false,
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        };
        session(&mut project, &reg, data, SessionChange::OpenDraft(draft));
    }
    let kept = recovery::kept_drafts(&kinds(), &project.create_view(&reg).unwrap()).unwrap();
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

    recovery::reopen(&p.dir, &mut p.project, &p.reg, &kinds(), kept, &mut guards).unwrap();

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
    recovery::reopen(&p.dir, &mut p.project, &p.reg, &kinds(), kept, &mut guards).unwrap();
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
    recovery::reopen(&p.dir, &mut p.project, &p.reg, &kinds(), kept, &mut guards).unwrap();
    let renamed = p.dir.with_extension("renamed");
    std::fs::rename(&p.dir, &renamed).unwrap();

    guards.rename(&p.dir, &renamed);
    assert!(guards.is_held(&renamed, crashed));
    guards.forget(&renamed, crashed);
    assert!(!opening_path(&renamed).exists());
    assert!(!p.dir.exists());
    std::fs::remove_dir_all(&renamed).unwrap();
}

/// A project folder the app wrote with four drafts open, each with undo steps: an
/// Extrude edit and a new sketch in two Parts, a Move and an Insert in two Assemblies.
const FOUR_DRAFTS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/recovery/four-drafts"
);
const EXTRUDE_PART: Uuid = uuid::uuid!("1ca16bb6-07e6-42b7-b8a0-d9610f876096");
const SKETCH_PART: Uuid = uuid::uuid!("ad56d1fa-21d0-4fbf-8168-a0bdff371e7a");
const MOVE_ASSEMBLY: Uuid = uuid::uuid!("f8b3a074-f46e-4b7b-b138-817cc65131fd");
const INSERT_ASSEMBLY: Uuid = uuid::uuid!("ba1f2e6f-8722-4180-b417-6d6781a5a0cf");

/// A copy of the folder at `FOUR_DRAFTS` with its project loaded and its kept drafts read.
fn four_drafts() -> (
    std::path::PathBuf,
    project::ModuleRegistry,
    project::Project,
    Vec<storage::recovery::KeptDraft>,
) {
    let reg = modules::registry();
    let dir = std::env::temp_dir().join(format!("cadara-recovery-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let fixture = std::path::Path::new(FOUR_DRAFTS);
    std::fs::copy(log_path(fixture), log_path(&dir)).unwrap();
    std::fs::copy(recovery_path(fixture), recovery_path(&dir)).unwrap();
    let project = deserialize_project(&std::fs::read(log_path(&dir)).unwrap(), &reg).unwrap();
    let kept = storage::recovery::read(&dir, &reg).unwrap();
    (dir, reg, project, kept)
}

fn data_id(id: Uuid) -> project::DataId {
    serde_json::from_value(serde_json::json!(id)).unwrap()
}

fn part_draft(view: &project::ProjectView, id: Uuid) -> (Draft, Option<Uuid>, Option<String>) {
    let session = view
        .open_data_by_id::<ModelingModule>(data_id(id))
        .unwrap()
        .session_data;
    (
        session.draft.clone().unwrap(),
        session.active_sketch,
        session.draft_notice.clone(),
    )
}

fn assembly_draft(
    view: &project::ProjectView,
    id: Uuid,
) -> (assembly_module::session::AssemblyDraft, Option<String>) {
    let session = view
        .open_data_by_id::<assembly_module::AssemblyModule>(data_id(id))
        .unwrap()
        .session_data;
    (session.draft.clone().unwrap(), session.draft_notice.clone())
}

#[test]
fn kept_drafts_the_app_wrote_reopen_and_are_written_back_byte_for_byte() {
    use assembly_module::session::{DraftItem, DraftOrigin as ItemOrigin};
    use modeling_module::operation::extrude::{ExtrudeExtent, ExtrudeMode};
    let (dir, reg, mut project, kept) = four_drafts();
    let written = std::fs::read(recovery_path(&dir)).unwrap();
    let mut guards = recovery::PreviewGuards::default();

    recovery::reopen(
        &dir,
        &mut project,
        &reg,
        &kinds(),
        kept.clone(),
        &mut guards,
    )
    .unwrap();

    let view = project.create_view(&reg).unwrap();
    let mut again = recovery::kept_drafts(&kinds(), &view).unwrap();
    // Documents list in hash order, so the drafts come back in the file's order only once sorted.
    again.sort_by_key(|draft| kept.iter().position(|k| k.data == draft.data));
    assert_eq!(again, kept);
    // The file was written at version 1 of the format and the modules, so only the versions in
    // its prefix and header change.
    let rewritten = storage::recovery::encode(&again, &reg).unwrap();
    assert_eq!(&written[..8], b"CADARA\x01\x00");
    assert_eq!(&rewritten[..8], b"CADARA\x02\x00");
    let body = |bytes: &[u8]| String::from_utf8(project::format::decode(bytes).unwrap()).unwrap();
    let (written, again_written) = (body(&written), body(&rewritten));
    let drafts = |body: &str| body[body.find(r#","drafts":"#).unwrap()..].to_owned();
    assert_eq!(drafts(&again_written), drafts(&written));
    let modules =
        |body: &str| serde_json::from_str::<serde_json::Value>(body).unwrap()["modules"].clone();
    assert!(modules(&written)
        .as_object()
        .unwrap()
        .values()
        .all(|v| v == 1));
    assert!(modules(&again_written)
        .as_object()
        .unwrap()
        .values()
        .all(|v| v == 2));

    let (extrude, sketching, notice) = part_draft(&view, EXTRUDE_PART);
    let ModelingOperation::Extrude(op) = &extrude.item.operation else {
        panic!("the kept draft edits an Extrude");
    };
    assert_eq!(op.extent, ExtrudeExtent::Blind { depth: 15.0 });
    assert_eq!(op.picked_mode, Some(ExtrudeMode::NewBody));
    assert!(matches!(extrude.origin, DraftOrigin::Edit { ref edits } if !edits.is_empty()));
    assert_eq!((extrude.history.len(), extrude.redo.len()), (2, 1));
    assert_eq!((sketching, notice), (None, None));

    let (sketch, sketching, _) = part_draft(&view, SKETCH_PART);
    let ModelingOperation::Sketch(drawn) = &sketch.item.operation else {
        panic!("the kept draft is a sketch");
    };
    assert_eq!(
        drawn.entities.len(),
        4,
        "the rectangle without the undone circle"
    );
    assert_eq!(sketch.origin, DraftOrigin::New(None));
    assert_eq!((sketch.history.len(), sketch.redo.len()), (1, 1));
    assert_eq!(sketching, Some(sketch.item.id));

    let (moved, notice) = assembly_draft(&view, MOVE_ASSEMBLY);
    let DraftItem::Instance(instance) = &moved.draft.item else {
        panic!("the kept draft moves an instance");
    };
    assert_eq!(instance.placement.rotation_deg, [0.0, 0.0, 30.0]);
    assert!(matches!(moved.draft.origin, ItemOrigin::Edit { ref edits } if !edits.is_empty()));
    assert_eq!((moved.draft.history.len(), moved.draft.redo.len()), (2, 1));
    assert_eq!(notice, None);

    let (inserted, _) = assembly_draft(&view, INSERT_ASSEMBLY);
    let DraftItem::Instance(instance) = &inserted.draft.item else {
        panic!("the kept draft inserts an instance");
    };
    assert_eq!(instance.placement.translation, [10.0, 0.0, 0.0]);
    assert_eq!(instance.placement.rotation_deg, [0.0, 0.0, 45.0]);
    assert_eq!(inserted.draft.origin, ItemOrigin::New(()));
    assert_eq!(
        (inserted.draft.history.len(), inserted.draft.redo.len()),
        (2, 0)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_kept_edit_draft_whose_item_was_deleted_reopens_as_new_with_its_undo_steps() {
    use assembly_module::assembly::AssemblyTransaction;
    use assembly_module::session::DraftOrigin as ItemOrigin;
    use modeling_module::persistent_data::{Delete, ModelingTransaction};
    let (dir, reg, mut project, kept) = four_drafts();
    let (untouched_dir, _, mut untouched, _) = four_drafts();
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(
        &untouched_dir,
        &mut untouched,
        &reg,
        &kinds(),
        kept.clone(),
        &mut guards,
    )
    .unwrap();
    let view = untouched.create_view(&reg).unwrap();
    let (extrude, ..) = part_draft(&view, EXTRUDE_PART);
    let (moved, _) = assembly_draft(&view, MOVE_ASSEMBLY);
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    view.open_data_by_id::<ModelingModule>(data_id(EXTRUDE_PART))
        .unwrap()
        .apply_persistent(
            ModelingTransaction::Delete(Delete {
                id: extrude.item.id,
                name: extrude.item.name.clone(),
            }),
            &mut cb,
        );
    view.open_data_by_id::<assembly_module::AssemblyModule>(data_id(MOVE_ASSEMBLY))
        .unwrap()
        .apply_persistent(
            AssemblyTransaction::RemoveInstance(moved.draft.item.id()),
            &mut cb,
        );
    project.apply_changes(cb, &reg).unwrap();

    recovery::reopen(&dir, &mut project, &reg, &kinds(), kept, &mut guards).unwrap();

    let view = project.create_view(&reg).unwrap();
    let (part, _, notice) = part_draft(&view, EXTRUDE_PART);
    assert_eq!(part.origin, DraftOrigin::New(None));
    assert_eq!(part.item, extrude.item);
    assert_eq!(part.history, extrude.history);
    assert_eq!(part.redo, extrude.redo);
    assert!(notice.is_some_and(|n| n.contains("deleted since")));
    let (assembly, notice) = assembly_draft(&view, MOVE_ASSEMBLY);
    assert_eq!(assembly.draft.origin, ItemOrigin::New(()));
    assert_eq!(assembly.draft.item, moved.draft.item);
    assert_eq!(assembly.draft.history, moved.draft.history);
    assert_eq!(assembly.draft.redo, moved.draft.redo);
    assert!(notice.is_some_and(|n| n.contains("deleted since")));
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(&untouched_dir).unwrap();
}

#[test]
fn an_open_extrude_up_to_a_datum_is_kept_and_reopened() {
    use modeling_module::operation::extrude::{
        Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection,
    };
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
    let mut autosave = Autosave::new(dir.clone(), &project, cadara_lib::workspaces::shell_drafts);
    let draft = Draft {
        item: Step {
            id: Uuid::new_v4(),
            name: "Extrude 1".into(),
            operation: ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::new_v4(),
                extent: ExtrudeExtent::UpToDatum(Uuid::new_v4()),
                picked_mode: Some(ExtrudeMode::Add),
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
            }),
            part_number: None,
            expressions: vec![],
            suppressed: false,
        },
        origin: DraftOrigin::New(None),
        preview: true,
        history: vec![],
        redo: vec![],
    };
    let view = session(
        &mut project,
        &reg,
        data,
        SessionChange::OpenDraft(draft.clone()),
    );
    autosave.flush(&project, &view, &reg).unwrap();

    let kept = storage::recovery::read(&dir, &reg).unwrap();
    let mut reopened = deserialize_project(&std::fs::read(log_path(&dir)).unwrap(), &reg).unwrap();
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&dir, &mut reopened, &reg, &kinds(), kept, &mut guards).unwrap();
    let view = reopened.create_view(&reg).unwrap();
    let session_data = view
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .session_data;
    assert_eq!(session_data.draft.as_ref(), Some(&draft));
    assert_eq!(session_data.draft_notice, None);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The expressions of the open dialog of the Part `part`, and of the one of the Assembly `table`.
#[cfg(debug_driver)]
fn dialog_texts(
    view: &project::ProjectView,
    table: project::DataId,
    part: project::DataId,
) -> [Vec<String>; 2] {
    let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let draft = part.session_data.draft.as_ref().expect("the part's dialog");
    let expressions = draft.item.expressions.iter();
    let in_part = expressions.map(|(_, e)| e.text.clone()).collect();
    let table = view
        .open_data_by_id::<assembly_module::AssemblyModule>(table)
        .unwrap();
    let draft = table.session_data.draft.as_ref().expect("the Move dialog");
    let in_table = draft.draft.item.texts().map(str::to_owned).collect();
    [in_part, in_table]
}

#[cfg(debug_driver)]
#[test]
fn kept_dialogs_of_an_assembly_and_its_part_follow_parameters_changed_since() {
    use assembly_module::assembly::AssemblyTransaction;
    use assembly_module::AssemblyModule;
    let mut a = cadara_lib::harness::WorkspaceHarness::assembly();
    let table = a.data();
    for parameter in ["gap=7", "depth=3", "old=5", "unread=1"] {
        a.msg(&format!("addparam:{parameter}"));
    }
    a.msg("newpart");
    let part = a
        .view()
        .open_data_by_id::<AssemblyModule>(table)
        .unwrap()
        .persistent
        .instances()[0]
        .source;
    a.open_tab(part);
    a.msg("add:sketch");
    a.msg("plane:xy");
    a.msg("tool:rect");
    a.click_sketch(0.0, 0.0);
    a.click_sketch(40.0, 25.0);
    a.msg("finish");
    a.msg("add:extrude");
    a.msg("accept");
    a.msg("add:extrude");
    a.msg("value:depth * 3 + old");
    a.show_tab_of(table);
    a.msg("ground:0");
    a.msg("move:0");
    a.msg("value:y=gap");
    a.msg("accept");
    a.msg("move:0");
    a.msg("value:x=gap + depth * 2 + old");
    let dir = std::env::temp_dir().join(format!("cadara-recovery-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    a.save(&dir);
    let reg = modules::registry();
    let kept = storage::recovery::read(&dir, &reg).unwrap();
    assert_eq!(kept.len(), 2);

    let reopened = |changes: Vec<AssemblyTransaction>| {
        let log = std::fs::read(log_path(&dir)).unwrap();
        let mut project = deserialize_project(&log, &reg).unwrap();
        for change in changes {
            let view = project.create_view(&reg).unwrap();
            let mut cb = project::ChangeBuilder::from(&view);
            view.open_data_by_id::<AssemblyModule>(table)
                .unwrap()
                .apply_persistent(change, &mut cb);
            project.apply_changes(cb, &reg).unwrap();
        }
        let mut guards = recovery::PreviewGuards::default();
        let kept = kept.clone();
        recovery::reopen(&dir, &mut project, &reg, &kinds(), kept, &mut guards).unwrap();
        dialog_texts(&project.create_view(&reg).unwrap(), table, part)
    };
    assert_eq!(
        reopened(vec![]),
        [
            vec!["depth * 3 + old"],
            vec!["gap", "gap + depth * 2 + old"]
        ]
    );
    let rename = |from: &str, to: &str| AssemblyTransaction::RenameParameter {
        from: from.into(),
        to: to.into(),
    };
    assert_eq!(
        reopened(vec![
            rename("gap", "waiting"),
            rename("depth", "gap"),
            rename("waiting", "depth"),
            AssemblyTransaction::DeleteParameter {
                name: "old".into(),
                value: None,
            },
        ]),
        [
            vec!["gap * 3 + (5)"],
            vec!["depth", "depth + gap * 2 + (5)"]
        ]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
