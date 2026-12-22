//! The entries the writers of the real crate store: a session start, edits, a fork onto a branch
//! with its line in the branch list, opening a branch, an import, a copy and a choice for a
//! review item. Each carries what spec section 2 says, and a second project receiving them
//! shows what the writer shows on every branch, for every viewer.

use crate::prototype::mirror::{registry, shown_by_real, FieldArgs, Modeling, TValue};
use project::fixed::{BRANCHES_MODULE, BRANCH_LIST};
use project::{
    BranchId, Change, ChangeBuilder, DataId, LogEntry, LogKey, LogPayload, ModuleRegistry, Project,
    UserId, FORKS_SCOPE,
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
    if b.heads() == heads {
        assert_eq!(
            a.review_items(reg, BranchId::main()).unwrap(),
            b.review_items(reg, BranchId::main()).unwrap()
        );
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
    let list = a.fixed_id(None, BRANCH_LIST);
    let (from, heads) = (a.log().len(), a.heads());
    a.create_branch(detail, "Detail", &reg).unwrap();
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
    assert_eq!(new[1].scope(), Some(FORKS_SCOPE));
    assert!(matches!(
        new[1].payload(),
        LogPayload::MergeBranch { from, into, taken: Some(taken) }
            if *from == BranchId::main() && *into == detail && *taken == heads
    ));
    assert_eq!(new[2].scope(), Some(list));
    let LogPayload::Changes(changes) = new[2].payload() else {
        panic!("the branch's line in the list");
    };
    assert!(matches!(
        &changes[0],
        Change::EnsureData { id, module, owner: None, purpose }
            if *id == list && *module == BRANCHES_MODULE && purpose == BRANCH_LIST
    ));
    assert_eq!(changes.len(), 2);
    assert!(matches!(new[3].payload(), LogPayload::UserState(_)));
    assert_eq!(a.current_branch(), detail);
    set(&mut a, &reg, data, 8);

    let review = BranchId::from_uuid(uuid::Uuid::from_u128(0xae));
    let from = a.log().len();
    a.create_branch(review, "Review", &reg).unwrap();
    assert!(
        written(&a, from).iter().all(|e| match e.payload() {
            LogPayload::Changes(changes) => !changes
                .iter()
                .any(|c| matches!(c, Change::EnsureData { .. })),
            _ => true,
        }),
        "the list exists, only the line is written"
    );

    a.open_branch(BranchId::main());
    assert_eq!(depth(&a, &reg, data), Some(TValue::Num(5)));
    let (from, heads) = (a.log().len(), a.heads());
    a.merge_branch(detail, BranchId::main());
    assert!(matches!(
        written(&a, from)[0].payload(),
        LogPayload::MergeBranch { taken: Some(taken), .. } if *taken == heads
    ));
    assert_eq!(depth(&a, &reg, data), Some(TValue::Num(8)));
    let source = a.create_view(&reg).unwrap().documents().next().unwrap().id;
    let (from, heads) = (a.log().len(), a.heads());
    let copy = a
        .duplicate_document(source, "/Part copy".try_into().unwrap(), &reg)
        .unwrap();
    let LogPayload::Changes(changes) = written(&a, from)[0].payload() else {
        panic!("the copy");
    };
    assert!(matches!(
        &changes[..],
        [Change::DuplicateDocument { source: s, branch, taken, document, .. }]
            if *s == source && *branch == BranchId::main() && *taken == heads && *document == copy
    ));

    let mut b = a.fork_replica(UserId::from_uuid(uuid::Uuid::from_u128(0x0c)));
    let branches = [BranchId::main(), detail, review];
    assert_received_alike(&a, &mut b, &reg, &branches);

    // Two writes that never saw each other open one review item on both, and a choice settles it.
    set(&mut a, &reg, data, 7);
    set(&mut b, &reg, data, 9);
    assert_received_alike(&a, &mut b, &reg, &branches);
    assert_received_alike(&b, &mut a, &reg, &branches);
    let items = a.review_items(&reg, BranchId::main()).unwrap();
    assert_eq!(items.len(), 1, "{items:?}");
    let item = &items[0];
    assert_eq!(item.data, data);
    let nine = item.alternatives[1].1.clone();
    let from = a.log().len();
    let key = a.choose(&reg, item, &nine).unwrap();
    let chosen = &written(&a, from)[0];
    assert_eq!((chosen.key(), chosen.scope()), (key, Some(data)));
    assert!(matches!(
        chosen.payload(),
        LogPayload::Changes(c) if matches!(
            &c[..],
            [Change::Resolve { id: Some(id), target: Some(target), settles, args: Some(_), .. }]
                if *id == data && *target == item.target && *settles == item.keys
        )
    ));
    assert!(
        a.choose(&reg, item, &nine).is_err(),
        "a settled item is stale"
    );
    assert_eq!(depth(&a, &reg, data), Some(TValue::Num(9)));
    assert_received_alike(&a, &mut b, &reg, &branches);
    assert!(b.review_items(&reg, BranchId::main()).unwrap().is_empty());
    assert_eq!(depth(&b, &reg, data), Some(TValue::Num(9)));

    a.undo_in(data);
    assert_eq!(
        a.review_items(&reg, BranchId::main()).unwrap(),
        items,
        "Undo reopens it"
    );
    assert_received_alike(&a, &mut b, &reg, &branches);
    a.redo_in(data);
    assert!(
        a.review_items(&reg, BranchId::main()).unwrap().is_empty(),
        "Redo settles it"
    );
    assert_received_alike(&a, &mut b, &reg, &branches);
    assert_seen_is_the_writers_history(&a);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_branch_list_names_every_branch_and_its_parent_whichever_is_open() {
    // The branch list of the crate, not the prototype's.
    let reg = ModuleRegistry::new();
    let mut project = Project::new();
    assert_eq!(project.branch_list(&reg).unwrap(), None);
    let (tall, taller) = (BranchId::new(), BranchId::new());
    project.create_branch(tall, "Tall", &reg).unwrap();
    project.create_branch(taller, "Taller", &reg).unwrap();
    for open in [BranchId::main(), tall, taller] {
        project.open_branch(open);
        let list = project.branch_list(&reg).unwrap().expect("made above");
        let lines: BTreeSet<_> = list
            .lines
            .iter()
            .map(|(id, line)| (*id, line.name.as_str(), line.parent))
            .collect();
        let made = [
            (tall, "Tall", Some(BranchId::main())),
            (taller, "Taller", Some(tall)),
        ];
        assert_eq!(lines, BTreeSet::from(made), "on {open:?}");
        assert_eq!(list.name(BranchId::main()), Some("Main"));
    }
}
