//! Which files a project was given, so they may leave the device with it.

mod common;

use common::{minimal_test_module::MinimalTestModule, reload};
use project::*;
use std::collections::BTreeSet;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

fn add(project: &mut Project, reg: &ModuleRegistry, bytes: &[u8]) -> AttachmentId {
    let mut cb = ChangeBuilder::from(&*project);
    let id = cb.add_attachment(bytes.to_vec());
    project.apply_changes(cb, reg).unwrap();
    id
}

/// A project of its user who added one file, and one of somebody else in it whose bytes never came.
fn with_a_named_file(reg: &ModuleRegistry) -> (Project, [AttachmentId; 2]) {
    let mut project = Project::new();
    project.set_user(UserId::new(), None);
    let own = add(&mut project, reg, b"own");
    let mut other = project.fork_replica(UserId::new());
    let named = add(&mut other, reg, b"named");
    project.receive(&other.missing_in(&project), reg);
    assert!(project.attachment_ids().contains(&named));
    (project, [own, named])
}

/// `project` as after a restart, before its list is read.
fn reopened(project: &Project, reg: &ModuleRegistry) -> Project {
    let mut again = reload(project, reg);
    again.set_user(project.user(), None);
    again
}

#[test]
fn a_project_is_given_what_its_user_adds_and_never_what_others_name() {
    let reg = registry();
    let (mut project, [own, named]) = with_a_named_file(&reg);
    assert_eq!(project.given(), &BTreeSet::from([own]));

    // Its bytes are here for another project. The user sees the file, and it stays theirs.
    project.insert_attachment(named, b"named".to_vec()).unwrap();
    assert!(project.attachment(named).is_some());
    assert!(!project.is_given(named));

    for copy in [project.editable_copy(), project.fork_replica(UserId::new())] {
        assert_eq!(copy.given(), &BTreeSet::from([own]));
    }
    add(&mut project, &reg, b"named");
    assert_eq!(project.given(), &BTreeSet::from([own, named]));
}

/// A font the user picks may be one somebody named before.
#[test]
fn a_held_file_others_named_is_added_with_the_change_that_uses_it() {
    let reg = registry();
    let (mut project, [own, named]) = with_a_named_file(&reg);
    assert_eq!(project.hold_attachment(b"named".to_vec()), named);
    assert!(project.is_unlogged(named) && !project.is_given(named));
    add(&mut project, &reg, b"named");
    assert!(!project.is_unlogged(named) && project.is_given(named));

    // A peer sends one the user holds, and the change that names it is still on its way.
    let font = project.hold_attachment(b"font".to_vec());
    project.note_given([font]);
    assert!(project.is_unlogged(font));
    assert_eq!(project.hold_attachment(b"own".to_vec()), own);
    assert!(!project.is_unlogged(own));
}

#[test]
fn the_list_comes_back_after_a_restart() {
    let reg = registry();
    let (mut project, [own, named]) = with_a_named_file(&reg);
    let list = project.given_files().unwrap();
    let mut again = reopened(&project, &reg);
    assert!(again.given_files().is_none(), "it is not read yet");
    let read = GivenFiles::from_bytes(&list.to_bytes().unwrap()).unwrap();
    assert_eq!(read, list);
    again.read_given(&read).unwrap();
    assert_eq!(again.given(), &BTreeSet::from([own]));
    assert_eq!(again.given_files(), Some(list.clone()));

    // An older list takes nothing away.
    project.note_given([named]);
    project.read_given(&list).unwrap();
    assert_eq!(project.given().len(), 2);
}

#[test]
fn a_list_of_another_project_or_a_newer_app_is_not_taken() {
    let reg = registry();
    let (project, _) = with_a_named_file(&reg);
    let mut other = reload(&Project::new(), &reg);
    let list = project.given_files().unwrap();
    assert!(matches!(
        other.read_given(&list),
        Err(ReadBesideError::OtherProject)
    ));
    assert!(other.given().is_empty() && other.given_files().is_none());

    let newer = br#"{"version":2,"anything":7}"#;
    let error = GivenFiles::from_bytes(newer).unwrap_err();
    assert!(matches!(error, ReadBesideError::Newer));
    for damaged in ["", "{\"version\":1,\"pro", "[]"] {
        let error = GivenFiles::from_bytes(damaged.as_bytes()).unwrap_err();
        assert!(matches!(error, ReadBesideError::Body(_)), "{damaged}");
    }
}

/// A project from before the list.
#[test]
fn without_a_list_the_log_says_which_files_the_user_added() {
    let reg = registry();
    let (project, [own, _]) = with_a_named_file(&reg);
    let mut again = reopened(&project, &reg);
    again.find_given();
    assert_eq!(again.given(), &BTreeSet::from([own]));
    assert!(again.given_files().is_some());

    // Nobody else wrote to it, under an app that knew no users yet either.
    let mut alone = Project::new();
    let first = add(&mut alone, &reg, b"first");
    alone.set_user(UserId::new(), None);
    let second = add(&mut alone, &reg, b"second");
    let mut again = reopened(&alone, &reg);
    again.find_given();
    assert_eq!(again.given(), &BTreeSet::from([first, second]));
}

/// The first start can't store who the user is yet, so whose entries these are is not known.
#[test]
fn without_a_user_no_list_is_made() {
    let reg = registry();
    let (project, _) = with_a_named_file(&reg);
    let mut again = reload(&project, &reg);
    again.hold_user_state(true);
    again.find_given();
    assert!(again.given_files().is_none());
}

#[test]
fn an_imported_project_was_given_what_its_archive_held() {
    let reg = registry();
    let (project, [own, named]) = with_a_named_file(&reg);
    let stray = AttachmentId::of(b"not of this project");
    for held in [vec![own, stray], vec![named], vec![]] {
        let mut imported = reload(&project, &reg);
        imported.take_given(held.clone());
        let expected = held.into_iter().filter(|id| *id != stray).collect();
        assert_eq!(imported.given(), &expected);
        assert!(imported.given_files().is_some());
    }
}
