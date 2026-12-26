mod common;
use common::{minimal_test_module::MinimalTestModule, reload};
use project::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

fn with_attachment(bytes: &[u8], reg: &ModuleRegistry) -> (Project, AttachmentId) {
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let id = cb.add_attachment(bytes.to_vec());
    project.apply_changes(cb, reg).unwrap();
    (project, id)
}

#[test]
fn saved_log_holds_only_the_hash() {
    let reg = registry();
    let bytes = vec![7; 1 << 20];
    let (project, id) = with_attachment(&bytes, &reg);

    assert!(project.to_bytes(&reg).unwrap().len() < 1024);
    let mut reloaded = reload(&project, &reg);
    assert_eq!(reloaded.missing_attachments(), [id].into());

    assert!(matches!(
        reloaded.insert_attachment(id, vec![8; 1 << 20]),
        Err(InsertAttachmentError::HashMismatch)
    ));
    reloaded.insert_attachment(id, bytes).unwrap();
    assert!(reloaded.missing_attachments().is_empty());
    assert!(reloaded.create_view(&reg).unwrap().attachment(id).is_some());
}

#[test]
fn unreferenced_bytes_are_refused() {
    let reg = registry();
    let (mut project, _) = with_attachment(b"a", &reg);

    assert!(matches!(
        project.insert_attachment(AttachmentId::of(b"b"), b"b".to_vec()),
        Err(InsertAttachmentError::Unreferenced)
    ));
}

#[test]
fn attachment_reads_stay_cached_until_the_bytes_arrive() {
    let reg = registry();
    let (project, id) = with_attachment(b"image", &reg);
    let mut reloaded = reload(&project, &reg);
    let before = Arc::new(reloaded.create_view(&reg).unwrap());
    let (tracked, recorder) = TrackedProjectView::new(before.clone());
    assert!(tracked.attachment(id).is_none());
    let validator = recorder.freeze();

    let mut cb = ChangeBuilder::from(&reloaded);
    let _ = before.create_data::<MinimalTestModule>(&mut cb);
    reloaded.apply_changes(cb, &reg).unwrap();
    let unrelated = reloaded.create_view(&reg).unwrap();
    assert!(validator.is_cache_valid(&before, &unrelated));

    reloaded.insert_attachment(id, b"image".to_vec()).unwrap();
    let arrived = reloaded.create_view(&reg).unwrap();
    assert!(!validator.is_cache_valid(&before, &arrived));
}

#[test]
fn merging_a_replica_brings_its_attachments() {
    let reg = registry();
    let project = Project::new();
    let mut remote = project.fork_replica(UserId::new());
    let mut cb = ChangeBuilder::from(&remote);
    let id = cb.add_attachment(b"remote".to_vec());
    remote.apply_changes(cb, &reg).unwrap();

    let mut local = project;
    local.merge_remote(&remote, &reg).unwrap();
    assert!(local.create_view(&reg).unwrap().attachment(id).is_some());
}

#[test]
fn memo_computes_once_per_type() {
    let reg = registry();
    let (project, id) = with_attachment(b"abc", &reg);
    let view = project.create_view(&reg).unwrap();
    let attachment = view.attachment(id).unwrap();
    let runs = AtomicUsize::new(0);

    let len = |bytes: &[u8]| {
        runs.fetch_add(1, Ordering::Relaxed);
        bytes.len()
    };
    assert_eq!(*attachment.memo(len), 3);
    assert_eq!(*attachment.memo(len), 3);
    assert_eq!(*attachment.memo(|bytes| bytes.first().copied()), Some(b'a'));
    assert_eq!(runs.load(Ordering::Relaxed), 1);
}

#[test]
fn a_held_file_is_read_but_neither_saved_nor_shared_until_a_change_adds_it() {
    let reg = registry();
    let (mut project, first) = with_attachment(b"first", &reg);
    let id = project.hold_attachment(b"font".to_vec());
    let listed = |project: &Project| project.attachments().map(|(id, _)| id).collect::<Vec<_>>();

    assert!(project.is_unlogged(id));
    assert!(project.create_view(&reg).unwrap().attachment(id).is_some());
    assert_eq!(listed(&project), [first]);
    assert_eq!(project.attachment_ids(), [first].into());
    let mut other = project.fork_replica(UserId::new());
    other.merge_remote(&project, &reg).unwrap();
    assert_eq!(listed(&other), [first]);

    let mut cb = ChangeBuilder::from(&project);
    assert_eq!(cb.add_attachment(b"font".to_vec()), id);
    project.apply_changes(cb, &reg).unwrap();
    assert!(!project.is_unlogged(id));
    assert_eq!(listed(&project).len(), 2);
    assert_eq!(project.attachment_ids(), [first, id].into());
}

#[test]
fn a_file_of_the_log_stays_one_when_held_again() {
    let reg = registry();
    let (mut project, id) = with_attachment(b"font", &reg);
    assert_eq!(project.hold_attachment(b"font".to_vec()), id);
    assert!(!project.is_unlogged(id));

    // Held again before storage gave its bytes back.
    let mut reloaded = reload(&project, &reg);
    assert_eq!(reloaded.hold_attachment(b"font".to_vec()), id);
    assert!(!reloaded.is_unlogged(id) && reloaded.missing_attachments().is_empty());
}
