//! Files of format version 1 open as version 2 (`docs/specs/saved-format.md` section 14.12):
//! every entry stays as it was written, the body loses its branch and its clock, a session with a
//! gap is reported once, and two copies upgraded on their own merge. A build of version 1 refuses
//! a file of version 2.

#[path = "common/minimal_test_module.rs"]
mod minimal_test_module;

use minimal_test_module::MinimalTestModule;
use project::fixed::{BRANCHES_MODULE, BRANCH_LIST};
use project::{
    format, BranchId, BranchListArgs, BranchesModule, Change, ChangeBuilder, DataId, DocumentId,
    LoadReport, LogEntry, LogPayload, ModuleRegistry, OpenBranchArgs, Project, ProjectSource,
    UserId, FORKS_SCOPE,
};
use serde_json::Value;
use wasm_bindgen_test::wasm_bindgen_test;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

/// A project written as a build of version 1 writes it: a document, an edit and user state.
fn version_1_project(reg: &ModuleRegistry) -> (Project, DataId) {
    let mut project = Project::new();
    project.write_as_version_1(true);
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let data = *view
        .create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap())
        .primary_data::<MinimalTestModule>();
    project.apply_changes(cb, reg).unwrap();
    edit(&mut project, reg, data, 5);
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent_user(7, &mut cb);
    project.apply_user_state(cb, reg).unwrap();
    (project, data)
}

fn edit(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(num, &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

/// The body of `bytes`.
fn body(bytes: &[u8]) -> Value {
    serde_json::from_slice(&format::decode(bytes).unwrap()).unwrap()
}

/// `body` as a file of format version 1, with the open branch `branch` and the clock of the next
/// entry in the body.
fn version_1_file(mut body: Value, branch: BranchId) -> Vec<u8> {
    body["branch"] = serde_json::to_value(branch).unwrap();
    let last = body["log"].as_array().unwrap().last();
    body["lamport_clock"] = last
        .map_or(0, |e| e["lamport"].as_u64().unwrap() + 1)
        .into();
    let mut out = b"CADARA".to_vec();
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend(format::deflate(&serde_json::to_vec(&body).unwrap()));
    out
}

fn body_of_version_1(file: &[u8]) -> Value {
    serde_json::from_slice(&format::inflate(&file[8..]).unwrap()).unwrap()
}

/// What a build of format version 1 did with the prefix of a file (`format::decode` at
/// 82af25835): versions above its own are refused before the body is read.
fn version_1_check(bytes: &[u8]) -> Result<(), &'static str> {
    const VERSION_1: u16 = 1;
    let (prefix, _) = bytes.split_at_checked(8).ok_or("not a CADara file")?;
    if &prefix[..6] != b"CADARA" {
        return Err("not a CADara file");
    }
    let version = u16::from_le_bytes([prefix[6], prefix[7]]);
    if version == 0 {
        return Err("not a CADara file");
    }
    if version > VERSION_1 {
        return Err("saved by a newer CADara");
    }
    Ok(())
}

fn num(project: &Project, reg: &ModuleRegistry, data: DataId) -> (i32, i32) {
    let view = project.create_view(reg).unwrap();
    let d = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    (d.persistent.num, d.persistent_user.num)
}

fn entries(body: &Value) -> Vec<String> {
    body["log"]
        .as_array()
        .unwrap()
        .iter()
        .map(Value::to_string)
        .collect()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_version_1_file_opens_with_every_entry_as_written() {
    let reg = registry();
    let (project, data) = version_1_project(&reg);
    let old = body(&project.to_bytes(&reg).unwrap());
    let file = version_1_file(old.clone(), BranchId::main());
    let loaded = Project::from_bytes(&file, &reg).unwrap();
    assert!(loaded.load_reports().is_empty());
    assert_eq!(num(&loaded, &reg, data), (5, 7));
    let saved = loaded.to_bytes(&reg).unwrap();
    assert_eq!(&saved[..8], b"CADARA\x02\x00");
    let new = body(&saved);
    assert!(new.get("branch").is_none(), "the body holds no branch");
    assert!(new.get("lamport_clock").is_none(), "nor a clock");
    assert_eq!(entries(&new), entries(&old), "every entry stays as written");
}

#[wasm_bindgen_test(unsupported = test)]
fn the_first_entry_after_the_upgrade_names_the_old_heads_and_records_the_root() {
    let reg = registry();
    let (project, data) = version_1_project(&reg);
    let file = version_1_file(body(&project.to_bytes(&reg).unwrap()), BranchId::main());
    let mut loaded = Project::from_bytes(&file, &reg).unwrap();
    let heads = loaded.heads();
    assert_eq!(heads.len(), 1, "one session of version 1 has one head");
    edit(&mut loaded, &reg, data, 6);
    let log = loaded.log();
    let start = &log[log.len() - 2];
    let LogPayload::NewSession { root, .. } = start.payload() else {
        panic!("the upgrade starts a session");
    };
    assert_eq!(*root, Some(loaded.uuid()), "the root is the project id");
    assert_eq!(start.seen(), Some(heads.as_slice()));
    let edit = &log[log.len() - 1];
    assert_eq!(edit.seen(), Some([start.key()].as_slice()));
    assert_eq!(num(&loaded, &reg, data), (6, 7));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_version_1_file_on_another_branch_opens_on_main() {
    let reg = registry();
    let (project, data) = version_1_project(&reg);
    let file = version_1_file(body(&project.to_bytes(&reg).unwrap()), BranchId::new());
    let loaded = Project::from_bytes(&file, &reg).unwrap();
    assert_eq!(loaded.current_branch(), BranchId::main());
    assert_eq!(num(&loaded, &reg, data), (5, 7));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_version_1_file_with_an_empty_log_opens_and_records_its_root_first() {
    let reg = registry();
    let project = Project::new();
    let file = version_1_file(body(&project.to_bytes(&reg).unwrap()), BranchId::main());
    let mut loaded = Project::from_bytes(&file, &reg).unwrap();
    assert!(loaded.log().is_empty());
    assert!(loaded.load_reports().is_empty());
    assert_eq!(loaded.uuid(), project.uuid());
    let session = loaded.start_session().unwrap();
    let start = &loaded.log()[0];
    assert_eq!(start.key().session, session);
    assert_eq!(start.seen(), Some([].as_slice()));
    assert!(matches!(
        start.payload(),
        LogPayload::NewSession { root: Some(root), .. } if *root == project.uuid()
    ));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_version_1_session_with_a_gap_is_reported_once_and_the_file_opens() {
    let reg = registry();
    let (project, data) = version_1_project(&reg);
    let mut old = body(&project.to_bytes(&reg).unwrap());
    // A clock skipped inside the session, as no build of version 1 wrote but a damaged copy may
    // hold.
    let log = old["log"].as_array_mut().unwrap();
    let last = log.last_mut().unwrap();
    last["lamport"] = (last["lamport"].as_u64().unwrap() + 3).into();
    let file = version_1_file(old, BranchId::main());
    let loaded = Project::from_bytes(&file, &reg).unwrap();
    let session = loaded.log()[0].key().session;
    assert_eq!(loaded.load_reports(), [LoadReport::GappedSession(session)]);
    assert_eq!(num(&loaded, &reg, data), (5, 7));
    let again = Project::from_bytes(&loaded.to_bytes(&reg).unwrap(), &reg).unwrap();
    assert_eq!(again.load_reports(), loaded.load_reports());
}

/// The clock a body of version 1 stores can only disagree with its log, so it is not read.
#[wasm_bindgen_test(unsupported = test)]
fn the_clock_of_the_next_entry_comes_from_the_log() {
    let reg = registry();
    let (project, data) = version_1_project(&reg);
    let old = body(&project.to_bytes(&reg).unwrap());
    let next = project.log().last().unwrap().key().lamport + 1;
    for stored in [0, 1 << 53, u64::MAX] {
        let mut file = version_1_file(old.clone(), BranchId::main());
        let mut body = body_of_version_1(&file);
        body["lamport_clock"] = stored.into();
        file.truncate(8);
        file.extend(format::deflate(&serde_json::to_vec(&body).unwrap()));
        let mut loaded = Project::from_bytes(&file, &reg).unwrap();
        edit(&mut loaded, &reg, data, 6);
        let clocks: Vec<u64> = loaded.log().iter().map(|e| e.key().lamport).collect();
        assert_eq!(clocks[clocks.len() - 2..], [next, next + 1]);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn two_copies_upgraded_on_their_own_keep_equal_old_entries_and_merge() {
    let reg = registry();
    let (project, data) = version_1_project(&reg);
    let old = body(&project.to_bytes(&reg).unwrap());
    let file = version_1_file(old.clone(), BranchId::main());
    let mut a = Project::from_bytes(&file, &reg).unwrap();
    let mut b = Project::from_bytes(&file, &reg).unwrap();
    b.set_user(UserId::new(), Some("B".into()));
    edit(&mut a, &reg, data, 8);
    edit(&mut b, &reg, data, 9);
    for p in [&a, &b] {
        let saved = body(&p.to_bytes(&reg).unwrap());
        let n = entries(&old).len();
        assert_eq!(
            entries(&saved)[..n],
            entries(&old)[..],
            "old entries keep their bytes"
        );
    }
    let copy_of_b = b.fork_replica(b.user());
    b.merge_remote(&a, &reg).unwrap();
    a.merge_remote(&copy_of_b, &reg).unwrap();
    let sorted = |p: &Project| {
        let mut log: Vec<String> = p
            .log()
            .iter()
            .map(|e: &LogEntry| serde_json::to_string(e).unwrap())
            .collect();
        log.sort();
        log
    };
    assert_eq!(sorted(&a), sorted(&b));
    assert!(a.waiting().next().is_none() && b.waiting().next().is_none());
    assert!(a.refused().is_empty() && b.refused().is_empty());
    let (an, bn) = (num(&a, &reg, data).0, num(&b, &reg, data).0);
    assert_eq!(an, bn, "both show the same value");
    let items = a.review_items(&reg, BranchId::main()).unwrap();
    assert!(
        items.is_empty(),
        "a module without field writes opens no item"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_build_of_version_1_refuses_a_file_of_version_2() {
    let reg = registry();
    let (project, _) = version_1_project(&reg);
    let v1 = version_1_file(body(&project.to_bytes(&reg).unwrap()), BranchId::main());
    assert_eq!(version_1_check(&v1), Ok(()));
    let v2 = project.to_bytes(&reg).unwrap();
    assert_eq!(version_1_check(&v2), Err("saved by a newer CADara"));
    let mut v3 = v2;
    v3[6] = 3;
    assert!(matches!(
        Project::from_bytes(&v3, &reg),
        Err(project::FromBytesError::Decode(
            format::DecodeError::NewerFormat
        ))
    ));
}

fn fixture_path() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/format-2/project.cadara")
}

/// A project of both versions: entries written before the upgrade, then a session of version 2
/// with an edit, a fork onto a branch with its line in the branch list, an edit there and an
/// import back into Main, and a copy of the document.
fn fixture(reg: &ModuleRegistry) -> Project {
    let (project, data) = version_1_project(reg);
    let file = version_1_file(body(&project.to_bytes(reg).unwrap()), BranchId::main());
    let mut p = Project::from_bytes(&file, reg).unwrap();
    p.set_user(
        UserId::from_uuid(uuid::uuid!("05e70000-0000-4000-8000-000000000001")),
        Some("Tester".into()),
    );
    edit(&mut p, reg, data, 6);
    let detail = BranchId::from_uuid(uuid::uuid!("b7a40000-0000-4000-8000-000000000001"));
    fork(&mut p, detail, "Detail");
    edit(&mut p, reg, data, 11);
    p.resume_branch(BranchId::main());
    p.merge_branch(detail, BranchId::main());
    let view = p.create_view(reg).unwrap();
    let source = view.documents().next().unwrap().id;
    let copy = Change::DuplicateDocument {
        source,
        branch: BranchId::main(),
        taken: p.heads(),
        document: DocumentId::from_uuid(uuid::Uuid::new_v4()),
        path: "/d copy".try_into().unwrap(),
        data: vec![(data, DataId::from_uuid(uuid::Uuid::new_v4()))],
    };
    write(&mut p, None, LogPayload::Changes(vec![copy]));
    p
}

/// Opens the new branch `branch` from Main: the fork, its line in the branch list and the open
/// branch in user state.
fn fork(project: &mut Project, branch: BranchId, name: &str) {
    let (list, taken) = (project.fixed_id(None, BRANCH_LIST), project.heads());
    project.resume_branch(branch);
    let fork = LogPayload::MergeBranch {
        from: BranchId::main(),
        into: branch,
        taken: Some(taken),
    };
    write(project, Some(FORKS_SCOPE), fork);
    let line = BranchListArgs::AddBranch {
        id: branch,
        name: name.into(),
        parent: BranchId::main(),
    };
    let changes = vec![
        Change::EnsureData {
            id: list,
            module: BRANCHES_MODULE,
            owner: None,
            purpose: BRANCH_LIST.into(),
        },
        Change::new_transaction::<BranchesModule>(list, line),
    ];
    write(project, Some(list), LogPayload::Changes(changes));
    let open = Change::new_user_transaction::<BranchesModule>(list, OpenBranchArgs::Open(branch));
    write(project, None, LogPayload::UserState(vec![open]));
}

/// Writes `payload` in the session of the open branch after everything `project` holds.
fn write(project: &mut Project, scope: Option<DataId>, payload: LogPayload) {
    let session = project.start_session().unwrap();
    let seen = project.heads();
    let entry = serde_json::json!({
        "lamport": seen.last().unwrap().lamport + 1,
        "session": session,
        "wall_clock": 0,
        "scope": scope,
        "seen": seen,
        "payload": payload,
    });
    project.write_unchecked(serde_json::from_value(entry).unwrap());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_version_2_fixture_records_this_build() {
    if std::env::var("CADARA_RECORD").is_ok() {
        let reg = registry();
        let bytes = fixture(&reg).to_bytes(&reg).unwrap();
        std::fs::create_dir_all(fixture_path().parent().unwrap()).unwrap();
        std::fs::write(fixture_path(), bytes).unwrap();
        panic!("Wrote tests/data/format-2/project.cadara, run again without CADARA_RECORD.");
    }
}

/// The fixture of format version 2 opens, shows what it was written to show on both branches,
/// reports nothing and saves back to the same body but for the versions of its modules, for every
/// later build.
#[wasm_bindgen_test(unsupported = test)]
fn the_version_2_fixture_opens_and_saves_back_unchanged() {
    let reg = registry();
    let bytes: &[u8] = include_bytes!("data/format-2/project.cadara");
    assert_eq!(&bytes[..8], b"CADARA\x02\x00");
    let project = Project::from_bytes(bytes, &reg).unwrap();
    assert!(
        project.load_reports().is_empty(),
        "{:?}",
        project.load_reports()
    );
    let body = |bytes: &[u8]| String::from_utf8(format::decode(bytes).unwrap()).unwrap();
    let branches = |version: u32| {
        format!(
            "\"{}\":{version}",
            <BranchesModule as module::Module>::uuid()
        )
    };
    assert_eq!(
        body(&project.to_bytes(&reg).unwrap()),
        body(bytes).replace(&branches(1), &branches(2)),
        "saves back to the same body"
    );
    let view = project.create_view(&reg).unwrap();
    let mut documents: Vec<_> = view
        .documents()
        .map(|d| {
            let num = view
                .open_data_by_id::<MinimalTestModule>(d.primary())
                .unwrap()
                .persistent
                .num;
            (d.path().unwrap().as_str().to_string(), num)
        })
        .collect();
    documents.sort();
    assert_eq!(documents, [("/d".into(), 11), ("/d copy".into(), 11)]);
    let detail = BranchId::from_uuid(uuid::uuid!("b7a40000-0000-4000-8000-000000000001"));
    let list = view
        .open_data_by_id::<BranchesModule>(project.fixed_id(None, BRANCH_LIST))
        .expect("the fork wrote the branch list")
        .persistent;
    assert_eq!(list.name(detail), Some("Detail"));
    assert_eq!(list.name(BranchId::main()), Some("Main"));
    let on_detail = project.create_view_at(&reg, detail, u64::MAX).unwrap();
    assert_eq!(on_detail.documents().count(), 1, "the copy is on Main only");
}

/// A read only copy at any entry of a log of both versions, on either branch, shows what the log
/// cut after that entry shows.
#[wasm_bindgen_test(unsupported = test)]
fn a_copy_at_every_entry_of_the_version_2_fixture_shows_the_log_cut_there() {
    let reg = registry();
    let bytes: &[u8] = include_bytes!("data/format-2/project.cadara");
    let mut project = Project::from_bytes(bytes, &reg).unwrap();
    let detail = BranchId::from_uuid(uuid::uuid!("b7a40000-0000-4000-8000-000000000001"));
    let mut keys: Vec<_> = project.log().iter().map(project::LogEntry::key).collect();
    keys.sort();
    for branch in [BranchId::main(), detail] {
        project.resume_branch(branch);
        for key in &keys {
            let mut cut = body(bytes);
            cut["log"] = project
                .log()
                .iter()
                .filter(|entry| entry.key() <= *key)
                .map(|entry| serde_json::to_value(entry).unwrap())
                .collect();
            let cut =
                Project::from_bytes(&format::encode(&serde_json::to_vec(&cut).unwrap()), &reg)
                    .unwrap();
            let copy = project
                .read_only_at(&reg, Some(*key), project::UserStateAt::Point)
                .unwrap();
            assert_eq!(
                serde_json::to_value(copy.create_view(&reg).unwrap()).unwrap(),
                serde_json::to_value(cut.create_view_at(&reg, branch, u64::MAX).unwrap()).unwrap(),
                "{branch:?} at {key:?}"
            );
        }
    }
}

/// A purpose this build does not know is kept and applies like any other, from a file and from
/// another copy.
#[wasm_bindgen_test(unsupported = test)]
fn an_unknown_purpose_is_kept_and_applies() {
    let reg = registry();
    let base = Project::new();
    let mut project = base.fork_replica(UserId::new());
    let id = project.fixed_id(None, "of a later build");
    let mut cb = ChangeBuilder::from(&project);
    cb.push(project::Change::EnsureData {
        id,
        module: project::ModuleId::from_module::<MinimalTestModule>(),
        owner: None,
        purpose: "of a later build".into(),
    });
    project.apply_changes_in(cb, id, &reg).unwrap();
    edit(&mut project, &reg, id, 5);

    let bytes = project.to_bytes(&reg).unwrap();
    let opened = Project::from_bytes(&bytes, &reg).unwrap();
    assert_eq!(opened.to_bytes(&reg).unwrap(), bytes);
    let mut peer = base.fork_replica(UserId::new());
    peer.merge_remote(&project, &reg).unwrap();
    for project in [opened, peer] {
        let view = project.create_view(&reg).unwrap();
        assert!(view.open_data_by_id::<MinimalTestModule>(id).is_some());
    }
}

/// Fixed ids match the test vectors of `docs/specs/saved-format.md`, so every writer derives the
/// same ids.
#[wasm_bindgen_test(unsupported = test)]
fn fixed_ids_match_the_test_vectors_of_the_spec() {
    use project::fixed::{
        fixed_id, ANNOTATIONS, BRANCH_LIST, MATERIAL_LIBRARY, PROJECT_INFO, RENDER_SETUP,
    };
    let root = uuid::uuid!("7e57da7a-0000-4000-8000-000000000001");
    let document =
        project::DocumentId::from_uuid(uuid::uuid!("da7a0000-0000-4000-8000-000000000003"));
    assert_eq!(
        fixed_id(root, None, BRANCH_LIST).uuid(),
        uuid::uuid!("295306ef-86ca-5e83-803b-fab738ba21d6")
    );
    assert_eq!(
        fixed_id(root, None, MATERIAL_LIBRARY).uuid(),
        uuid::uuid!("7caba12a-a66e-5875-abf5-edce5b0526df")
    );
    assert_eq!(
        fixed_id(root, None, PROJECT_INFO).uuid(),
        uuid::uuid!("b11fe901-0742-50d3-87e1-9c18378dfeef")
    );
    assert_eq!(
        fixed_id(root, Some(document), RENDER_SETUP).uuid(),
        uuid::uuid!("c909eb62-a941-5d72-8c8b-5cf7662571ba")
    );
    assert_eq!(
        fixed_id(root, Some(document), ANNOTATIONS).uuid(),
        uuid::uuid!("f6dbcc70-68ff-57bf-b656-2d81983e8a80")
    );
}

#[wasm_bindgen_test]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn the_id_of_a_project_reads_from_its_log_whatever_version_saved_it() {
    let reg = registry();
    let (project, _) = version_1_project(&reg);
    let bytes = project.to_bytes(&reg).unwrap();
    let id = Some(ProjectSource::uuid(&project));
    assert_eq!(format::project_id(&bytes), id);
    let old = version_1_file(body(&bytes), BranchId::main());
    assert_eq!(format::project_id(&old), id);
    let mut newer = bytes.clone();
    newer[6..8].copy_from_slice(&99_u16.to_le_bytes());
    assert_eq!(format::project_id(&newer), id);
    // The entries behind it may be damaged.
    let mut torn = bytes.clone();
    torn.truncate(bytes.len() * 9 / 10);
    assert_eq!(format::project_id(&torn), id);
    for other in [&b""[..], b"no log", b"CADARA", &format::encode(b"{}")] {
        assert_eq!(format::project_id(other), None);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn an_inflated_body_must_fit_and_reach_the_end_of_its_stream() {
    let json = vec![b' '; 64 * 1024];
    let stream = format::deflate(&json);
    assert_eq!(format::inflate_within(&stream, json.len()).unwrap(), json);
    assert!(format::inflate_within(&stream, json.len() - 1).is_err());
    assert!(format::inflate_within(&format::deflate(&[]), 0)
        .unwrap()
        .is_empty());
    let file = format::encode(&json);
    assert_eq!(format::decode(&file).unwrap(), json);
    assert!(format::decode(&file[..file.len() - 1]).is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn inflation_keeps_the_last_doubling_within_the_buffer_limit() {
    // Scale wasm32's 2^31 - 1 byte capacity down to 2^16 - 1.
    const MAX: usize = (1 << 16) - 1;
    for len in [1 << 15, (1 << 15) + 1, MAX] {
        let body = vec![b'x'; len];
        let read = format::inflate_within(&format::deflate(&body), MAX).unwrap();
        assert_eq!(read, body);
        assert!(
            read.capacity() <= MAX,
            "reserved {} for {len}",
            read.capacity()
        );
    }
    let over = format::deflate(&vec![b'x'; MAX + 1]);
    assert_eq!(
        format::inflate_within(&over, MAX).unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn empty_blocks_do_not_reserve_space_for_a_large_log() {
    let mut stream = format::deflate(b"{}");
    // A series of empty, non-final stored blocks after the two-byte zlib header.
    stream.splice(2..2, [0, 0, 0, 0xff, 0xff].repeat(8192));
    let json = format::inflate(&stream).unwrap();
    assert_eq!(json, b"{}");
    assert!(json.capacity() < stream.len());
}
