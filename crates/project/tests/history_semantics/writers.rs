//! The entries the writers of the real crate store: a session start, edits, an import into a new
//! branch and back, undo and redo. Each carries what spec section 2 says, and a second project receiving them
//! shows what the writer shows on every branch, for every viewer.

use crate::prototype::mirror::{registry, shown_by_real, FieldArgs, Modeling, TValue};
use project::{
    BranchId, ChangeBuilder, DataId, LogEntry, LogKey, LogPayload, ModuleRegistry, Project, UserId,
};
use std::collections::{BTreeSet, HashMap};
use wasm_bindgen_test::wasm_bindgen_test;

fn set(project: &mut Project, reg: &ModuleRegistry, data: DataId, depth: i64) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<Modeling>(data)
        .unwrap()
        .apply_persistent(
            FieldArgs::Set {
                field: "depth".into(),
                value: TValue::Num(depth),
            },
            &mut cb,
        );
    project.apply_changes(cb, reg).unwrap();
}

fn depth(project: &Project, reg: &ModuleRegistry, data: DataId) -> Option<TValue> {
    let view = project.create_view(reg).unwrap();
    let part = view.open_data_by_id::<Modeling>(data).unwrap();
    part.persistent.fields.get("depth").cloned()
}

/// The entries written since the log held `from`.
fn written(project: &Project, from: usize) -> &[LogEntry] {
    &project.log()[from..]
}

/// Every entry's `seen` is sorted and names its session's previous entry, its clock is one above
/// the highest its `seen` names, and for an entry `project` wrote it reaches exactly the entries exposed before it.
fn assert_seen_is_the_writers_history(project: &Project) {
    let mut seen_of: HashMap<LogKey, Vec<LogKey>> = HashMap::new();
    let mut before: BTreeSet<LogKey> = BTreeSet::new();
    let mut last_of = HashMap::new();
    let mut own = BTreeSet::new();
    for entry in project.log() {
        if matches!(entry.payload(), LogPayload::NewSession { user, .. } if *user == project.user())
        {
            own.insert(entry.key().session);
        }
        let seen = entry
            .seen()
            .map(<[LogKey]>::to_vec)
            .expect("a writer of version 2 writes `seen`");
        assert!(seen.windows(2).all(|p| p[0] < p[1]), "{seen:?} is sorted");
        assert_eq!(
            entry.key().lamport,
            seen.last().map_or(0, |k| k.lamport + 1),
            "{:?} is one above what it names",
            entry.key()
        );
        if let Some(previous) = last_of.get(&entry.key().session) {
            assert!(
                seen.contains(previous),
                "{:?} names its previous entry",
                entry.key()
            );
        }
        let mut reached = BTreeSet::new();
        let mut stack = seen.clone();
        while let Some(key) = stack.pop() {
            if reached.insert(key) {
                stack.extend(seen_of[&key].iter().copied());
            }
        }
        if own.contains(&entry.key().session) {
            assert_eq!(
                reached,
                before,
                "{:?} reaches its writer's history",
                entry.key()
            );
        }
        seen_of.insert(entry.key(), seen);
        before.insert(entry.key());
        last_of.insert(entry.key().session, entry.key());
    }
}

/// `b` receives everything `a` holds and shows on `branches` what `a` shows, for both viewers.
fn assert_received_alike(
    a: &Project,
    b: &mut Project,
    reg: &ModuleRegistry,
    branches: &[BranchId],
) {
    let held: BTreeSet<LogKey> = b.log().iter().map(LogEntry::key).collect();
    let mut missing: Vec<&LogEntry> = a.log().iter().collect();
    missing.retain(|e| !held.contains(&e.key()));
    missing.sort_by_key(|e| e.key());
    for entry in missing {
        b.write_unchecked(entry.clone());
    }
    let heads = a.heads();
    for viewer in [a.user(), b.user()] {
        for branch in branches {
            let shown = |p: &Project| {
                shown_by_real(&p.view_at_history(reg, *branch, &heads, viewer).unwrap())
            };
            assert_eq!(shown(a), shown(b), "{branch:?} as {viewer:?}");
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn the_writers_store_what_section_2_says_and_a_receiver_shows_the_same() {
    let reg = registry();
    let robin = UserId::from_uuid(uuid::Uuid::from_u128(0x0b));
    let mut a = Project::new();
    a.set_user(robin, Some("Robin".into()));
    let view = a.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&a);
    let data = *view
        .create_document::<Modeling>(&mut cb, "/Part".try_into().unwrap())
        .primary_data::<Modeling>();
    a.apply_changes(cb, &reg).unwrap();
    set(&mut a, &reg, data, 5);
    let LogPayload::NewSession { root, name, .. } = a.log()[0].payload() else {
        panic!("the log starts with a session start");
    };
    assert_eq!((*root, name.as_deref()), (Some(a.root()), Some("Robin")));

    let detail = BranchId::from_uuid(uuid::Uuid::from_u128(0xde));
    let (from, heads) = (a.log().len(), a.heads());
    a.resume_branch(detail);
    a.merge_branch(BranchId::main(), detail);
    let new = written(&a, from);
    let LogPayload::NewSession {
        branch, root, name, ..
    } = new[0].payload()
    else {
        panic!("the branch's session starts");
    };
    assert_eq!(
        (*branch, *root, name.as_deref()),
        (detail, None, Some("Robin"))
    );
    let LogPayload::MergeBranch { from, into, taken } = new[1].payload() else {
        panic!("the import");
    };
    assert_eq!((*from, *into), (BranchId::main(), detail));
    assert_eq!(taken.as_deref(), Some(&*heads), "what the caller held");
    assert_eq!(depth(&a, &reg, data), Some(TValue::Num(5)));
    set(&mut a, &reg, data, 8);

    let from = a.log().len();
    a.resume_branch(BranchId::main());
    assert_eq!(depth(&a, &reg, data), Some(TValue::Num(5)));
    a.merge_branch(detail, BranchId::main());
    assert_eq!(written(&a, from).len(), 1, "Main's session goes on");
    assert_eq!(depth(&a, &reg, data), Some(TValue::Num(8)));

    let mut b = a.fork_replica(UserId::from_uuid(uuid::Uuid::from_u128(0x0c)));
    let branches = [BranchId::main(), detail];
    assert_received_alike(&a, &mut b, &reg, &branches);
    set(&mut a, &reg, data, 7);
    set(&mut b, &reg, data, 9);
    assert_received_alike(&a, &mut b, &reg, &branches);
    assert_received_alike(&b, &mut a, &reg, &branches);
    a.undo_in(data);
    assert_received_alike(&a, &mut b, &reg, &branches);
    a.redo_in(data);
    assert_received_alike(&a, &mut b, &reg, &branches);
    assert_seen_is_the_writers_history(&a);
}
