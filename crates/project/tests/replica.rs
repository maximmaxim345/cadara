mod common;
use common::minimal_test_module::MinimalTestModule;

use project::*;
use std::sync::Arc;

#[test]
fn a_replica_drops_the_data_deleted_since_the_view_sent_last() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let kept = view.create_data::<MinimalTestModule>(&mut cb);
    let deleted = view.create_data::<MinimalTestModule>(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let sent = project.create_view(&reg).unwrap();
    let send = |changes: ViewChanges| ViewChanges::from_bytes(&changes.to_bytes(), &reg).unwrap();
    let replica = send(sent.changes_since(None)).apply(None, &reg);

    let mut cb = ChangeBuilder::from(&project);
    sent.open_data_by_id::<MinimalTestModule>(deleted)
        .unwrap()
        .delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let replica = send(view.changes_since(Some(&sent))).apply(Some(replica), &reg);

    assert!(replica.open_data_by_id::<MinimalTestModule>(kept).is_some());
    assert!(replica
        .open_data_by_id::<MinimalTestModule>(deleted)
        .is_none());
}

#[test]
fn a_replica_keeps_the_attachment_it_holds_in_place_of_a_sent_copy() {
    let reg = ModuleRegistry::new();
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let id = cb.add_attachment(b"file".to_vec());
    project.apply_changes(cb, &reg).unwrap();
    let sent = project.create_view(&reg).unwrap().changes_since(None);
    let mut changes = ViewChanges::from_bytes(&sent.to_bytes(), &reg).unwrap();
    let held = Arc::new(Attachment::new(b"file".to_vec()));

    assert!(!changes.share_attachment(&Arc::new(Attachment::new(b"other".to_vec()))));
    assert!(changes.share_attachment(&held));

    let replica = changes.apply(None, &reg);
    assert!(Arc::ptr_eq(replica.attachment(id).unwrap(), &held));
}

#[test]
fn what_was_read_from_an_attachment_crosses_to_a_replica_with_it() {
    let reg = ModuleRegistry::new();
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let ids = [&b"first"[..], b"second", b"third"].map(|file| cb.add_attachment(file.to_vec()));
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    view.attachment(ids[1]).unwrap().keep_read(b"read".to_vec());

    let sent = view.changes_since(None).to_bytes();
    let replica = ViewChanges::from_bytes(&sent, &reg)
        .unwrap()
        .apply(None, &reg);

    let read = |id| {
        let kept = replica.attachment(id).unwrap().kept_read();
        kept.map(|read| read.to_vec())
    };
    assert_eq!(ids.map(read), [None, Some(b"read".to_vec()), None]);
    for (id, file) in ids.into_iter().zip([&b"first"[..], b"second", b"third"]) {
        assert_eq!(&***replica.attachment(id).unwrap(), file);
    }
}
