//! The host judges every entry of a guest by what they may write (`docs/specs/sessions.md`
//! section 3), and refused work goes into a copy of the project (section 6).

#[path = "common/minimal_test_module.rs"]
mod minimal_test_module;

use minimal_test_module::MinimalTestModule;
use project::{
    Access, Admission, AdmitError, ApplyError, BranchId, BranchListArgs, BranchesModule, Change,
    ChangeBuilder, CreateBranchError, DataId, Denial, DocumentId, Grant, Judged, LogEntry, LogKey,
    LogPayload, ModuleId, ModuleRegistry, OutdatedCopy, ParticipantId, Project, ProjectSource,
    RefusedWork, SessionId, UserId, Verdict, WriteRefusal, FORKS_SCOPE,
};
use std::collections::BTreeMap;
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

/// A host's project with a branch besides Main, and whom it admitted.
struct Host {
    reg: ModuleRegistry,
    project: Project,
    admission: Admission,
    data: DataId,
    tall: BranchId,
}

/// A guest's project and what the host found of its entries on this connection.
struct Guest {
    id: ParticipantId,
    project: Project,
    judged: Judged,
}

impl Host {
    fn new() -> Self {
        let mut host = Self::without_branches();
        let project = &mut host.project;
        project.create_branch(host.tall, "Tall", &host.reg).unwrap();
        project.open_branch(BranchId::main());
        host
    }

    /// With `tall` still to be created.
    fn without_branches() -> Self {
        let reg = registry();
        let mut project = Project::new();
        project.set_user(UserId::new(), Some("Robin".into()));
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&project);
        let data = *view
            .create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap())
            .primary_data::<MinimalTestModule>();
        project.apply_changes(cb, &reg).unwrap();
        let admission = Admission::new(&project);
        Self {
            reg,
            project,
            admission,
            data,
            tall: BranchId::new(),
        }
    }

    fn admit(&mut self, access: Access) -> Guest {
        let user = UserId::new();
        let id = self
            .admission
            .admit(&self.project, user, "Alex".into(), access);
        self.guest_of(id.unwrap(), user)
    }

    /// The guest let in as `id` with a new copy of the project.
    fn guest_of(&self, id: ParticipantId, user: UserId) -> Guest {
        let mut project = Project::for_guest(self.project.uuid(), self.project.root(), user);
        project.receive(self.project.log(), &self.reg);
        let mut guest = Guest {
            id,
            project,
            judged: Judged::default(),
        };
        self.grant(&mut guest);
        guest
    }

    fn grant(&self, guest: &mut Guest) {
        let grant = self.admission.grant(guest.id).unwrap();
        guest.project.set_grant(grant);
    }

    fn give(&mut self, guest: &mut Guest, access: Access) {
        self.admission.set_access(guest.id, access);
        self.grant(guest);
    }

    /// What the host does with `entry` of `guest`, which joins the project when it is taken.
    fn judge(&mut self, guest: &mut Guest, entry: &LogEntry) -> Verdict {
        let judged = &mut guest.judged;
        let (project, reg) = (&mut self.project, &self.reg);
        let verdict = self.admission.judge(guest.id, entry, project, reg, judged);
        if verdict == Verdict::Take {
            let done = project.receive(std::slice::from_ref(entry), reg);
            assert_eq!(done.refused, 0);
            judged.received();
        }
        verdict
    }

    /// The guest sends all the host lacks, and gets the refused entries with the reasons.
    fn submit(&mut self, guest: &mut Guest) -> BTreeMap<LogKey, Denial> {
        let mut refused = BTreeMap::new();
        for entry in guest.project.missing_in(&self.project) {
            match self.judge(guest, &entry) {
                Verdict::Take => {}
                Verdict::Refuse(denial) => {
                    refused.insert(entry.key(), denial);
                }
                Verdict::Unknown => panic!("the guest sent all it has"),
            }
        }
        refused
    }

    /// The number of `project` on `branch`.
    fn shown(&self, project: &Project, branch: BranchId) -> i32 {
        let view = project.create_view_at(&self.reg, branch, u64::MAX).unwrap();
        let data = view.open_data_by_id::<MinimalTestModule>(self.data);
        data.unwrap().persistent.num
    }

    /// The host writes `num` in a session of their own.
    fn edit_as_host(&mut self, num: i32) {
        let mut cb = ChangeBuilder::from(&self.project);
        cb.push(Change::new_transaction::<MinimalTestModule>(self.data, num));
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn edit(&self, project: &mut Project, num: i32) -> Result<(), ApplyError> {
        let mut cb = ChangeBuilder::from(&*project);
        cb.push(Change::new_transaction::<MinimalTestModule>(self.data, num));
        project.apply_changes(cb, &self.reg)
    }

    fn rename_branch(&self, project: &mut Project) -> Result<(), ApplyError> {
        let list = project.fixed_id(None, project::fixed::BRANCH_LIST);
        let name = "Short".to_owned();
        let args = BranchListArgs::RenameBranch {
            id: self.tall,
            name,
        };
        let mut cb = ChangeBuilder::from(&*project);
        cb.push(Change::new_transaction::<BranchesModule>(list, args));
        project.apply_changes(cb, &self.reg)
    }
}

/// An entry of `session` after everything `project` holds.
fn entry(
    project: &Project,
    session: SessionId,
    scope: Option<DataId>,
    payload: LogPayload,
) -> LogEntry {
    let seen = project.heads();
    let lamport = seen.last().map_or(0, |key| key.lamport + 1);
    LogEntry::new(LogKey { lamport, session }, 0, scope, Some(seen), payload)
}

/// An entry of the session of `before` right after it.
fn after(before: &LogEntry, payload: LogPayload) -> LogEntry {
    let key = LogKey {
        lamport: before.key().lamport + 1,
        ..before.key()
    };
    LogEntry::new(key, 0, None, Some(vec![before.key()]), payload)
}

/// The start of a session of `guest` on `branch`, whatever they may write.
fn start(host: &Host, guest: &Guest, branch: BranchId) -> LogEntry {
    let key = host.admission.grant(guest.id).unwrap().key;
    let session = key.session(host.project.uuid(), branch);
    let user = guest.project.user();
    let payload = LogPayload::NewSession {
        user,
        branch,
        root: None,
        name: None,
    };
    entry(&host.project, session, None, payload)
}

fn refused(denial: Denial) -> Verdict {
    Verdict::Refuse(denial)
}

fn keys(project: &Project) -> Vec<LogKey> {
    project.log().iter().map(LogEntry::key).collect()
}

#[wasm_bindgen_test(unsupported = test)]
fn an_editors_changes_branches_and_merges_are_taken() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    host.edit(&mut guest.project, 5).unwrap();
    let mine = BranchId::new();
    guest
        .project
        .create_branch(mine, "Mine", &host.reg)
        .unwrap();
    host.edit(&mut guest.project, 7).unwrap();
    guest.project.open_branch(BranchId::main());
    let heads = guest.project.heads();
    let merged = guest.project.merge_branch_at(mine, BranchId::main(), heads);
    merged.unwrap();
    host.rename_branch(&mut guest.project).unwrap();
    guest.project.undo();
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
    assert_eq!(keys(&host.project).len(), keys(&guest.project).len());
    assert_eq!(host.shown(&host.project, BranchId::main()), 7);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_viewer_writes_nothing() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::View);
    let first = start(&host, &guest, BranchId::main());
    let before = keys(&host.project);
    assert_eq!(host.judge(&mut guest, &first), refused(Denial::ViewOnly));
    // Their camera is no exception.
    let camera = Change::new_user_transaction::<MinimalTestModule>(host.data, 4);
    let camera = after(&first, LogPayload::UserState(vec![camera]));
    assert_eq!(host.judge(&mut guest, &camera), refused(Denial::ViewOnly));
    assert_eq!(keys(&host.project), before);
    assert_eq!(host.project.refused(), []);
}

#[wasm_bindgen_test(unsupported = test)]
fn nobody_writes_as_somebody_else() {
    let mut host = Host::new();
    let mut alex = host.admit(Access::Edit);
    let mut sam = host.admit(Access::Edit);
    host.edit(&mut alex.project, 5).unwrap();
    assert_eq!(host.submit(&mut alex), BTreeMap::new());
    let theirs = alex.project.current_session().unwrap();
    let camera = Change::new_user_transaction::<MinimalTestModule>(host.data, 4);
    let payloads = [
        LogPayload::UserState(vec![camera]),
        LogPayload::Undo,
        LogPayload::Changes(vec![Change::new_transaction::<MinimalTestModule>(
            host.data, 9,
        )]),
    ];
    for payload in payloads {
        let entry = entry(&host.project, theirs, None, payload);
        assert_eq!(host.judge(&mut sam, &entry), refused(Denial::NotYours));
    }
    // Nor in a session they start for Alex, with either key.
    for guest in [&alex, &sam] {
        let key = host.admission.grant(guest.id).unwrap().key;
        let session = key.session(host.project.uuid(), BranchId::main());
        let users = [alex.project.user(), host.project.user(), UserId::local()];
        for user in users {
            let payload = LogPayload::NewSession {
                user,
                branch: BranchId::main(),
                root: None,
                name: Some("Alex".into()),
            };
            let entry = entry(&host.project, session, None, payload);
            let mut judged = Judged::default();
            let (project, reg) = (&mut host.project, &host.reg);
            let found = host
                .admission
                .judge(sam.id, &entry, project, reg, &mut judged);
            assert_eq!(found, refused(Denial::NotYours));
        }
    }
    // An id nobody gave out is no session of theirs either.
    let payload = LogPayload::NewSession {
        user: sam.project.user(),
        branch: BranchId::main(),
        root: None,
        name: None,
    };
    let entry = entry(&host.project, SessionId::new(), None, payload);
    assert_eq!(host.judge(&mut sam, &entry), refused(Denial::NotYours));
}

/// What a guest sends at a key somebody else's next entry gets does not keep that entry out.
#[wasm_bindgen_test(unsupported = test)]
fn a_refused_entry_does_not_take_the_key_of_the_next_one() {
    let mut host = Host::new();
    let mut alex = host.admit(Access::Edit);
    let mut sam = host.admit(Access::Edit);
    host.edit(&mut alex.project, 5).unwrap();
    host.submit(&mut alex);
    host.edit(&mut alex.project, 6).unwrap();
    let next = alex.project.log().last().unwrap().clone();
    let seen = next.seen().map(<[_]>::to_vec);
    let taken = LogEntry::new(next.key(), 0, None, seen, LogPayload::Undo);
    assert_eq!(host.judge(&mut sam, &taken), refused(Denial::NotYours));
    assert_eq!(host.submit(&mut alex), BTreeMap::new());
    assert_eq!(host.shown(&host.project, BranchId::main()), 6);
}

#[wasm_bindgen_test(unsupported = test)]
fn one_key_with_other_content_changes_nothing() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    host.edit(&mut guest.project, 5).unwrap();
    host.submit(&mut guest);
    let first = guest.project.log().last().unwrap().clone();
    let change = Change::new_transaction::<MinimalTestModule>(host.data, 6);
    let seen = first.seen().map(<[_]>::to_vec);
    let payload = LogPayload::Changes(vec![change]);
    let other = LogEntry::new(first.key(), 0, None, seen, payload);
    assert_eq!(
        host.judge(&mut guest, &other),
        refused(Denial::OtherContent)
    );
    assert_eq!(host.shown(&host.project, BranchId::main()), 5);
    assert_eq!(
        host.judge(&mut guest, &first),
        Verdict::Take,
        "held already"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_guest_with_their_own_branch_writes_nowhere_else() {
    let mut host = Host::new();
    let own = Access::OwnBranch(host.tall);
    let mut guest = host.admit(own);
    let main = BranchId::main();
    let other = host.edit(&mut guest.project, 5);
    let on_main = WriteRefusal::OtherBranch;
    assert!(matches!(other, Err(ApplyError::Refused(refusal)) if refusal == on_main));
    let made = guest
        .project
        .create_branch(BranchId::new(), "Wide", &host.reg);
    assert!(matches!(made, Err(CreateBranchError::Refused(refusal)) if refusal == on_main));
    guest.project.open_branch(host.tall);
    host.edit(&mut guest.project, 7).unwrap();
    let heads = guest.project.heads();
    guest
        .project
        .merge_branch_at(main, host.tall, heads)
        .unwrap();
    let renamed = host.rename_branch(&mut guest.project);
    let shared = WriteRefusal::SharedByBranches;
    assert!(matches!(renamed, Err(ApplyError::Refused(refusal)) if refusal == shared));
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
    assert_eq!(host.shown(&host.project, host.tall), 7);
    assert_eq!(host.shown(&host.project, main), 0);

    // One whose app does not stop them. The merge into Main is what the role forbids most.
    let session = guest.project.current_session().unwrap();
    let list = host.project.fixed_id(None, project::fixed::BRANCH_LIST);
    let merge = |into, from| LogPayload::MergeBranch {
        from,
        into,
        taken: Some(host.project.heads()),
    };
    let name = "Short".to_owned();
    let rename = BranchListArgs::RenameBranch { id: main, name };
    let rename = Change::new_transaction::<BranchesModule>(list, rename);
    let cases = [
        (None, merge(main, host.tall), Denial::MergeTarget),
        (
            Some(FORKS_SCOPE),
            merge(BranchId::new(), main),
            Denial::MergeTarget,
        ),
        (
            Some(FORKS_SCOPE),
            merge(host.tall, main),
            Denial::BranchExists,
        ),
        (
            None,
            LogPayload::Changes(vec![rename]),
            Denial::SharedByBranches,
        ),
        (
            None,
            LogPayload::Changes(vec![Change::DeleteData(list)]),
            Denial::SharedByBranches,
        ),
    ];
    for (scope, payload, denial) in cases {
        let entry = entry(&host.project, session, scope, payload);
        assert_eq!(host.judge(&mut guest, &entry), refused(denial), "{entry:?}");
    }
}

/// Replay takes data for shared by its id, whatever module a change claims.
#[wasm_bindgen_test(unsupported = test)]
fn a_guest_with_their_own_branch_puts_nothing_in_place_of_shared_data() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::OwnBranch(host.tall));
    guest.project.open_branch(host.tall);
    host.edit(&mut guest.project, 7).unwrap();
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
    let session = guest.project.current_session().unwrap();
    let branches = host.project.branches(&host.reg).unwrap();
    let list = host.project.fixed_id(None, project::fixed::BRANCH_LIST);
    let library = host
        .project
        .fixed_id(None, project::fixed::MATERIAL_LIBRARY);
    let create = |id| Change::CreateData {
        id,
        module: ModuleId::from_module::<MinimalTestModule>(),
        owner: None,
    };
    let view = host.project.create_view(&host.reg).unwrap();
    let copy = |id| Change::DuplicateDocument {
        source: view.documents().next().unwrap().id,
        branch: BranchId::main(),
        taken: host.project.heads(),
        document: DocumentId::from_uuid(Uuid::new_v4()),
        path: "/copy".try_into().unwrap(),
        data: vec![(host.data, id)],
    };
    let moved = Change::MoveData {
        id: list,
        new_owner: None,
    };
    let nothing_there = "it has no data yet";
    let cases = [
        (create(list), "in place of the list"),
        (create(library), nothing_there),
        (copy(list), "a copy at the id of the list"),
        (copy(library), nothing_there),
        (moved, "the list itself"),
    ];
    for (change, why) in cases {
        let payload = LogPayload::Changes(vec![change]);
        let last = entry(&host.project, session, None, payload.clone());
        let key = LogKey {
            lamport: 0,
            session,
        };
        let first = LogEntry::new(key, 0, None, Some(vec![]), payload);
        for entry in [last, first] {
            let verdict = host.judge(&mut guest, &entry);
            assert_eq!(verdict, refused(Denial::SharedByBranches), "{why}");
        }
    }
    assert_eq!(host.project.branches(&host.reg).unwrap(), branches);

    let mut cb = ChangeBuilder::from(&guest.project);
    cb.push(create(list));
    let own_app = guest.project.apply_changes(cb, &host.reg);
    let shared = WriteRefusal::SharedByBranches;
    assert!(matches!(own_app, Err(ApplyError::Refused(refusal)) if refusal == shared));
    let payload = LogPayload::Changes(vec![create(DataId::from_uuid(Uuid::new_v4()))]);
    let ordinary = entry(&host.project, session, None, payload);
    assert_eq!(host.judge(&mut guest, &ordinary), Verdict::Take);
}

/// What the working copy of an assistant is allowed is nothing a host takes from a guest.
#[wasm_bindgen_test(unsupported = test)]
fn a_guest_with_their_own_branch_still_writes_no_material_library() {
    use project::fixed::{MATERIALS_MODULE, MATERIAL_LIBRARY};
    let mut host = Host::new();
    let mut guest = host.admit(Access::OwnBranch(host.tall));
    guest.project.open_branch(host.tall);
    host.edit(&mut guest.project, 7).unwrap();
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
    let session = guest.project.current_session().unwrap();
    // Their own app may have been changed to allow it.
    guest.project.allow_material_library();
    let library = Change::EnsureData {
        id: host.project.fixed_id(None, MATERIAL_LIBRARY),
        module: MATERIALS_MODULE,
        owner: None,
        purpose: MATERIAL_LIBRARY.into(),
    };
    let entry = entry(
        &host.project,
        session,
        None,
        LogPayload::Changes(vec![library]),
    );
    assert_eq!(
        host.judge(&mut guest, &entry),
        refused(Denial::SharedByBranches)
    );
}

/// Replay lets an undo in the scope of the branch list reach every branch, whatever branch its
/// session is on.
#[wasm_bindgen_test(unsupported = test)]
fn a_guest_lowered_to_their_own_branch_takes_back_nothing_all_branches_share() {
    for undone in [false, true] {
        let mut host = Host::without_branches();
        let mut guest = host.admit(Access::Edit);
        let list = host.project.fixed_id(None, project::fixed::BRANCH_LIST);
        let tall = host.tall;
        guest
            .project
            .create_branch(tall, "Tall", &host.reg)
            .unwrap();
        host.edit(&mut guest.project, 7).unwrap();
        assert_eq!(host.submit(&mut guest), BTreeMap::new());
        let session = guest.project.current_session().unwrap();
        let last = *guest.project.heads().last().unwrap();
        host.edit_as_host(4);
        let at = |seen: Vec<LogKey>, payload| {
            let lamport = seen.last().unwrap().lamport + 1;
            LogEntry::new(
                LogKey { lamport, session },
                0,
                Some(list),
                Some(seen),
                payload,
            )
        };
        let undo = at(host.project.heads(), LogPayload::Undo);
        if undone {
            assert_eq!(host.judge(&mut guest, &undo), Verdict::Take);
        }
        let before = host.project.branches(&host.reg).unwrap();
        assert_eq!(before.len(), if undone { 1 } else { 2 });

        host.admission.set_access(guest.id, Access::OwnBranch(tall));
        let edit = |num| {
            let change = Change::new_transaction::<MinimalTestModule>(host.data, num);
            LogPayload::Changes(vec![change])
        };
        let (older, in_scope, ordinary) = (edit(1), edit(2), edit(3));
        let heads = host.project.heads();
        // The older one has a clock before the undo, which would then reach it instead.
        let sent = [
            at(heads.clone(), LogPayload::Undo),
            at(heads.clone(), LogPayload::Redo),
            at(vec![last], older),
            at(heads, in_scope),
        ];
        for entry in sent {
            let verdict = host.judge(&mut guest, &entry);
            assert_eq!(verdict, refused(Denial::SharedByBranches), "{entry:?}");
        }
        assert_eq!(host.project.branches(&host.reg).unwrap(), before);

        // Their own work in the same session goes on.
        for payload in [ordinary, LogPayload::Undo, LogPayload::Redo] {
            let own = entry(&host.project, session, None, payload);
            assert_eq!(host.judge(&mut guest, &own), Verdict::Take);
        }
        assert_eq!(host.shown(&host.project, tall), 3);
    }
}

/// What the project refused itself does not count for what comes later.
#[wasm_bindgen_test(unsupported = test)]
fn an_entry_the_project_refused_leaves_nothing_for_the_checks() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    let branch = BranchId::new();
    let forks = start(&host, &guest, branch);
    assert_eq!(host.judge(&mut guest, &forks), Verdict::Take);
    let copies = start(&host, &guest, BranchId::main());
    assert_eq!(host.judge(&mut guest, &copies), Verdict::Take);
    host.edit_as_host(4);
    let taken = host.project.heads();
    let fork = LogPayload::MergeBranch {
        from: BranchId::main(),
        into: branch,
        taken: Some(taken.clone()),
    };
    // Would make the ordinary data look like a branch list.
    let create = Change::CreateData {
        id: host.data,
        module: ModuleId::from_module::<BranchesModule>(),
        owner: None,
    };
    let copy = Change::DuplicateDocument {
        source: DocumentId::from_uuid(Uuid::new_v4()),
        branch: BranchId::main(),
        taken,
        document: DocumentId::from_uuid(Uuid::new_v4()),
        path: "/copy".try_into().unwrap(),
        data: vec![],
    };
    let copy = LogPayload::Changes(vec![create, copy]);
    // Their histories do not reach what they take.
    for bad in [after(&forks, fork.clone()), after(&copies, copy)] {
        let (project, reg) = (&mut host.project, &host.reg);
        let judged = &mut guest.judged;
        let verdict = host.admission.judge(guest.id, &bad, project, reg, judged);
        assert_eq!(verdict, Verdict::Take);
        assert_eq!(project.receive(&[bad], reg).refused, 1);
    }

    let session = forks.key().session;
    for verdict in [Verdict::Take, refused(Denial::BranchExists)] {
        guest.judged = Judged::default();
        let fork = entry(&host.project, session, Some(FORKS_SCOPE), fork.clone());
        assert_eq!(host.judge(&mut guest, &fork), verdict);
    }
    let mut other = host.admit(Access::OwnBranch(host.tall));
    other.project.open_branch(host.tall);
    host.edit(&mut other.project, 7).unwrap();
    assert_eq!(host.submit(&mut other), BTreeMap::new());
}

/// The name in a start of a session shows beside all that is written in it, to everybody.
#[wasm_bindgen_test(unsupported = test)]
fn a_guest_writes_under_the_name_they_were_let_in_under() {
    for (name, takes) in [
        ("Alex", true),
        ("Robin", false),
        ("alex", false),
        ("Alex ", false),
        ("", false),
        ("Alex\u{202e}\n(host)", false),
    ] {
        let mut host = Host::new();
        let mut guest = host.admit(Access::Edit);
        let user = guest.project.user();
        guest.project.set_user(user, Some(name.into()));
        host.edit(&mut guest.project, 7).unwrap();
        let refused = host.submit(&mut guest);
        let names = host.project.user_names();
        if takes {
            assert_eq!(refused, BTreeMap::new(), "{name:?}");
            assert_eq!(names[&user], name);
            continue;
        }
        // The edit too, which its start would sign.
        let mut denials: Vec<Denial> = refused.values().copied().collect();
        let edit = denials.pop().unwrap();
        assert_eq!(denials, [Denial::NotYours], "{name:?}");
        assert!(matches!(edit, Denial::BuildsOn(_)), "{name:?}: {edit}");
        assert_eq!(names.get(&user), None, "{name:?}");
        assert_eq!(host.shown(&host.project, BranchId::main()), 0);

        // Under their own name the next session gets in.
        let mut again = host.guest_of(guest.id, user);
        host.edit(&mut again.project, 8).unwrap();
        assert_eq!(host.submit(&mut again), BTreeMap::new(), "{name:?}");
    }
}

/// What an older app wrote under another name stays, and goes on.
#[wasm_bindgen_test(unsupported = test)]
fn a_session_taken_under_another_name_goes_on() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    let user = guest.project.user();
    guest.project.set_user(user, Some("Alexandra".into()));
    host.edit(&mut guest.project, 7).unwrap();
    // As a host of an older build did.
    let missing = guest.project.missing_in(&host.project);
    host.project.receive(&missing, &host.reg);
    host.edit(&mut guest.project, 8).unwrap();
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
    assert_eq!(host.shown(&host.project, BranchId::main()), 8);
}

/// An entry of a session that never starts would show on no branch and name no author.
#[wasm_bindgen_test(unsupported = test)]
fn no_entry_gets_in_without_the_start_of_its_session() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    let change = |num| {
        let change = Change::new_transaction::<MinimalTestModule>(host.data, num);
        LogPayload::Changes(vec![change])
    };
    let (one, two) = (change(1), change(2));
    let key = host.admission.grant(guest.id).unwrap().key;
    let session = key.session(host.project.uuid(), BranchId::main());
    let head = *host.project.heads().last().unwrap();
    let nowhere = LogKey {
        lamport: head.lamport + 5,
        session: SessionId::new(),
    };
    let start = LogPayload::NewSession {
        user: guest.project.user(),
        branch: BranchId::main(),
        root: None,
        name: None,
    };
    let lamport = nowhere.lamport + 1;
    let unknown = LogEntry::new(
        LogKey { lamport, session },
        0,
        None,
        Some(vec![head, nowhere]),
        start,
    );
    assert_eq!(host.judge(&mut guest, &unknown), Verdict::Unknown);
    let orphan = entry(&host.project, session, None, one);
    assert_eq!(host.judge(&mut guest, &orphan), Verdict::Unknown);

    // A start refused while they could only view, and then they may edit.
    host.admission.set_access(guest.id, Access::View);
    let first = self::start(&host, &guest, BranchId::main());
    let denied = refused(Denial::ViewOnly);
    assert_eq!(host.judge(&mut guest, &first), denied);
    host.admission.set_access(guest.id, Access::Edit);
    host.project.reset_session();
    host.project.start_session().unwrap();
    let orphan = entry(&host.project, first.key().session, None, two);
    let denied = refused(Denial::BuildsOn(first.key()));
    assert_eq!(host.judge(&mut guest, &orphan), denied);
    assert_eq!(host.shown(&host.project, BranchId::main()), 0);
}

/// The key makes valid ids for any branch. What the guest may write is judged on its own.
#[wasm_bindgen_test(unsupported = test)]
fn a_valid_session_on_another_branch_gives_no_access_to_it() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::OwnBranch(host.tall));
    let main = BranchId::main();
    let first = start(&host, &guest, main);
    let session = first.key().session;
    let key = host.admission.grant(guest.id).unwrap().key;
    let project = host.project.uuid();
    assert!(key.made(session, project, main));
    assert!(!key.made(session, project, host.tall));
    assert!(!key.made(session, Uuid::new_v4(), main));
    assert_eq!(host.judge(&mut guest, &first), refused(Denial::OtherBranch));
    let payload = LogPayload::MergeBranch {
        from: host.tall,
        into: main,
        taken: Some(host.project.heads()),
    };
    let merge = after(&first, payload);
    assert_eq!(host.judge(&mut guest, &merge), refused(Denial::MergeTarget));
    // With one for their branch they can't say it is on Main either.
    let own = key.session(project, host.tall);
    let start = entry(&host.project, own, None, first.payload().clone());
    assert_eq!(host.judge(&mut guest, &start), refused(Denial::NotYours));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_change_of_access_holds_for_the_next_entry_and_for_offline_work() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    host.edit(&mut guest.project, 5).unwrap();
    host.edit(&mut guest.project, 6).unwrap();
    // The connection drops after the first two entries, the session start and an edit.
    let sent = guest.project.missing_in(&host.project);
    for entry in &sent[..2] {
        assert_eq!(host.judge(&mut guest, entry), Verdict::Take);
    }
    host.admission.set_access(guest.id, Access::View);
    guest.judged = Judged::default();
    for (at, entry) in sent.iter().enumerate() {
        let verdict = host.judge(&mut guest, entry);
        let held = refused(Denial::ViewOnly);
        assert_eq!(verdict, if at < 2 { Verdict::Take } else { held });
    }
    assert_eq!(host.shown(&host.project, BranchId::main()), 5);
    // Another connection, once they may edit again.
    host.admission.set_access(guest.id, Access::Edit);
    guest.judged = Judged::default();
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
    assert_eq!(host.shown(&host.project, BranchId::main()), 6);
}

/// The leg on Main and the shelf on the own branch, which builds on it.
#[wasm_bindgen_test(unsupported = test)]
fn an_allowed_change_goes_with_the_refused_one_it_builds_on() {
    // Taking the grant resets sessions on its own. Also deliver it after the refusal,
    // with Tall active or parked, so it cannot hide a missed reset on dropping the work.
    drop_shelf(DropWith::Grant);
    drop_shelf(DropWith::TallActive);
    drop_shelf(DropWith::TallParked);
}

enum DropWith {
    Grant,
    TallActive,
    TallParked,
}

fn drop_shelf(when: DropWith) {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    guest.project.open_branch(host.tall);
    host.edit(&mut guest.project, 1).unwrap();
    let accepted = guest.project.log_len();
    guest.project.open_branch(BranchId::main());
    host.edit(&mut guest.project, 760).unwrap();
    let leg = guest.project.log().last().unwrap().key();
    guest.project.open_branch(host.tall);
    host.edit(&mut guest.project, 2).unwrap();
    let shelf = guest.project.log().last().unwrap().key();
    let own = Access::OwnBranch(host.tall);
    host.admission.set_access(guest.id, own);
    if matches!(when, DropWith::Grant) {
        host.grant(&mut guest);
    }
    let refused = host.submit(&mut guest);
    assert_eq!(refused[&leg], Denial::OtherBranch);
    assert!(matches!(refused[&shelf], Denial::BuildsOn(_)));
    assert_eq!(host.shown(&host.project, host.tall), 1);
    assert_eq!(host.shown(&host.project, BranchId::main()), 0);

    let work = guest.project.refused_work(&refused).unwrap();
    assert_eq!(work.refused(), &refused);
    assert_eq!(host.shown(work.copy(), BranchId::main()), 760);
    assert_eq!(host.shown(work.copy(), host.tall), 2);
    if matches!(when, DropWith::TallParked) {
        guest.project.switch_branch(BranchId::main());
    }
    guest.project.drop_refused(&work).unwrap();
    guest.project.switch_branch(host.tall);
    assert_eq!(guest.project.log_len(), accepted);
    assert_eq!(keys(&guest.project).len(), keys(&host.project).len());
    assert_eq!(guest.project.heads(), host.project.heads());
    let at_boundary = |host: &Host, project: &mut Project| {
        let entries = project.log_len();
        project.undo();
        assert_eq!(project.log_len(), entries);
        assert_eq!(host.shown(project, host.tall), 1);
    };
    at_boundary(&host, &mut guest.project);
    guest.project.switch_branch(BranchId::main());
    guest.project.switch_branch(host.tall);
    at_boundary(&host, &mut guest.project);
    if !matches!(when, DropWith::Grant) {
        host.grant(&mut guest);
    }
    // What they do next builds on none of it.
    host.edit(&mut guest.project, 3).unwrap();
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
    assert_eq!(host.shown(&host.project, host.tall), 3);
    guest.project.undo();
    assert_eq!(host.shown(&guest.project, host.tall), 1);
    at_boundary(&host, &mut guest.project);
    guest.project.switch_branch(BranchId::main());
    guest.project.switch_branch(host.tall);
    at_boundary(&host, &mut guest.project);
}

#[wasm_bindgen_test(unsupported = test)]
fn refused_work_stays_until_its_copy_is_stored() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    host.edit(&mut guest.project, 5).unwrap();
    host.give(&mut guest, Access::View);
    let refused = host.submit(&mut guest);
    let work = guest.project.refused_work(&refused).unwrap();
    let same = guest.project.refused_work(&refused).unwrap();
    assert_eq!(same.copy().uuid(), work.copy().uuid(), "the same copy");
    let copy = work.copy();
    assert_ne!(copy.uuid(), guest.project.uuid());
    assert_eq!(copy.access(), Access::Edit);
    // The copy goes on like any project of its author, in sessions no host knows.
    let bytes = copy.to_bytes(&host.reg).unwrap();
    let mut copy = Project::from_bytes(&bytes, &host.reg).unwrap();
    assert!(work.is_kept_in(&copy));
    assert!(!work.is_kept_in(&guest.project));
    host.edit(&mut copy, 8).unwrap();
    assert_eq!(host.shown(&copy, BranchId::main()), 8);
    assert_eq!(copy.root(), guest.project.root());

    // Its write failed, and they edit on before the next try.
    guest.project.set_access(Access::Edit);
    host.edit(&mut guest.project, 6).unwrap();
    let before = keys(&guest.project);
    assert_eq!(guest.project.drop_refused(&work), Err(OutdatedCopy));
    assert_eq!(keys(&guest.project), before, "nothing is dropped");
    let again = guest.project.refused_work(&refused).unwrap();
    let (before, more) = (work.copy().uuid(), again.copy().uuid());
    assert_ne!(
        before, more,
        "a copy they may have edited is not written over"
    );
    assert_eq!(host.shown(again.copy(), BranchId::main()), 6);
    guest.project.drop_refused(&again).unwrap();
    assert_eq!(keys(&guest.project), keys(&host.project));
    assert_eq!(host.shown(&guest.project, BranchId::main()), 0);
    assert_eq!(guest.project.times_dropped(), 1);
    assert!(guest.project.refused_work(&refused).is_none());
}

/// Such as a camera saved while the copy was written.
#[wasm_bindgen_test(unsupported = test)]
fn what_only_its_author_sees_goes_along_with_refused_work() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    host.edit(&mut guest.project, 5).unwrap();
    host.give(&mut guest, Access::View);
    let refused = host.submit(&mut guest);
    let work = guest.project.refused_work(&refused).unwrap();
    // A viewer's lies beside the log, on nothing.
    guest.project.set_access(Access::Edit);
    let before = guest.project.log_len();
    let mut cb = ChangeBuilder::from(&guest.project);
    cb.push(Change::new_user_transaction::<MinimalTestModule>(
        host.data, 3,
    ));
    guest.project.apply_user_state(cb, &host.reg).unwrap();
    assert!(guest.project.log_len() > before);
    guest.project.drop_refused(&work).unwrap();
    assert_eq!(keys(&guest.project), keys(&host.project));
}

/// A second window, or the file from before, holds the dropped entries still.
#[wasm_bindgen_test(unsupported = test)]
fn dropped_work_does_not_come_back() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    host.edit(&mut guest.project, 5).unwrap();
    let window = guest.project.fork_replica(guest.project.user());
    host.give(&mut guest, Access::View);
    let refused = host.submit(&mut guest);
    let work = guest.project.refused_work(&refused).unwrap();
    guest.project.drop_refused(&work).unwrap();
    let kept = keys(&guest.project);
    guest.project.merge_remote(&window, &host.reg).unwrap();
    assert_eq!(keys(&guest.project), kept);
    let log = guest.project.to_bytes(&host.reg).unwrap();
    let beside = guest.project.waiting_to_bytes(&host.reg).unwrap().unwrap();
    let mut reopened = Project::from_bytes(&log, &host.reg).unwrap();
    reopened.read_waiting(&beside, &host.reg).unwrap();
    reopened.merge_remote(&window, &host.reg).unwrap();
    assert_eq!(keys(&reopened), kept);

    // It does from the host, who took it from another window of theirs by now.
    host.project.merge_remote(&window, &host.reg).unwrap();
    let news = host.project.missing_in(&reopened);
    let done = reopened.receive(&news, &host.reg);
    assert_eq!((done.exposed, done.duplicates), (news.len(), 0));
    assert_eq!(reopened.waiting().count(), 0);
    assert_eq!(host.shown(&reopened, BranchId::main()), 5);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_branch_that_was_refused_gives_way_to_main() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    let mine = BranchId::new();
    guest
        .project
        .create_branch(mine, "Mine", &host.reg)
        .unwrap();
    host.give(&mut guest, Access::View);
    let refused = host.submit(&mut guest);
    let work = guest.project.refused_work(&refused).unwrap();
    guest.project.drop_refused(&work).unwrap();
    assert_eq!(guest.project.current_branch(), BranchId::main());
    assert_eq!(guest.project.branches(&host.reg).unwrap().len(), 2);
}

#[wasm_bindgen_test(unsupported = test)]
fn clocks_and_the_stored_form_are_bounded() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    host.edit(&mut guest.project, 5).unwrap();
    host.submit(&mut guest);
    let session = guest.project.current_session().unwrap();
    let heads = host.project.heads();
    let next = heads.last().unwrap().lamport + 1;
    let write = |lamport, time, seen, payload| {
        LogEntry::new(LogKey { lamport, session }, time, None, seen, payload)
    };
    let undo = || LogPayload::Undo;
    let design = Change::new_transaction::<MinimalTestModule>(host.data, 9);
    let cases = [
        write(next + 1, 0, Some(heads.clone()), undo()),
        write(1 << 53, 0, Some(heads.clone()), undo()),
        write(u64::MAX, 0, Some(heads.clone()), undo()),
        write(1 << 32, 0, None, undo()),
        write(next, 0, None, undo()),
        write(next, u64::MAX, Some(heads.clone()), undo()),
        // A change of the design as user state, which no undo takes back.
        write(
            next,
            0,
            Some(heads.clone()),
            LogPayload::UserState(vec![design]),
        ),
    ];
    let before = host.project.log_len();
    for entry in &cases {
        let found = host.judge(&mut guest, entry);
        assert_eq!(found, refused(Denial::Invalid), "{entry:?}");
    }
    // One that names what nobody holds is not kept, only not known.
    let mut nowhere = heads;
    let lamport = next + 5;
    nowhere.push(LogKey { lamport, session });
    let entry = write(lamport + 1, 0, Some(nowhere), undo());
    assert_eq!(host.judge(&mut guest, &entry), Verdict::Unknown);
    assert_eq!(host.project.log_len(), before);
    assert_eq!(host.project.waiting().count(), 0);
    assert_eq!(host.project.refused(), []);
}

/// A start with the lowest key of all would give every fixed id of the project another root.
#[wasm_bindgen_test(unsupported = test)]
fn no_guest_moves_the_root() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    let first = start(&host, &guest, BranchId::main());
    let root = host.project.root();
    let start = |root| LogPayload::NewSession {
        user: guest.project.user(),
        branch: BranchId::main(),
        root: Some(root),
        name: None,
    };
    let key = LogKey {
        lamport: 0,
        ..first.key()
    };
    let moved = LogEntry::new(key, 0, None, Some(vec![]), start(Uuid::new_v4()));
    assert_eq!(host.judge(&mut guest, &moved), refused(Denial::Invalid));
    assert_eq!(host.project.root(), root);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_session_starts_once() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    let first = start(&host, &guest, BranchId::main());
    assert_eq!(host.judge(&mut guest, &first), Verdict::Take);
    let session = first.key().session;
    let again = entry(&host.project, session, None, first.payload().clone());
    assert_eq!(host.judge(&mut guest, &again), refused(Denial::Invalid));
    // Known from the log alone on another connection.
    guest.judged = Judged::default();
    assert_eq!(host.judge(&mut guest, &again), refused(Denial::Invalid));
}

#[wasm_bindgen_test(unsupported = test)]
fn two_guests_of_one_name_stay_apart() {
    let mut host = Host::new();
    let mut first = host.admit(Access::Edit);
    let mut second = host.admit(Access::View);
    assert_ne!(first.id, second.id);
    let names: Vec<_> = host
        .admission
        .participants()
        .map(|(_, p)| &p.name)
        .collect();
    assert_eq!(names, ["Alex", "Alex"]);
    host.edit(&mut first.project, 5).unwrap();
    assert_eq!(host.submit(&mut first), BTreeMap::new());
    let entry = start(&host, &second, BranchId::main());
    assert_eq!(host.judge(&mut second, &entry), refused(Denial::ViewOnly));
    // The other one's session doesn't help the second either.
    let entry = start(&host, &first, BranchId::main());
    assert_eq!(host.judge(&mut second, &entry), refused(Denial::NotYours));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_user_id_belongs_to_one_person_in_the_session() {
    let mut host = Host::new();
    let guest = host.admit(Access::Edit);
    let admission = &mut host.admission;
    let mut admit = |user| admission.admit(&host.project, user, "Sam".into(), Access::View);
    let user = guest.project.user();
    assert_eq!(admit(user), Err(AdmitError::Taken(guest.id)));
    assert_eq!(admit(host.project.user()), Err(AdmitError::Host));
    assert_eq!(admit(UserId::local()), Err(AdmitError::Nobody));
    for user in [host.project.user(), UserId::local()] {
        let name = "Sam".to_owned();
        let known = admission.replace(&host.project, user, name, Access::View);
        assert!(known.is_err());
    }
}

/// Every guest knows the user ids of all others, also of those who are gone.
#[wasm_bindgen_test(unsupported = test)]
fn a_known_user_id_needs_the_host_to_confirm_who_it_is() {
    let mut host = Host::new();
    let mut removed = host.admit(Access::Edit);
    host.edit(&mut removed.project, 5).unwrap();
    assert_eq!(host.submit(&mut removed), BTreeMap::new());
    host.admission.remove(removed.id);
    // One who wrote before the project had this session.
    let writer = UserId::new();
    let mut before = host.project.fork_replica(writer);
    before.set_user(writer, Some("Kim".into()));
    host.edit(&mut before, 6).unwrap();
    host.project.merge_remote(&before, &host.reg).unwrap();

    let user = removed.project.user();
    let name = Some("Kim".to_owned());
    let cases = [
        (user, AdmitError::Removed(removed.id)),
        (writer, AdmitError::Wrote { name }),
    ];
    for (user, error) in cases {
        let sam = || "Sam".to_owned();
        let (admission, project) = (&mut host.admission, &host.project);
        let asked = admission.admit(project, user, sam(), Access::View);
        assert_eq!(asked, Err(error));
        let id = admission.replace(project, user, sam(), Access::Edit);
        let id = id.unwrap();
        assert_eq!(admission.participant(id).unwrap().user, user);
        let asked = admission.admit(project, user, sam(), Access::View);
        assert_eq!(asked, Err(AdmitError::Taken(id)));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_removed_guest_admitted_again_gets_a_new_key_and_keeps_what_was_accepted() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    host.edit(&mut guest.project, 5).unwrap();
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
    host.edit(&mut guest.project, 6).unwrap();
    let old = host.admission.grant(guest.id).unwrap();
    host.admission.remove(guest.id);
    let removed = host.admission.grant(guest.id).unwrap();
    assert!(removed.removed && removed.access == Access::View);
    host.admission.set_access(guest.id, Access::Edit);
    let late = guest.project.log().last().unwrap().clone();
    assert_eq!(host.judge(&mut guest, &late), refused(Denial::Removed));

    let user = guest.project.user();
    let again = host
        .admission
        .replace(&host.project, user, "Alex".into(), Access::Edit);
    let again = again.unwrap();
    assert_ne!(again, guest.id);
    assert_ne!(host.admission.grant(again).unwrap().key, old.key);
    guest.id = again;
    guest.judged = Judged::default();
    let log: Vec<LogEntry> = guest.project.log().to_vec();
    for entry in &log[..log.len() - 1] {
        assert_eq!(host.judge(&mut guest, entry), Verdict::Take, "held already");
    }
    assert_eq!(host.judge(&mut guest, &late), refused(Denial::NotYours));
    let work = BTreeMap::from([(late.key(), Denial::NotYours)]);
    let work = guest.project.refused_work(&work).unwrap();
    guest.project.drop_refused(&work).unwrap();
    host.grant(&mut guest);
    host.edit(&mut guest.project, 7).unwrap();
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
    assert_eq!(host.shown(&host.project, BranchId::main()), 7);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_guest_who_lost_their_secret_gets_their_place_back_once_the_host_confirms_it() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    host.edit(&mut guest.project, 5).unwrap();
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
    let (old, user) = (guest.id, guest.project.user());
    let key = host.admission.grant(old).unwrap().key;
    let admit = |host: &mut Host, access| {
        let name = "Alex".to_owned();
        host.admission.admit(&host.project, user, name, access)
    };
    assert_eq!(admit(&mut host, Access::Edit), Err(AdmitError::Taken(old)));

    let own = Access::OwnBranch(host.tall);
    let new = host
        .admission
        .replace(&host.project, user, "Alex".into(), own);
    let new = new.unwrap();
    assert_ne!(new, old);
    let before = host.admission.participant(old).unwrap();
    assert!(before.is_removed() && before.is_replaced());
    let now = host.admission.participant(new).unwrap();
    assert!(!now.is_removed() && now.user == user);
    assert_eq!(
        now.access(),
        own,
        "the access given now, not the one before"
    );
    assert_eq!(admit(&mut host, own), Err(AdmitError::Taken(new)));

    let held = guest.project.log().last().unwrap().clone();
    guest.id = new;
    guest.judged = Judged::default();
    assert_eq!(host.judge(&mut guest, &held), Verdict::Take, "held already");
    let session = key.session(host.project.uuid(), host.tall);
    let start = LogPayload::NewSession {
        user,
        branch: host.tall,
        root: None,
        name: None,
    };
    let start = entry(&host.project, session, None, start);
    assert_eq!(host.judge(&mut guest, &start), refused(Denial::NotYours));
    guest.id = old;
    assert_eq!(host.judge(&mut guest, &start), refused(Denial::Removed));

    guest.id = new;
    guest.judged = Judged::default();
    host.grant(&mut guest);
    guest.project.open_branch(host.tall);
    host.edit(&mut guest.project, 7).unwrap();
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
}

#[wasm_bindgen_test(unsupported = test)]
fn the_host_and_the_guest_keep_the_admission_over_a_restart() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::OwnBranch(host.tall));
    guest.project.open_branch(host.tall);
    host.edit(&mut guest.project, 5).unwrap();
    let bytes = host.admission.to_bytes().unwrap();
    let read = Admission::from_bytes(&bytes, &host.project, &host.reg).unwrap();
    assert_eq!(read, host.admission);
    assert!(Admission::from_bytes(&bytes, &Project::new(), &host.reg).is_err());
    host.admission = read;

    let log = guest.project.to_bytes(&host.reg).unwrap();
    let beside = guest.project.viewer_to_bytes(&host.reg).unwrap().unwrap();
    let mut reopened = Project::from_bytes(&log, &host.reg).unwrap();
    reopened.set_user(guest.project.user(), None);
    reopened.read_viewer(&beside, &host.reg).unwrap();
    assert_eq!(reopened.access(), Access::OwnBranch(host.tall));
    guest.project = reopened;
    guest.project.open_branch(host.tall);
    host.edit(&mut guest.project, 6).unwrap();
    assert_eq!(host.submit(&mut guest), BTreeMap::new());
    assert_eq!(host.shown(&host.project, host.tall), 6);
}

/// The key of an editor shows in no log of a developer.
#[wasm_bindgen_test(unsupported = test)]
fn the_session_key_is_not_printed() {
    let mut host = Host::new();
    let guest = host.admit(Access::View);
    let grant: Grant = host.admission.grant(guest.id).unwrap();
    assert!(format!("{grant:?}").contains("key: SessionKey,"));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_gets_a_name_nobody_has() {
    let name = |taken: &[&str]| RefusedWork::copy_name("Workshop", |name| taken.contains(&name));
    assert_eq!(name(&[]), "Workshop (offline copy)");
    let taken = ["Workshop (offline copy)", "Workshop (offline copy 2)"];
    assert_eq!(name(&taken), "Workshop (offline copy 3)");
}

#[wasm_bindgen_test(unsupported = test)]
fn offline_work_keeps_the_history_of_other_writers_and_confirmed_changes() {
    let mut host = Host::new();
    let mut guest = host.admit(Access::Edit);
    let before = guest.project.log_len();
    host.edit(&mut guest.project, 1).unwrap();
    host.edit(&mut guest.project, 2).unwrap();
    assert!(host.submit(&mut guest).is_empty());
    let missing: Vec<_> = guest.project.log()[before..]
        .iter()
        .map(LogEntry::key)
        .collect();
    // An answer for the newest alone protects the full chain of earlier edits.
    assert!(guest
        .project
        .offline_work(missing.iter().copied().take(missing.len() - 1))
        .is_none());
    host.edit_as_host(3);
    let mut deferred = guest.project.fork_replica(guest.project.user());
    deferred.defer_arrivals(true);
    deferred.receive(host.project.log(), &host.reg);
    assert!(deferred.waiting().next().is_some());
    assert!(deferred.offline_work(missing.iter().copied()).is_none());
    guest.project.receive(host.project.log(), &host.reg);
    // Even with every receipt lost, the host's edit still names the guest's.
    assert!(guest
        .project
        .offline_work(missing.iter().copied())
        .is_none());
    host.edit(&mut guest.project, 4).unwrap();
    let last = guest.project.log().last().unwrap().key();
    let work = guest
        .project
        .offline_work(missing.into_iter().chain([last]))
        .unwrap();
    assert_eq!(work.refused().keys().copied().collect::<Vec<_>>(), [last]);
    assert_eq!(host.shown(work.copy(), BranchId::main()), 4);
    guest.project.drop_refused(&work).unwrap();
    assert_eq!(keys(&guest.project), keys(&host.project));
    assert_eq!(host.shown(&guest.project, BranchId::main()), 3);
}
