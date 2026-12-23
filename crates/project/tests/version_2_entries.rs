//! Entries of the kinds format version 2 added, written by hand: a copy of a document, a choice
//! and data with a fixed id. How they apply and save is part of the format, whatever writes them.

use module::{DataSection, Module};
use project::{
    BranchId, Change, ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, ProjectView,
    RemapReferences, UserId, ViewChanges, ViewReport,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::Cell;
use std::collections::HashMap;
use uuid::{uuid, Uuid};
use wasm_bindgen_test::wasm_bindgen_test;

thread_local! {
    /// The transactions applied to any [`Linked`] so far.
    static APPLIED: Cell<usize> = const { Cell::new(0) };
}

/// A number and links to other data.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Linked {
    num: i32,
    links: Vec<DataId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum LinkedArgs {
    Set(i32),
    Link(DataId),
}

impl DataSection for Linked {
    type Args = LinkedArgs;

    fn apply(&mut self, args: Self::Args) {
        APPLIED.with(|n| n.set(n.get() + 1));
        match args {
            LinkedArgs::Set(num) => self.num = num,
            LinkedArgs::Link(id) => self.links.push(id),
        }
    }

    fn undo_history_name(_args: &Self::Args) -> String {
        "Edit".into()
    }
}

macro_rules! linked_module {
    ($name:ident, $uuid:expr) => {
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        struct $name;

        impl Module for $name {
            type PersistentData = Linked;
            type PersistentUserData = Linked;
            type SessionData = Linked;
            type SharedData = Linked;

            fn name() -> String {
                stringify!($name).into()
            }

            fn uuid() -> Uuid {
                $uuid
            }

            fn version() -> u32 {
                1
            }
        }
    };
}

linked_module!(Part, uuid!("9d0f4c59-7e6f-4c0e-8f0a-3c1a5be6a101"));
linked_module!(Unregistered, uuid!("9d0f4c59-7e6f-4c0e-8f0a-3c1a5be6a102"));

impl RemapReferences for Part {
    fn remap(data: &mut Linked, map: &HashMap<DataId, DataId>) {
        for link in &mut data.links {
            *link = map.get(link).copied().unwrap_or(*link);
        }
    }
}

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<Part>();
    reg
}

fn apply(project: &mut Project, reg: &ModuleRegistry, changes: Vec<Change>) {
    let mut cb = ChangeBuilder::from(&*project);
    for change in changes {
        cb.push(change);
    }
    project.apply_changes(cb, reg).unwrap();
}

fn set(id: DataId, num: i32) -> Change {
    Change::new_transaction::<Part>(id, LinkedArgs::Set(num))
}

/// A project with one document, whose data holds `5` and a link to itself.
fn with_part(reg: &ModuleRegistry) -> (Project, DocumentId, DataId) {
    let mut project = Project::new();
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let mut part = view.create_document::<Part>(&mut cb, "/Part".try_into().unwrap());
    let (document, data) = (part.id, *part.primary_data::<Part>());
    project.apply_changes(cb, reg).unwrap();
    let link = Change::new_transaction::<Part>(data, LinkedArgs::Link(data));
    apply(&mut project, reg, vec![set(data, 5), link]);
    (project, document, data)
}

/// Writes a copy of `source`, whose only data is `data`, and gives the copy and its data.
fn copy(
    project: &mut Project,
    reg: &ModuleRegistry,
    (source, data): (DocumentId, DataId),
) -> (DocumentId, DataId) {
    let (document, copied) = (
        DocumentId::from_uuid(Uuid::new_v4()),
        DataId::from_uuid(Uuid::new_v4()),
    );
    let change = Change::DuplicateDocument {
        source,
        branch: project.current_branch(),
        taken: project.heads(),
        document,
        path: "/Copy".try_into().unwrap(),
        data: vec![(data, copied)],
    };
    apply(project, reg, vec![change]);
    (document, copied)
}

fn linked(view: &ProjectView, id: DataId) -> Linked {
    let data = view.open_data_by_id::<Part>(id).unwrap();
    data.persistent.clone()
}

/// The view of every entry as a project opened from the file shows it.
fn reopened(project: &Project, reg: &ModuleRegistry) -> Project {
    Project::from_bytes(&project.to_bytes(reg).unwrap(), reg).unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_holds_the_document_as_it_was_and_points_to_its_own_data() {
    let mut reg = registry();
    reg.register_remap::<Part>();
    let (mut project, document, data) = with_part(&reg);
    let (copied, copied_data) = copy(&mut project, &reg, (document, data));
    apply(&mut project, &reg, vec![set(data, 6)]);
    let view = reopened(&project, &reg).create_view(&reg).unwrap();
    assert_eq!(linked(&view, data).num, 6);
    let expected = Linked {
        num: 5,
        links: vec![copied_data],
    };
    assert_eq!(linked(&view, copied_data), expected);
    let copied = view.open_document(copied).unwrap();
    assert_eq!(copied.primary(), copied_data);
    assert_eq!(copied.path().unwrap().as_str(), "/Copy");
}

/// Each copy takes the project as it was with every copy before it, so replaying the source of
/// each one anew doubles the work per copy.
#[wasm_bindgen_test(unsupported = test)]
fn opening_a_project_replays_the_source_of_each_copy_once() {
    let reg = registry();
    for of_the_copy in [false, true] {
        let (mut project, document, data) = with_part(&reg);
        let mut source = (document, data);
        for _ in 0..12 {
            let made = copy(&mut project, &reg, source);
            if of_the_copy {
                source = made;
            }
        }
        let opened = reopened(&project, &reg);
        let before = APPLIED.with(Cell::get);
        let view = opened.create_view(&reg).unwrap();
        assert_eq!(view.documents().count(), 13);
        // Two transactions for the view and for the source of each of the 12 copies.
        assert_eq!(APPLIED.with(Cell::get) - before, 26);
    }
}

/// `create_view` starts from what earlier views replayed, which a hook registered since then
/// changes. After 40 more edits it starts from a snapshot, before them from the last replay.
#[wasm_bindgen_test(unsupported = test)]
fn a_hook_registered_later_applies_to_what_earlier_views_replayed() {
    for edits in [0, 40] {
        let mut reg = registry();
        let (mut project, document, data) = with_part(&reg);
        let (_, copied) = copy(&mut project, &reg, (document, data));
        for n in 0..edits {
            apply(&mut project, &reg, vec![set(data, n)]);
        }
        let view = project.create_view(&reg).unwrap();
        assert_eq!(linked(&view, copied).links, [data], "no hook, no remap");
        reg.register_remap::<Part>();
        let of_heads = project
            .view_at_history(&reg, BranchId::main(), &project.heads(), project.user())
            .unwrap();
        assert_eq!(linked(&of_heads, copied).links, [copied]);
        let view = project.create_view(&reg).unwrap();
        assert_eq!(linked(&view, copied).links, [copied], "{edits} edits later");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_choice_applies_its_value_and_keeps_a_field_named_null() {
    let reg = registry();
    let (mut project, _, data) = with_part(&reg);
    let settles = project.heads();
    for target in [Value::Null, Value::from("num")] {
        let choice =
            Change::new_choice::<Part>(data, target.clone(), settles.clone(), LinkedArgs::Set(9));
        apply(&mut project, &reg, vec![set(data, 7), choice]);
        let opened = reopened(&project, &reg);
        let view = opened.create_view(&reg).unwrap();
        assert_eq!(linked(&view, data).num, 9);
        let project::LogPayload::Changes(changes) = opened.log().last().unwrap().payload() else {
            panic!("the choice");
        };
        assert!(
            matches!(&changes[1], Change::Resolve { target: Some(t), settles: s, .. } if *t == target && *s == settles),
            "{:?}",
            changes[1]
        );
    }
}

/// A choice of a kind this version does not know can leave out the field and its value.
#[wasm_bindgen_test(unsupported = test)]
fn a_choice_without_a_field_stays_without_one() {
    let reg = registry();
    let (mut project, ..) = with_part(&reg);
    let choice = Change::Resolve {
        kind: "a later kind".into(),
        id: None,
        target: None,
        settles: Vec::new(),
        args: None,
    };
    apply(&mut project, &reg, vec![choice]);
    let opened = reopened(&project, &reg);
    let project::LogPayload::Changes(changes) = opened.log().last().unwrap().payload() else {
        panic!("the choice");
    };
    assert!(matches!(&changes[0], Change::Resolve { target: None, .. }));
    let view = opened.create_view(&reg).unwrap();
    assert!(matches!(view.reports(), [ViewReport::UnknownKind { .. }]));
}

/// A project never takes a change of a module it could not save again.
#[wasm_bindgen_test(unsupported = test)]
fn a_change_of_an_unregistered_module_is_refused_before_anything_is_written() {
    let reg = registry();
    let (project, _, data) = with_part(&reg);
    let module = project::ModuleId::from_module::<Unregistered>();
    let ensure = Change::EnsureData {
        id: DataId::from_uuid(Uuid::new_v4()),
        module,
        owner: None,
        purpose: "test".into(),
    };
    let create = Change::CreateData {
        id: DataId::from_uuid(Uuid::new_v4()),
        module,
        owner: None,
    };
    let args = LinkedArgs::Set(1);
    let choice = Change::new_choice::<Unregistered>(data, Value::Null, Vec::new(), args.clone());
    let edit = Change::new_transaction::<Unregistered>(data, args.clone());
    let user = Change::new_user_transaction::<Unregistered>(data, args);
    for change in [ensure, create, choice, edit, user] {
        let mut project = reopened(&project, &reg);
        let before = project.log_len();
        let mut cb = ChangeBuilder::from(&project);
        cb.push(change.clone());
        assert!(
            matches!(
                project.apply_changes(cb, &reg),
                Err(project::ApplyError::UnknownModule(m)) if m == module
            ),
            "{change:?}"
        );
        assert_eq!(project.log_len(), before, "nor does it start a session");
        project.to_bytes(&reg).unwrap();
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_replica_gets_the_purpose_of_fixed_data_and_the_reports_of_the_replay() {
    let reg = registry();
    let (mut project, _, data) = with_part(&reg);
    let send = |changes: ViewChanges| ViewChanges::from_bytes(&changes.to_bytes(), &reg).unwrap();
    let plain = project.create_view(&reg).unwrap();
    let replica = send(plain.changes_since(None)).apply(None, &reg);

    let list = project.fixed_id(None, project::fixed::BRANCH_LIST);
    let ensure = |id| Change::EnsureData {
        id,
        module: project::fixed::BRANCHES_MODULE,
        owner: None,
        purpose: project::fixed::BRANCH_LIST.into(),
    };
    apply(&mut project, &reg, vec![ensure(list), ensure(data)]);
    let view = project.create_view(&reg).unwrap();
    assert_eq!(view.reports().len(), 1, "the second names other data");
    let replica = send(view.changes_since(Some(&plain))).apply(Some(replica), &reg);
    assert_eq!(replica.purpose_of(list), Some(project::fixed::BRANCH_LIST));
    assert_eq!(replica.reports(), view.reports());

    // Undo takes both back, and an unchanged view sends neither again.
    let same = send(view.changes_since(Some(&view))).apply(Some(replica), &reg);
    assert_eq!(same.reports(), view.reports());
    project.undo();
    let undone = project.create_view(&reg).unwrap();
    let replica = send(undone.changes_since(Some(&view))).apply(Some(same), &reg);
    assert_eq!(replica.purpose_of(list), None);
    assert!(replica.reports().is_empty());
}

fn recorded(project: &Project) -> (Uuid, Option<String>, UserId) {
    let start = project.log().iter().rev().find_map(|e| match e.payload() {
        project::LogPayload::NewSession {
            root, name, user, ..
        } => Some((root.unwrap_or_default(), name.clone(), *user)),
        _ => None,
    });
    start.unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_new_project_copied_from_an_empty_guest_has_its_own_root() {
    let reg = registry();
    let (id, host_root) = (Uuid::new_v4(), Uuid::new_v4());
    let guest = Project::for_guest(id, host_root, UserId::new());
    assert_eq!(guest.as_project(id).root(), host_root, "the same project");
    let copy = guest.as_new_project();
    let mut at_once = copy.fork_replica(copy.user());
    let mut later = reopened(&copy, &reg);
    assert_eq!(at_once.root(), later.root());
    at_once.start_session();
    later.start_session();
    assert_eq!(recorded(&at_once).0, project::ProjectSource::uuid(&copy));
    assert_eq!(recorded(&at_once).0, recorded(&later).0);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_replica_for_another_user_does_not_record_the_name_of_this_one() {
    let (robin, sam) = (UserId::new(), UserId::new());
    let mut project = Project::new();
    project.set_user(robin, Some("Robin".into()));
    for (user, name) in [(robin, Some("Robin".to_string())), (sam, None)] {
        let mut replica = project.fork_replica(user);
        replica.start_session();
        let (_, recorded_name, recorded_user) = recorded(&replica);
        assert_eq!((recorded_user, recorded_name), (user, name));
    }
}
