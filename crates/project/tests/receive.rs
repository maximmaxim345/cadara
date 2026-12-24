//! What a peer does with an entry that can't join its log yet
//! (`docs/specs/history-semantics.md` section 3).

#[path = "common/minimal_test_module.rs"]
mod minimal_test_module;

use minimal_test_module::MinimalTestModule;
use project::{
    Change, ChangeBuilder, DataId, LogEntry, LogPayload, ModuleId, ModuleRegistry, Project,
    SessionId, UserId,
};
use wasm_bindgen_test::wasm_bindgen_test;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

/// A host's project with one document at 5.
fn host(reg: &ModuleRegistry) -> (Project, DataId) {
    let mut host = Project::new();
    host.set_user(UserId::new(), None);
    let view = host.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&host);
    let data = *view
        .create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap())
        .primary_data::<MinimalTestModule>();
    host.apply_changes(cb, reg).unwrap();
    edit(&mut host, reg, data, 5);
    (host, data)
}

fn edit(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(num, &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

fn num(project: &Project, reg: &ModuleRegistry, data: DataId) -> i32 {
    let view = project.create_view(reg).unwrap();
    let d = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    d.persistent.num
}

/// Data of a module this build does not have can't show, so the entry creating it never joins
/// the log, and the project still opens.
#[wasm_bindgen_test(unsupported = test)]
fn an_entry_of_a_module_this_build_lacks_waits() {
    let reg = registry();
    let (mut host, data) = host(&reg);
    let head = *host.heads().last().unwrap();
    let stranger = LogEntry::new(
        project::LogKey {
            lamport: head.lamport + 1,
            session: SessionId::new(),
        },
        0,
        None,
        Some(vec![head]),
        LogPayload::Changes(vec![Change::CreateData {
            id: DataId::from_uuid(uuid::Uuid::from_u128(78)),
            module: ModuleId::from_uuid(uuid::Uuid::from_u128(77)),
            owner: None,
        }]),
    );
    let delivery = host.receive(std::slice::from_ref(&stranger), &reg);
    assert_eq!((delivery.exposed, delivery.refused), (0, 0));
    assert_eq!(
        host.waiting().map(LogEntry::key).collect::<Vec<_>>(),
        [stranger.key()]
    );
    assert_eq!(num(&host, &reg, data), 5, "the project still shows");
    edit(&mut host, &reg, data, 6);
    assert_eq!(num(&host, &reg, data), 6);
}
