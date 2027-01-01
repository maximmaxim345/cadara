use assembly_module::AssemblyModule;
use cadara_lib::workspaces::kinds;
use modeling_module::operation::sketch::{Sketch, SketchEntity};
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
            merged: false,
            piece_marks: vec![],
            joins_touching: true,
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

#[cfg(debug_driver)]
fn sketch_with_pitch() -> cadara_lib::harness::WorkspaceHarness {
    let mut part = cadara_lib::harness::WorkspaceHarness::part();
    part.msg("addparam:pitch=3 mm");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

#[cfg(debug_driver)]
fn check_sketch_rename(mut part: cadara_lib::harness::WorkspaceHarness, expected: &str) {
    use modeling_module::persistent_data::ModelingTransaction;
    use part_workspace::PartWorkspace;
    use workspace::Workspace;

    let data = part.data();
    let kept = PartWorkspace::kept_draft(part.view(), data)
        .unwrap()
        .unwrap();
    part.change_elsewhere::<ModelingModule>(
        data,
        [ModelingTransaction::RenameParameter {
            from: "pitch".into(),
            to: "spacing".into(),
        }],
    );
    let fields = part.ui_field_texts();
    assert!(fields.iter().any(|text| text == expected), "{fields:?}");

    let mut cb = project::ChangeBuilder::from(part.view().as_ref());
    part.view()
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .apply_session(SessionChange::CloseDraft, &mut cb);
    PartWorkspace::restore_draft(
        part.view(),
        data,
        serde_json::from_str(&kept).unwrap(),
        false,
        &mut cb,
    )
    .unwrap();
    part.apply_elsewhere(cb);
    part.reopen();
    let fields = part.ui_field_texts();
    assert!(fields.iter().any(|text| text == expected), "{fields:?}");
    part.msg("accept");
    let session = part
        .view()
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .session_data;
    assert!(session.active_sketch.is_some());
    assert!(session.sketch_pattern.is_none());
    assert!(session.sketch_fillet.is_none());
    assert!(session.sketch_transform.is_none());
}

#[cfg(debug_driver)]
#[test]
fn sketch_move_recovers_a_name_used_only_in_its_typed_distance() {
    let mut part = sketch_with_pitch();
    part.msg("tool:circle");
    part.click_sketch(10.0, 10.0);
    part.click_sketch(20.0, 10.0);
    part.msg("tool:select");
    part.msg("smove");
    part.msg("smcurve:0");
    part.msg("smvalue:x=pitch");
    check_sketch_rename(part, "spacing");
}

/// A circle at x 10 mm whose open Move dialog holds `typed` as its X distance, quit and opened
/// again after another window ran `meanwhile` on the saved project.
#[cfg(debug_driver)]
fn recovered_move(
    typed: &str,
    meanwhile: impl FnOnce(&mut cadara_lib::harness::WorkspaceHarness),
) -> cadara_lib::harness::WorkspaceHarness {
    use cadara_lib::harness::WorkspaceHarness;
    let mut part = sketch_with_pitch();
    part.msg("tool:circle");
    part.click_sketch(10.0, 10.0);
    part.click_sketch(20.0, 10.0);
    part.msg("tool:select");
    part.msg("smove");
    part.msg("smcurve:0");
    part.msg(&format!("smvalue:x={typed}"));
    let dir = std::env::temp_dir().join(format!("cadara-recovery-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    part.save(&dir);
    let kept = std::fs::read(recovery_path(&dir)).unwrap();
    let mut other = WorkspaceHarness::load(&dir, part.data());
    meanwhile(&mut other);
    other.save(&dir);
    std::fs::write(recovery_path(&dir), kept).unwrap();
    let recovered = WorkspaceHarness::recover(&dir, part.data());
    std::fs::remove_dir_all(&dir).unwrap();
    recovered
}

/// Where the open sketch has the center of its circle along x once the Move dialog is accepted.
#[cfg(debug_driver)]
fn accepted_center(part: &mut cadara_lib::harness::WorkspaceHarness) -> f64 {
    part.msg("accept");
    let view = std::sync::Arc::clone(part.view());
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    assert!(data.session_data.sketch_transform.is_none());
    let draft = data.session_data.draft.as_ref().unwrap();
    let ModelingOperation::Sketch(sketch) = &draft.item.operation else {
        panic!("the draft is a sketch");
    };
    let center = sketch.entities.iter().find_map(|(_, entity)| match entity {
        SketchEntity::Circle { center, .. } => Some(*center),
        _ => None,
    });
    sketch
        .point_position(center.expect("the circle is there"))
        .unwrap()
        .x
}

#[cfg(debug_driver)]
#[test]
fn a_recovered_move_takes_the_value_its_renamed_parameter_has_by_now() {
    use modeling_module::persistent_data::ModelingTransaction;
    let mut part = recovered_move("pitch", |other| {
        let data = other.data();
        let view = std::sync::Arc::clone(other.view());
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let mut pitch = part.persistent.parameters()[0].clone();
        pitch.expression.text = "9 mm".into();
        other.change_elsewhere::<ModelingModule>(
            data,
            [
                ModelingTransaction::SetParameter(pitch),
                ModelingTransaction::RenameParameter {
                    from: "pitch".into(),
                    to: "spacing".into(),
                },
            ],
        );
    });
    let fields = part.ui_field_texts();
    assert!(fields.iter().any(|text| text == "spacing"), "{fields:?}");
    assert!((accepted_center(&mut part) - 19.0).abs() < 1e-6);
}

#[cfg(debug_driver)]
#[test]
fn a_recovered_move_keeps_its_distance_when_the_units_changed_meanwhile() {
    let mut part = recovered_move("5", |other| other.msg("units:in"));
    let fields = part.ui_field_texts();
    assert!(fields.iter().any(|text| text == "5 mm"), "{fields:?}");
    assert!((accepted_center(&mut part) - 15.0).abs() < 1e-6);

    let mut part = recovered_move("5", |_| ());
    let fields = part.ui_field_texts();
    assert!(fields.iter().any(|text| text == "5"), "{fields:?}");
    assert!((accepted_center(&mut part) - 15.0).abs() < 1e-6);
}

#[cfg(debug_driver)]
#[test]
fn sketch_fillet_recovers_a_renamed_radius() {
    let mut part = sketch_with_pitch();
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("tool:select");
    part.msg("sfillet:fillet");
    part.msg("sfcorner:1");
    part.msg("sfvalue:radius=pitch");
    check_sketch_rename(part, "spacing");
}

#[cfg(debug_driver)]
#[test]
fn sketch_pattern_recovers_a_renamed_spacing() {
    let mut part = sketch_with_pitch();
    part.msg("tool:circle");
    part.click_sketch(10.0, 10.0);
    part.click_sketch(13.0, 10.0);
    part.msg("tool:select");
    part.msg("spattern:linear");
    part.wait(600);
    part.click_sketch(13.0, 10.0);
    part.msg("spfield:direction");
    part.click_sketch(-20.0, 0.0);
    part.msg("value:count=2");
    part.msg("value:spacing=pitch * 5");
    check_sketch_rename(part, "spacing * 5");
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
            merged: false,
            piece_marks: vec![],
            joins_touching: true,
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
    let mirror = SketchPattern::new(
        vec![Uuid::new_v4()],
        PatternKind::Mirror {
            axis: Uuid::new_v4(),
        },
    );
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

/// Keeps `draft` of an assembly made by `changes`, reopens it as after a crash and returns the
/// assembly with its session then.
fn reopened_assembly(
    changes: Vec<assembly_module::assembly::AssemblyTransaction>,
    draft: &assembly_module::session::AssemblyDraft,
) -> (
    assembly_module::assembly::Assembly,
    assembly_module::session::AssemblySession,
) {
    use assembly_module::session::SessionChange;
    let reg = modules::registry();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data = view
        .create_document::<AssemblyModule>(&mut cb, "/Table".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    for change in changes {
        view.open_data_by_id::<AssemblyModule>(data)
            .unwrap()
            .apply_persistent(change, &mut cb);
    }
    project.apply_changes(cb, &reg).unwrap();
    let dir = std::env::temp_dir().join(format!("cadara-recovery-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    write_project(&log_path(&dir), &project, &reg).unwrap();
    let mut autosave = Autosave::new(dir.clone(), &project, cadara_lib::workspaces::shell_drafts);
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
    std::fs::remove_dir_all(&dir).unwrap();
    let view = reopened.create_view(&reg).unwrap();
    let opened = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    (opened.persistent.clone(), opened.session_data.clone())
}

#[test]
fn an_open_joint_or_motion_link_draft_of_an_assembly_is_kept_and_reopened() {
    use assembly_module::joint::{Joint, JointKind};
    use assembly_module::motion_link::{LinkedMotion, LinkedValue, MotionLink};
    use assembly_module::number::Number;
    use assembly_module::session::{AssemblyDraft, DraftItem, DraftOrigin, ItemDraft};
    let joint = DraftItem::Joint(Joint {
        id: Uuid::new_v4(),
        name: "Revolute 1".into(),
        kind: JointKind::Revolute,
        ..Joint::default()
    });
    let picked = LinkedValue {
        joint: Uuid::new_v4(),
        number: Number::Offset,
        per: 2.5,
        at: -7.0,
    };
    let link = DraftItem::MotionLink(MotionLink {
        id: Uuid::new_v4(),
        name: "Motion link 1".into(),
        motion: LinkedMotion {
            sides: [Some(picked), None],
            reversed: true,
            teeth: Some([20, 40]),
        },
    });
    for item in [joint, link] {
        let draft = AssemblyDraft {
            draft: ItemDraft {
                item,
                origin: DraftOrigin::New(()),
                preview: true,
                history: vec![],
                redo: vec![],
            },
            parameters_only: false,
        };
        let (_, session_data) = reopened_assembly(vec![], &draft);
        assert_eq!(session_data.draft.as_ref(), Some(&draft));
        assert_eq!(session_data.draft_notice, None);
    }
}

#[test]
fn an_open_positions_dialog_is_kept_and_reopened() {
    use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
    use assembly_module::flexible::Position;
    use assembly_module::number::Number;
    use assembly_module::session::{AssemblyDraft, DraftItem, DraftOrigin, ItemDraft};
    let instance: Instance = serde_json::from_value(serde_json::json!({
        "id": Uuid::from_u128(1),
        "source": Uuid::from_u128(2),
        "target": "Whole",
        "name": "",
        "number": 1,
        "placement": {"translation": [0.0, 0.0, 0.0], "rotation_deg": [0.0, 0.0, 0.0]},
        "grounded": true,
        "flexible": {"values": [{"joint": Uuid::from_u128(3), "angle_deg": 20.0}]},
    }))
    .unwrap();
    let slid = AssemblyTransaction::EditInstance {
        id: instance.id,
        change: InstanceChange::SetPosition(Position {
            path: vec![Uuid::from_u128(4)],
            joint: Uuid::from_u128(5),
            number: Number::Offset,
            value: Some(12.5),
        }),
    };
    let mut draft = AssemblyDraft {
        draft: ItemDraft {
            item: DraftItem::Instance(instance.clone()),
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        },
        parameters_only: true,
    };
    draft.draft.checkpoint();
    draft.draft.edit(slid.clone());

    let placed = vec![AssemblyTransaction::AddInstance(instance)];
    let (assembly, session_data) = reopened_assembly(placed, &draft);
    assert_eq!(session_data.draft.as_ref(), Some(&draft));
    let accepted = session_data.draft.unwrap().accept(&assembly, None);
    assert_eq!(accepted, [slid], "Accept stores what was moved alone");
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
                merged: false,
                piece_marks: vec![],
                joins_touching: true,
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        };
        session(&mut project, &reg, data, SessionChange::OpenDraft(draft));
    }
    let open = recovery::kept_drafts(
        &kinds(),
        &project.create_view(&reg).unwrap(),
        project.current_branch(),
    )
    .unwrap();
    let written = storage::recovery::encode(&open, &reg).unwrap();
    let kept = storage::recovery::decode(&written, &reg).unwrap();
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

#[test]
fn an_open_sketch_move_dialog_is_kept_and_reopened_where_it_opened() {
    use modeling_module::operation::sketch::Point2D;
    use modeling_module::operation::sketch_transform::{
        TransformCenter, TransformValue, TransformValues,
    };
    use modeling_module::session_data::{TransformDialog, TransformDraft};
    let (mut p, kept) = two_parts();
    let data = p.parts[0].1;
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&p.dir, &mut p.project, &p.reg, &kinds(), kept, &mut guards).unwrap();
    let sketch = session_of(&p, data).draft.unwrap().item.id;
    session(
        &mut p.project,
        &p.reg,
        data,
        SessionChange::EnterSketch(sketch),
    );
    let opened_at = storage::recovery::KEPT_CHECKPOINTS + 1;
    for _ in 0..=opened_at {
        session(&mut p.project, &p.reg, data, SessionChange::CheckpointDraft);
    }
    let opened = TransformDialog {
        picks: vec![Uuid::new_v4()],
        center: TransformCenter::Middle,
        values: TransformValues::default(),
        copy: false,
    };
    let dialog = TransformDraft {
        id: Uuid::new_v4(),
        dialog: TransformDialog {
            center: TransformCenter::At(Point2D::new(1.5, -2.0)),
            values: TransformValues {
                angle: 30.0,
                ..TransformValues::default()
            },
            copy: true,
            ..opened.clone()
        },
        opened,
        texts: [(TransformValue::Angle, "15*2".to_string())].into(),
        history: opened_at,
    };
    let view = session(
        &mut p.project,
        &p.reg,
        data,
        SessionChange::SetSketchTransform(Some(dialog.clone())),
    );

    let kept = recovery::kept_drafts(&kinds(), &view, project::BranchId::main()).unwrap();
    let stored = storage::recovery::encode(&kept, &p.reg).unwrap();
    std::fs::write(recovery_path(&p.dir), stored).unwrap();
    let kept = storage::recovery::read(&p.dir, &p.reg).unwrap();
    session(&mut p.project, &p.reg, data, SessionChange::CloseDraft);
    recovery::reopen(&p.dir, &mut p.project, &p.reg, &kinds(), kept, &mut guards).unwrap();

    let dropped = opened_at + 1 - storage::recovery::KEPT_CHECKPOINTS;
    assert_eq!(
        session_of(&p, data).sketch_transform,
        Some(TransformDraft {
            history: opened_at - dropped,
            ..dialog
        })
    );
    std::fs::remove_dir_all(&p.dir).unwrap();
}

/// Names `data` in the marker as format version 1 wrote it, a bare data id.
fn mark_crashed(dir: &std::path::Path, data: project::DataId) {
    std::fs::write(opening_path(dir), serde_json::to_vec(&[data]).unwrap()).unwrap();
}

fn kept(open: &storage::recovery::OpenDraft) -> storage::recovery::KeptDraft {
    storage::recovery::KeptDraft {
        branch: open.branch,
        document: open.document,
        data: open.data,
        module: open.module,
        draft: serde_json::from_str(&open.draft).unwrap(),
    }
}

/// A recovery file as format version 1 wrote it: prefix version 1 and no `branch` on a draft.
fn version_1_recovery(
    kept: &[storage::recovery::KeptDraft],
    reg: &project::ModuleRegistry,
) -> Vec<u8> {
    let open: Vec<_> = kept.iter().map(Into::into).collect();
    let bytes = storage::recovery::encode(&open, reg).unwrap();
    let mut body: serde_json::Value =
        serde_json::from_slice(&project::format::decode(&bytes).unwrap()).unwrap();
    for draft in body["drafts"].as_array_mut().unwrap() {
        draft.as_object_mut().unwrap().remove("branch");
    }
    let mut old = project::format::encode(&serde_json::to_vec(&body).unwrap());
    old[6..8].copy_from_slice(&1u16.to_le_bytes());
    old
}

#[test]
fn a_version_1_recovery_file_opens_with_its_drafts_on_main() {
    let (p, kept) = two_parts();
    let old = version_1_recovery(&kept, &p.reg);
    assert!(!String::from_utf8_lossy(&project::format::decode(&old).unwrap()).contains("branch"));
    let read = storage::recovery::decode(&old, &p.reg).unwrap();
    assert_eq!(read, kept);
    assert!(read.iter().all(|d| d.branch == project::BranchId::main()));
    let open: Vec<_> = read.iter().map(Into::into).collect();
    let written = storage::recovery::encode(&open, &p.reg).unwrap();
    assert_eq!(&written[..8], b"CADARA\x02\x00");
    std::fs::remove_dir_all(&p.dir).unwrap();
}

#[test]
fn the_marker_names_a_branch_and_data_pair_and_reads_both_forms() {
    let (mut p, kept) = two_parts();
    let (crashed, other) = (p.parts[0].1, p.parts[1].1);
    let main = project::BranchId::main();
    std::fs::write(
        opening_path(&p.dir),
        serde_json::to_vec(&serde_json::json!([[main, crashed]])).unwrap(),
    )
    .unwrap();
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&p.dir, &mut p.project, &p.reg, &kinds(), kept, &mut guards).unwrap();
    assert!(guards.is_held(&p.dir, crashed));
    assert!(!guards.is_guarded(&p.dir, other));
    guards.arm(&p.dir, other, None);
    let marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(opening_path(&p.dir)).unwrap()).unwrap();
    let mut named: Vec<_> = marker.as_array().unwrap().clone();
    named.sort_by_key(ToString::to_string);
    let mut expected = vec![
        serde_json::json!([main, crashed]),
        serde_json::json!([main, other]),
    ];
    expected.sort_by_key(ToString::to_string);
    assert_eq!(named, expected);
    std::fs::remove_dir_all(&p.dir).unwrap();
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
    let mut again = recovery::kept_drafts(&kinds(), &view, project.current_branch()).unwrap();
    // Documents list in hash order, so the drafts come back in the file's order only once sorted.
    again.sort_by_key(|draft| kept.iter().position(|k| k.data == draft.data));
    assert_eq!(again, kept.iter().map(Into::into).collect::<Vec<_>>());
    // The fixture was written at version 1 of the format and the modules: written back, it is the
    // same body with the module versions of today and the branch of each draft, Main.
    assert_eq!(&written[..8], b"CADARA\x01\x00");
    let again = storage::recovery::encode(&again, &reg).unwrap();
    assert_eq!(&again[..8], b"CADARA\x02\x00");
    let body = |bytes: &[u8]| -> serde_json::Value {
        serde_json::from_slice(&project::format::decode(bytes).unwrap()).unwrap()
    };
    let mut expected = body(&written);
    // A module raised since the fixture was written names the version it has now.
    for (module, version) in expected["modules"].as_object_mut().unwrap() {
        assert_eq!(*version, 1);
        let module: project::ModuleId = serde_json::from_value(serde_json::json!(module)).unwrap();
        *version = serde_json::json!(reg.version(module).unwrap());
    }
    for draft in expected["drafts"].as_array_mut().unwrap() {
        draft["branch"] = serde_json::json!(project::BranchId::main());
    }
    assert_eq!(body(&again), expected);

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

/// Quits with a new step of `operation` open and checks that its draft comes back as it was.
#[track_caller]
fn assert_kept_and_reopened(operation: ModelingOperation) {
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
            name: "Step 1".into(),
            operation,
            part_number: None,
            expressions: vec![],
            suppressed: false,
            merged: false,
            piece_marks: vec![],
            joins_touching: true,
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

#[cfg(debug_driver)]
fn checkpoint_dialogs(
    a: &mut cadara_lib::harness::WorkspaceHarness,
    table: project::DataId,
    part: project::DataId,
) {
    // Keep both formulas in an undo step as well as in the dialog.
    let mut cb = project::ChangeBuilder::from(a.view().as_ref());
    a.view()
        .open_data_by_id::<ModelingModule>(part)
        .unwrap()
        .apply_session(SessionChange::CheckpointDraft, &mut cb);
    a.view()
        .open_data_by_id::<AssemblyModule>(table)
        .unwrap()
        .apply_session(
            assembly_module::session::SessionChange::CheckpointDraft,
            &mut cb,
        );
    a.apply_elsewhere(cb);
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
    let in_part: Vec<_> = expressions.map(|(_, e)| e.text.clone()).collect();
    let previous = &draft.history.last().unwrap().snapshot.expressions;
    assert!(previous.iter().map(|(_, e)| &e.text).eq(&in_part));
    let table = view
        .open_data_by_id::<assembly_module::AssemblyModule>(table)
        .unwrap();
    let draft = table.session_data.draft.as_ref().expect("the Move dialog");
    let in_table: Vec<_> = draft.draft.item.texts().map(str::to_owned).collect();
    let previous = &draft.draft.history.last().unwrap().snapshot;
    assert!(previous.texts().eq(in_table.iter().map(String::as_str)));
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
    checkpoint_dialogs(&mut a, table, part);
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
    assert_eq!(
        reopened(vec![
            AssemblyTransaction::DeleteParameter {
                name: "old".into(),
                value: None
            },
            AssemblyTransaction::SetParameter(modeling_module::expression::Parameter::new(
                "old", "40"
            )),
        ]),
        [
            vec!["depth * 3 + (5)"],
            vec!["gap", "gap + depth * 2 + (5)"]
        ]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A new sketch draft named `name`.
fn sketch_draft(name: &str) -> Draft {
    Draft {
        item: Step {
            id: Uuid::new_v4(),
            name: name.into(),
            operation: ModelingOperation::Sketch(Sketch::default()),
            part_number: None,
            expressions: vec![],
            suppressed: false,
            merged: false,
            piece_marks: vec![],
            joins_touching: true,
        },
        origin: DraftOrigin::New(None),
        preview: true,
        history: vec![],
        redo: vec![],
    }
}

/// The draft of `data` on the open branch of `project`.
fn draft_of(
    project: &project::Project,
    reg: &project::ModuleRegistry,
    data: project::DataId,
) -> Option<Draft> {
    let view = project.create_view(reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(data).unwrap();
    data.session_data.draft.clone()
}

#[test]
fn drafts_on_two_branches_are_kept_and_each_reopens_on_its_branch() {
    let (mut p, _) = two_parts();
    let data = p.parts[0].1;
    let mut autosave = Autosave::new(
        p.dir.clone(),
        &p.project,
        cadara_lib::workspaces::shell_drafts,
    );
    let on_main = sketch_draft("Main sketch");
    let view = session(
        &mut p.project,
        &p.reg,
        data,
        SessionChange::OpenDraft(on_main.clone()),
    );
    autosave.flush(&p.project, &view, &p.reg).unwrap();
    let tall = project::BranchId::new();
    p.project.create_branch(tall, "Tall", &p.reg).unwrap();
    let on_tall = sketch_draft("Tall sketch");
    let view = session(
        &mut p.project,
        &p.reg,
        data,
        SessionChange::OpenDraft(on_tall.clone()),
    );
    autosave.flush(&p.project, &view, &p.reg).unwrap();

    let mut kept = storage::recovery::read(&p.dir, &p.reg).unwrap();
    kept.sort_by_key(|k| k.branch != project::BranchId::main());
    assert_eq!(
        kept.iter().map(|k| (k.branch, k.data)).collect::<Vec<_>>(),
        [(project::BranchId::main(), data), (tall, data)],
        "the parked draft of Main stays in the recovery file"
    );
    std::fs::write(
        opening_path(&p.dir),
        serde_json::to_vec(&serde_json::json!([[tall, data]])).unwrap(),
    )
    .unwrap();

    let mut reopened =
        deserialize_project(&std::fs::read(log_path(&p.dir)).unwrap(), &p.reg).unwrap();
    reopened.set_user(project::UserId::local(), None);
    let open = reopened.open_branch_of_user(&p.reg).unwrap();
    assert_eq!(open, tall);
    reopened.switch_branch(open);
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&p.dir, &mut reopened, &p.reg, &kinds(), kept, &mut guards).unwrap();
    assert_eq!(reopened.current_branch(), tall);
    assert_eq!(
        draft_of(&reopened, &p.reg, data).unwrap().item.name,
        "Tall sketch"
    );
    assert!(
        guards.is_held(&p.dir, data),
        "the crash on Tall holds Tall's preview"
    );
    reopened.switch_branch(project::BranchId::main());
    guards.open_branch(&p.dir, project::BranchId::main());
    assert_eq!(
        draft_of(&reopened, &p.reg, data).unwrap().item.name,
        "Main sketch"
    );
    assert!(
        !guards.is_guarded(&p.dir, data),
        "Main's draft of the same data is not held"
    );
    guards.arm(&p.dir, data, None);
    let marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(opening_path(&p.dir)).unwrap()).unwrap();
    let mut named: Vec<_> = marker.as_array().unwrap().clone();
    named.sort_by_key(ToString::to_string);
    let mut expected = vec![
        serde_json::json!([project::BranchId::main(), data]),
        serde_json::json!([tall, data]),
    ];
    expected.sort_by_key(ToString::to_string);
    assert_eq!(named, expected);
    std::fs::remove_dir_all(&p.dir).unwrap();
}

#[test]
fn a_draft_of_a_branch_that_is_gone_is_reported_and_the_others_open() {
    let (mut p, _) = two_parts();
    let data = p.parts[0].1;
    let view = session(
        &mut p.project,
        &p.reg,
        data,
        SessionChange::OpenDraft(sketch_draft("Main sketch")),
    );
    let on_main = cadara_lib::workspaces::shell_drafts(&view, project::BranchId::main()).unwrap();
    let mut gone = on_main.clone();
    let gone_branch = project::BranchId::new();
    gone[0].branch = gone_branch;
    let mut reopened = p.project.as_new_project();
    let mut guards = recovery::PreviewGuards::default();
    let drafts = gone.iter().chain(&on_main).map(kept).collect();
    let error = recovery::reopen(&p.dir, &mut reopened, &p.reg, &kinds(), drafts, &mut guards);
    let error = error.expect_err("one of the two is gone");
    assert!(matches!(error.reason, recovery::ReopenFailure::BranchGone));
    assert_eq!(error.dropped, [(gone_branch, data)]);
    assert_eq!(
        draft_of(&reopened, &p.reg, data).unwrap().item.name,
        "Main sketch"
    );
    std::fs::remove_dir_all(&p.dir).unwrap();
}

#[test]
fn an_open_extrude_up_to_a_datum_is_kept_and_reopened() {
    use modeling_module::operation::extrude::{
        Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection,
    };
    assert_kept_and_reopened(ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::new_v4(),
        extent: ExtrudeExtent::UpToDatum(Uuid::new_v4()),
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    }));
}

#[test]
fn an_open_hole_is_kept_and_reopened_on_the_round_edge_it_follows() {
    use modeling_module::operation::hole::Hole;
    use modeling_module::operation::sketch::{PlaneFrame, Point2D, SketchPlane};
    use modeling_module::topo::name::{
        Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
    };
    let reference = |kind, tag| {
        let fingerprint = Fingerprint {
            centroid: [10.0, 5.0, 20.0],
            size: 20.0 * std::f64::consts::PI,
            geometry: GeometryKey::Circle {
                axis: [0.0, 0.0, 1.0],
                radius: 10.0,
            },
        };
        let name = TopoName {
            step: Uuid::new_v4(),
            kind,
            tag,
            parents: vec![],
        };
        Box::new(TopoRef {
            name,
            selector: RefSelector::Single,
            fingerprint,
            adjacency: vec![],
        })
    };
    assert_kept_and_reopened(ModelingOperation::Hole(Hole {
        plane: SketchPlane::Face {
            reference: reference(SubshapeKind::Face, NameTag::CombineTool),
            frame_hint: PlaneFrame::new([10.0, 5.0, 20.0], [1.0, 0.0, 0.0]),
        },
        centers: vec![Point2D::new(0.0, 0.0)],
        concentric: Some(reference(
            SubshapeKind::Edge,
            NameTag::EdgeBetween { index: 0 },
        )),
        ..Hole::new(5.0)
    }));
}
