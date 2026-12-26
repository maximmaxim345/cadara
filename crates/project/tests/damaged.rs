//! A file whose log holds an entry naming one with no lower key does not load, since a replay
//! following such names may never end (`docs/specs/saved-format.md` section 14.11).

#[path = "common/minimal_test_module.rs"]
mod minimal_test_module;

use minimal_test_module::MinimalTestModule;
use project::{
    BranchId, Change, ChangeBuilder, DocumentId, FromBytesError, LogEntry, LogKey, LogPayload,
    ModuleRegistry, Project, SessionId, UserId,
};
use wasm_bindgen_test::wasm_bindgen_test;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

/// A project with one document, and the last key of its log.
fn project_with_document(reg: &ModuleRegistry) -> (Project, DocumentId, LogKey) {
    let mut project = Project::new();
    project.set_user(UserId::new(), None);
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let document = *view.create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap());
    project.apply_changes(cb, reg).unwrap();
    let last = project.log().last().unwrap().key();
    (project, document, last)
}

const fn above(key: LogKey, clocks: u64) -> LogKey {
    LogKey {
        lamport: key.lamport + clocks,
        session: key.session,
    }
}

fn write(project: &mut Project, key: LogKey, seen: Vec<LogKey>, payload: LogPayload) {
    project.write_unchecked(LogEntry::new(key, 0, None, Some(seen), payload));
}

fn load(project: &Project, reg: &ModuleRegistry) -> Result<Project, FromBytesError> {
    Project::from_bytes(&project.to_bytes(reg).unwrap(), reg)
}

/// The entry at `key` of the file of `project` keeps it from loading.
fn assert_damaged(project: &Project, reg: &ModuleRegistry, key: LogKey) {
    let error = load(project, reg).expect_err("the file does not load");
    assert!(
        matches!(error, FromBytesError::NamesAhead(named) if named == key),
        "{error:?}"
    );
    assert!(error.to_string().starts_with("The project file is damaged"));
}

fn merge(taken: LogKey) -> LogPayload {
    LogPayload::MergeBranch {
        from: BranchId::new(),
        into: BranchId::main(),
        taken: Some(vec![taken]),
    }
}

fn copy(source: DocumentId, taken: LogKey) -> Vec<Change> {
    vec![Change::DuplicateDocument {
        source,
        branch: BranchId::main(),
        taken: vec![taken],
        document: serde_json::from_value(uuid::Uuid::new_v4().to_string().into()).unwrap(),
        path: "/copy".try_into().unwrap(),
        data: Vec::new(),
    }]
}

#[wasm_bindgen_test(unsupported = test)]
fn an_entry_that_saw_itself_or_a_later_one_damages_the_file() {
    let reg = registry();
    let (project, _, last) = project_with_document(&reg);
    let (first, second) = (above(last, 1), above(last, 2));
    let twin = LogKey {
        lamport: first.lamport,
        session: SessionId::from_uuid(uuid::Uuid::max()),
    };
    for ahead in [first, twin, second] {
        let mut project = project.fork_replica(project.user());
        write(&mut project, first, vec![last, ahead], LogPayload::Undo);
        write(&mut project, second, vec![first], LogPayload::Redo);
        assert_damaged(&project, &reg, first);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_merge_that_took_itself_or_a_later_entry_damages_the_file() {
    let reg = registry();
    let (project, _, last) = project_with_document(&reg);
    let (first, second) = (above(last, 1), above(last, 2));
    for ahead in [first, second] {
        let mut project = project.fork_replica(project.user());
        write(&mut project, first, vec![last], merge(ahead));
        write(&mut project, second, vec![first], LogPayload::Undo);
        assert_damaged(&project, &reg, first);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_that_took_itself_or_a_later_entry_damages_the_file() {
    let reg = registry();
    let (project, document, last) = project_with_document(&reg);
    let (first, second) = (above(last, 1), above(last, 2));
    for ahead in [first, second] {
        for payload in [LogPayload::Changes, LogPayload::UserState] {
            let mut project = project.fork_replica(project.user());
            write(
                &mut project,
                first,
                vec![last],
                payload(copy(document, ahead)),
            );
            write(&mut project, second, vec![first], LogPayload::Undo);
            assert_damaged(&project, &reg, first);
        }
    }
}

/// The same entries naming only lower ones load, also where the file holds them out of order.
#[wasm_bindgen_test(unsupported = test)]
fn entries_naming_only_lower_ones_load() {
    let reg = registry();
    let (mut project, document, last) = project_with_document(&reg);
    let [merged, copied, undone] = [1, 2, 3].map(|clocks| above(last, clocks));
    write(&mut project, undone, vec![copied], LogPayload::Undo);
    let copy = LogPayload::Changes(copy(document, last));
    write(&mut project, copied, vec![merged], copy);
    write(&mut project, merged, vec![last], merge(last));
    let loaded = load(&project, &reg).unwrap();
    assert_eq!(loaded.log_len(), project.log_len());
    loaded.create_view(&reg).unwrap();
}
