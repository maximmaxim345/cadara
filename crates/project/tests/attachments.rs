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
fn the_deflated_bytes_are_kept_until_they_are_taken() {
    let attachment = project::Attachment::new(b"abcabcabc".to_vec());
    let deflated = project::format::deflate(b"abcabcabc");
    assert_eq!(attachment.take_deflated(), deflated);
    attachment.keep_deflated(b"kept".to_vec());
    assert_eq!(attachment.take_deflated(), b"kept");
    assert_eq!(attachment.take_deflated(), deflated);
}

/// `len` bytes no compression shortens, like those of a photo.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 88_172_645_463_325_252_u64;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state.to_le_bytes()[4]
    };
    (0..len).map(next).collect()
}

#[test]
fn a_file_that_does_not_shrink_is_stored_as_it_is() {
    let photo = noise(1_000_000);
    let stored = project::format::deflate(&photo);
    assert_eq!(stored[2] >> 1 & 3, 0, "the first block is a stored one");
    assert!((1_000_000..1_001_000).contains(&stored.len()));
    assert_eq!(project::format::inflate(&stored).unwrap(), photo);

    let mut read = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(&stored[..]), &mut read)
        .expect("the decoder every version reads files with takes it");
    assert_eq!(read, photo);
}

#[test]
fn a_file_that_shrinks_in_one_place_is_deflated() {
    let text = b"#10=CARTESIAN_POINT('',(0.,0.,0.));\n".repeat(20_000);
    for file in [
        [noise(300_000), text.clone()].concat(),
        [text.clone(), noise(300_000)].concat(),
        [noise(300_000), text, noise(300_000)].concat(),
    ] {
        let stored = project::format::deflate(&file);
        assert!(stored.len() < 650_000, "{}", stored.len());
        assert_eq!(project::format::inflate(&stored).unwrap(), file);
    }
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
    assert_eq!(attachment.memoized::<usize>().as_deref(), Some(&3));
    assert_eq!(attachment.memoized::<Option<u8>>(), None);
    assert_eq!(*attachment.memo(|bytes| bytes.first().copied()), Some(b'a'));
    assert_eq!(runs.load(Ordering::Relaxed), 1);
}

#[test]
fn threads_asking_for_a_memo_at_once_wait_for_one_to_compute_it() {
    let attachment = Attachment::new(b"abc".to_vec());
    let computed = AtomicUsize::new(0);
    let length = || {
        *attachment.memo(|bytes| {
            computed.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(50));
            bytes.len()
        })
    };
    std::thread::scope(|threads| {
        let asked = [(); 4].map(|()| threads.spawn(length));
        assert_eq!(asked.map(|thread| thread.join().unwrap()), [3; 4]);
    });
    assert_eq!(computed.into_inner(), 1);
}

#[test]
fn a_shared_attachment_keeps_what_was_computed_from_it() {
    let reg = registry();
    let read = Arc::new(Attachment::new(b"file".to_vec()));
    let length = read.memo(<[u8]>::len);
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let id = cb.add_shared_attachment(Arc::clone(&read));
    assert_eq!(id, AttachmentId::of(b"file"));
    project.apply_changes(cb, &reg).unwrap();

    let view = project.create_view(&reg).unwrap();
    let held = view.attachment(id).unwrap();
    assert!(Arc::ptr_eq(held, &read));
    let kept = held.memo::<usize>(|_| panic!("the length is known"));
    assert!(Arc::ptr_eq(&kept, &length));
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
    reloaded.take_given([id]);
    assert_eq!(reloaded.hold_attachment(b"font".to_vec()), id);
    assert!(!reloaded.is_unlogged(id) && reloaded.missing_attachments().is_empty());
}

#[test]
fn a_stale_memo_is_computed_again() {
    let file = Attachment::new(vec![1, 2, 3]);
    file.forget_memo(|_: &usize| panic!("nothing is kept yet"));
    assert_eq!(*file.memo(|bytes| bytes.len()), 3);
    file.forget_memo(|kept: &usize| *kept != 3);
    assert_eq!(*file.memo(|_| 4_usize), 3);
    file.forget_memo(|kept: &usize| *kept == 3);
    assert!(file.memoized::<usize>().is_none());
    assert_eq!(*file.memo(|_| 4_usize), 4);
}

/// A fork for an assistant goes on from a replay made with every file and still shows only those
/// it was given, on every branch and in the views its caches compare.
#[test]
fn a_fork_with_files_going_on_from_the_kept_replay_hides_the_others() {
    let reg = registry();
    let (mut project, shown) = with_attachment(b"shown", &reg);
    let mut cb = ChangeBuilder::from(&project);
    let hidden = cb.add_attachment(b"hidden".to_vec());
    project.apply_changes(cb, &reg).unwrap();
    let held = project.hold_attachment(b"held".to_vec());
    let branch = BranchId::new();
    project.create_branch(branch, "Other", &reg).unwrap();
    for branch in [branch, BranchId::main()] {
        project.switch_branch(branch);
        let all = Arc::new(project.create_view(&reg).unwrap());
        assert!([shown, hidden, held]
            .iter()
            .all(|id| all.attachment(*id).is_some()));
        for user in [project.user(), UserId::new()] {
            let mut fork = project.fork_with_files(user, &[shown, held].into());
            for branch in [branch, BranchId::main()] {
                fork.switch_branch(branch);
                let view = fork.create_view(&reg).unwrap();
                let seen: Vec<_> = view.attachments().map(|(id, _)| id).collect();
                assert_eq!(seen, [shown]);
                assert!(view.attachment(hidden).is_none() && view.attachment(held).is_none());
                assert!(fork.attachment(hidden).is_none() && fork.attachment(held).is_none());

                // What was computed with the file does not hold for the fork.
                let (tracked, recorder) = TrackedProjectView::new(all.clone());
                assert!(tracked.attachment(hidden).is_some());
                assert!(!recorder.freeze().is_cache_valid(&all, &view));
            }
            assert_eq!(fork.whole_replays(), 0, "the fork went on");
            assert_eq!(fork.missing_attachments(), [hidden].into());
        }
    }
    assert!(project.attachment(hidden).is_some() && project.is_unlogged(held));
}
