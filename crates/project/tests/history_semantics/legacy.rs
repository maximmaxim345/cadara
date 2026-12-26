//! Entries written before the new fields: they keep today's rules and are exposed only with the
//! entries before them in their session, and a log whose old sessions skip clocks opens and is
//! reported at upgrade. Spec section 10, examples 25 to 28.

use crate::minimal_test_module::MinimalTestModule;
use crate::prototype::entry::{Cut, Entry};
use crate::prototype::legacy::{self, NUM, TX, USER_TX};
use crate::prototype::log::Log;
use crate::prototype::{send, sync_all, Peer, MAIN};
use crate::support::{assert_converged, depth, depth_on_main, permutations, Rng, DEPTH, E1, PART};
use module::{DataSection, Module};
use project::{BranchId, ChangeBuilder, DataId, ModuleRegistry, Path, Project, UserId};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::collections::BTreeMap;
use wasm_bindgen_test::wasm_bindgen_test;

fn id<T: serde::Serialize>(value: T) -> String {
    serde_json::to_value(value)
        .expect("serializes")
        .as_str()
        .expect("an id is a string")
        .to_string()
}

/// Random edits, Undo, Redo, branch switches, merges and replica unions on real projects.
fn real_replicas(
    rng: &mut Rng,
    reg: &ModuleRegistry,
) -> (Vec<Project>, Vec<DataId>, Vec<BranchId>) {
    let mut origin = Project::new();
    origin.write_as_version_1(true);
    let mut cb = ChangeBuilder::from(&origin);
    let view = origin.create_view(reg).expect("registered");
    let d1 = view
        .create_document::<MinimalTestModule>(&mut cb, "/d1".try_into().expect("a path"))
        .primary;
    let d2 = view
        .create_document::<MinimalTestModule>(&mut cb, "/d2".try_into().expect("a path"))
        .primary;
    origin.apply_changes(cb, reg).expect("applies");
    let data = vec![d1, d2];
    let branches = vec![BranchId::main(), BranchId::new(), BranchId::new()];
    let mut replicas: Vec<Project> = (0..3).map(|_| origin.fork_replica(UserId::new())).collect();

    for _ in 0..40 {
        let i = rng.below(3);
        let d = data[rng.below(2)];
        match rng.below(10) {
            0..=2 => {
                let p = &mut replicas[i];
                let mut cb = ChangeBuilder::from(&*p);
                let view = p.create_view(reg).expect("registered");
                let Some(target) = view.open_data_by_id::<MinimalTestModule>(d) else {
                    continue;
                };
                #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
                target.apply_persistent(rng.below(100) as i32, &mut cb);
                if rng.chance(50) {
                    p.apply_changes_in(cb, d, reg).expect("applies");
                } else {
                    p.apply_changes(cb, reg).expect("applies");
                }
            }
            3 => replicas[i].undo(),
            4 => replicas[i].undo_in(d),
            5 => replicas[i].redo(),
            6 => replicas[i].redo_in(d),
            7 => replicas[i].switch_branch(branches[rng.below(3)]),
            8 => {
                let into = replicas[i].current_branch();
                replicas[i].merge_branch(branches[rng.below(3)], into);
            }
            _ => {
                let j = (i + 1 + rng.below(2)) % 3;
                let other = replicas[j].fork_replica(UserId::local());
                replicas[i].merge_remote(&other, reg).expect("one project");
            }
        }
    }
    (replicas, data, branches)
}

#[wasm_bindgen_test(unsupported = test)]
fn logs_written_before_the_new_fields_replay_as_today() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        let (replicas, data, branches) = real_replicas(&mut rng, &reg);
        for p in &replicas {
            let mut log = Log::default();
            for e in legacy::entries(p, &reg) {
                log.insert(e);
            }
            let max = log.full_cut().0.values().copied().max().unwrap_or(0);
            for as_of in [u64::MAX, max / 3, max / 2, max.saturating_sub(2)] {
                let mut cut = Cut::default();
                for e in log.entries().filter(|e| e.key.clock <= as_of) {
                    cut.insert(&e.key);
                }
                for &b in &branches {
                    let real = p.create_view_at(&reg, b, as_of).expect("registered");
                    let proto = log.state(&id(b), &cut);
                    for &d in &data {
                        let want = real
                            .open_data_by_id::<MinimalTestModule>(d)
                            .map(|v| i64::from(v.persistent.num));
                        let got = proto
                            .data
                            .get(&id(d))
                            .map(|_| proto.number(&id(d), NUM).unwrap_or(0));
                        assert_eq!(got, want, "seed {seed}, branch {b:?}, as of {as_of}");
                    }
                }
            }
        }
    }
}

const WIDTH: &str = "width";

/// A writes as a build before the new fields: (0,A) its session, (1,A) the part, (2,A) 5 mm,
/// (3,A) 8 mm, (4,A) the width. Returns A and the key of 8 mm.
fn old_writer() -> (Peer, Vec<Entry>) {
    let mut a = Peer::new("A");
    a.legacy = true;
    a.create_part(PART, E1);
    a.set_num(E1, DEPTH, 5);
    a.set_num(E1, DEPTH, 8);
    a.set_num(E1, WIDTH, 30);
    let entries = a.entries();
    assert_eq!(
        entries.iter().map(|e| e.key.clock).collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4]
    );
    (a, entries)
}

#[wasm_bindgen_test(unsupported = test)]
fn an_old_entry_waits_for_the_entries_before_it_in_its_session() {
    let (mut a, entries) = old_writer();
    let mut b = Peer::new("B");
    let gap: Vec<Entry> = entries
        .iter()
        .filter(|e| e.key.clock != 3)
        .cloned()
        .collect();
    b.receive(&gap);
    assert_eq!(b.held(), 1, "(4,A) waits for (3,A)");
    assert_eq!(depth_on_main(&b), Some(5));
    assert_eq!(b.num(MAIN, E1, WIDTH), None);
    b.pin("pin", E1, MAIN);
    b.duplicate(PART, "Copy", "/Copy");
    b.fork("detail");
    b.switch(MAIN);

    b.receive(&entries[3..4]);
    assert_eq!(b.held(), 0);
    assert_eq!(depth_on_main(&b), Some(8));
    assert_eq!(b.num(MAIN, E1, WIDTH), Some(30));
    assert_eq!(
        b.num(MAIN, "pin", DEPTH),
        Some(5),
        "the pin keeps the history it took"
    );
    assert_eq!(b.num(MAIN, "pin", WIDTH), None);
    assert_eq!(b.num(MAIN, "e1@Copy", DEPTH), Some(5), "so does the copy");
    assert_eq!(depth(&b, "detail"), Some(5), "and the fork");

    assert!(a.upgrade().is_empty(), "an old build wrote it");
    let mut c = Peer::new("C");
    let mut all = b.entries();
    all.reverse();
    c.receive(&all);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn an_old_session_waits_whole_for_its_first_entry() {
    let (_, entries) = old_writer();
    let mut b = Peer::new("B");
    b.receive(&entries[1..]);
    assert_eq!(b.held(), 4);
    assert_eq!(b.log().len(), 0);
    b.receive(&entries[..1]);
    assert_eq!(b.held(), 0);
    assert_eq!(depth_on_main(&b), Some(8));
}

#[wasm_bindgen_test(unsupported = test)]
fn every_order_of_old_entries_exposes_only_whole_session_prefixes() {
    let (a, entries) = old_writer();
    let want = a.snapshot();
    for order in permutations(&entries) {
        let mut b = Peer::new("B");
        for e in &order {
            b.receive(std::slice::from_ref(e));
            let clocks: Vec<u64> = b.log().entries().map(|e| e.key.clock).collect();
            let n = u64::try_from(clocks.len()).expect("small");
            assert_eq!(clocks, (0..n).collect::<Vec<_>>(), "{order:?}");
        }
        assert_eq!(b.snapshot(), want);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn an_old_session_with_a_gap_opens_and_is_held_back_only_from_sharing() {
    // A log no build wrote but the format 1 API can: an old session whose clocks skip, as
    // `merge_remote` followed by an edit leaves one.
    let mut a = Peer::new("A");
    a.legacy = true;
    a.create_part(PART, E1);
    a.set_num(E1, DEPTH, 5);
    let mut other = a.copy_project("O");
    other.tick_to(10);
    send(&other, &mut a);
    let k8 = a.set_num(E1, DEPTH, 8);
    assert_eq!(a.upgrade(), vec!["A".to_string()], "the upgrade reports it");
    let k9 = a.set_num(E1, DEPTH, 9);
    assert_eq!(
        depth_on_main(&a),
        Some(9),
        "and the device keeps working on it"
    );

    let mut b = Peer::new("B");
    sync_all(&mut [&mut a, &mut b]);
    let waiting = b.waiting();
    assert!(
        waiting.contains(&k8) && waiting.contains(&k9) && waiting.len() == 3,
        "a peer holds what follows the gap aside, the new session's start too, and reports it: \
         {waiting:?}"
    );
    assert_eq!(depth_on_main(&b), Some(5));

    let (mut ok, _) = old_writer();
    assert!(ok.upgrade().is_empty());
}

#[wasm_bindgen_test(unsupported = test)]
fn old_copies_edited_apart_and_upgraded_raise_no_item() {
    let (mut a, _) = old_writer();
    let mut b = a.copy_project("B");
    let mut b2 = a.copy_project("B2");
    b.set_num(E1, DEPTH, 12);
    let k20 = b2.set_num(E1, DEPTH, 20);
    a.set_num(E1, DEPTH, 9);
    assert!(a.upgrade().is_empty(), "an old build wrote it");
    assert!(b.upgrade().is_empty(), "an old build wrote it");
    let mut c = Peer::new("C");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert!(c.items(MAIN).is_empty(), "old writes never compete");

    let new = a.set_num(E1, DEPTH, 7);
    assert!(b2.upgrade().is_empty(), "an old build wrote it");
    sync_all(&mut [&mut a, &mut b, &mut b2, &mut c]);
    assert_converged(&[&a, &b, &b2, &c]);
    assert!(
        !a.log().history(&new).contains(&k20),
        "A wrote 7 mm without B2's old 20 mm"
    );
    assert!(
        c.items(MAIN).is_empty(),
        "a new write competes with no old one, also one its writer had not received"
    );
}

/// A transaction of a module this test does not have, kept as its JSON.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Recorded(String);

impl Serialize for Recorded {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let json: Json = serde_json::from_str(&self.0).map_err(serde::ser::Error::custom)?;
        json.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Recorded {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self(Json::deserialize(d)?.to_string()))
    }
}

/// Every transaction applied to a data, in order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Records(Vec<String>);

impl DataSection for Records {
    type Args = Recorded;

    fn apply(&mut self, args: Recorded) {
        self.0.push(args.0);
    }

    fn undo_history_name(_: &Recorded) -> String {
        String::new()
    }
}

/// A module under a real module's id that records what replay applies to its data.
macro_rules! recorder {
    ($name:ident, $uuid:literal) => {
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        struct $name;

        impl Module for $name {
            type PersistentData = Records;
            type PersistentUserData = Records;
            type SessionData = Records;
            type SharedData = Records;

            fn name() -> String {
                stringify!($name).to_string()
            }

            fn uuid() -> uuid::Uuid {
                uuid::Uuid::parse_str($uuid).expect("a module id")
            }

            // Above every version a baseline was saved at, or loading refuses it as newer.
            fn version() -> u32 {
                100
            }
        }
    };
}

recorder!(Modeling, "04d338d9-b7a9-4f5a-b04d-724466f4058f");
recorder!(Assembly, "bcff03ea-ea75-4f8f-9c7b-8f4129968a03");

fn u16_at(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    usize::try_from(u32::from_le_bytes(
        bytes[at..at + 4].try_into().expect("four bytes"),
    ))
    .expect("fits")
}

/// The `project.log` a `.cadara` archive stores uncompressed, found through its central directory.
fn project_log(zip: &[u8]) -> &[u8] {
    let end = (0..zip.len() - 3)
        .rev()
        .find(|&i| zip[i..i + 4] == *b"PK\x05\x06")
        .expect("an end of central directory");
    let mut at = u32_at(zip, end + 16);
    for _ in 0..u16_at(zip, end + 10) {
        assert_eq!(&zip[at..at + 4], b"PK\x01\x02", "a central directory entry");
        let size = u32_at(zip, at + 20);
        let name_len = u16_at(zip, at + 28);
        let skip = name_len + u16_at(zip, at + 30) + u16_at(zip, at + 32);
        let local = u32_at(zip, at + 42);
        if &zip[at + 46..at + 46 + name_len] == b"project.log" {
            assert_eq!(u16_at(zip, at + 10), 0, "project.log is stored");
            let data = local + 30 + u16_at(zip, local + 26) + u16_at(zip, local + 28);
            return &zip[data..data + size];
        }
        at += 46 + skip;
    }
    panic!("the archive holds no project.log");
}

/// The baseline projects of `crates/cadara/tests/data/baselines` that builds of format version 1
/// wrote, read at build time so the web run has them too.
macro_rules! baselines {
    ($($name:literal),* $(,)?) => {
        const BASELINES: &[(&str, &[u8])] = &[$((
            $name,
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../cadara/tests/data/baselines/",
                $name,
                ".cadara"
            )),
        )),*];
    };
}

baselines!(
    "Drybox-1",
    "Drybox",
    "coil",
    "combine-gap",
    "copies-of-copies",
    "datum-axes",
    "datum-planes",
    "delete-face",
    "door-on-two-hinges",
    "draft",
    "example-desk-lamp",
    "example",
    "four-bar",
    "holes",
    "joint-conflict",
    "offset-face",
    "thicken",
    "pin-in-hole",
    "polygons",
    "settled-angle",
    "settled-sketch",
    "shared-copy-ids",
    "sketch-fillets",
    "sketch-offset",
    "slider-crank",
    "step-assembly-replaced",
    "step-assembly",
    "step-import",
    "step-import-mirrored",
    "step-replaced",
    "sweep-chain",
    "taper",
    "tester-a",
    "tester-b-limits",
    "tester-b",
    "rib",
    "contour-flange",
    "flange",
    "convert-to-sheet",
);

/// Every baseline of format version 1 is read. Those of version 2 replay in `crates/replay-check`,
/// and `merged-peers` holds entries the prototype reads as new ones, which
/// `crates/modules/tests/merged_baseline.rs` checks.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn every_baseline_is_read() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../cadara/tests/data/baselines");
    let mut files: Vec<String> = std::fs::read_dir(&dir)
        .expect("the baselines are listed")
        .map(|e| e.expect("an entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "cadara"))
        .filter(|p| {
            project_log(&std::fs::read(p).expect("the baseline is readable"))
                .starts_with(b"CADARA\x01\x00")
        })
        .filter_map(|p| Some(p.file_stem()?.to_str()?.to_owned()))
        .collect();
    files.sort();
    let mut listed: Vec<String> = BASELINES.iter().map(|(n, _)| (*n).to_owned()).collect();
    listed.sort();
    assert_eq!(files, listed, "add new baselines to `baselines!`");
}

#[wasm_bindgen_test(unsupported = test)]
fn real_projects_replay_as_today() {
    let mut reg = ModuleRegistry::new();
    reg.register::<Modeling>();
    reg.register::<Assembly>();
    let main = id(BranchId::main());
    let (mut user_states, mut undos) = (0, 0);
    for (file, zip) in BASELINES {
        let bytes = project_log(zip);
        let real = Project::from_bytes(bytes, &reg).expect("opens");
        let entries = legacy::entries_of_body(&project::format::decode(bytes).expect("decodes"));
        let mut log = Log::default();
        for e in entries {
            user_states +=
                usize::from(matches!(e.payload, crate::prototype::Payload::UserState(_)));
            undos += usize::from(matches!(e.payload, crate::prototype::Payload::Undo));
            log.insert(e);
        }
        assert!(
            log.gapped_old_sessions().is_empty(),
            "{file:?} passes the upgrade check"
        );
        let max = log.full_cut().0.values().copied().max().unwrap_or(0);
        for as_of in [
            u64::MAX,
            max / 4,
            max / 2,
            max * 3 / 4,
            max.saturating_sub(2),
        ] {
            let mut cut = Cut::default();
            for e in log.entries().filter(|e| e.key.clock <= as_of) {
                cut.insert(&e.key);
            }
            let view = real
                .create_view_at(&reg, BranchId::main(), as_of)
                .expect("registered");
            let proto = log.state(&main, &cut);
            let at = format!("{file}, as of {as_of}");
            let want: BTreeMap<String, (String, String, Vec<String>)> = view
                .documents()
                .map(|d| {
                    let data = d.data().iter().map(|x| id(*x)).collect();
                    (id(d.id), (d.name().into_owned(), id(d.primary()), data))
                })
                .collect();
            let got: BTreeMap<String, (String, String, Vec<String>)> = proto
                .documents
                .iter()
                .map(|(k, d)| {
                    let name = d.name.clone().unwrap_or_else(|| {
                        Path::new(d.path.clone())
                            .expect("a path")
                            .get_name()
                            .into_owned()
                    });
                    (k.clone(), (name, d.primary.clone(), d.data.clone()))
                })
                .collect();
            assert_eq!(got, want, "{at}");
            for (k, d) in &proto.data {
                let data: DataId = serde_json::from_value(Json::String(k.clone())).expect("an id");
                let real = match d.module.as_str() {
                    "04d338d9-b7a9-4f5a-b04d-724466f4058f" => view
                        .open_data_by_id::<Modeling>(data)
                        .map(|v| (v.persistent.0.clone(), v.persistent_user.0.clone())),
                    _ => view
                        .open_data_by_id::<Assembly>(data)
                        .map(|v| (v.persistent.0.clone(), v.persistent_user.0.clone())),
                };
                let text = |v: Option<&crate::prototype::Value>| match v {
                    Some(crate::prototype::Value::Text(t)) => {
                        t.split('\n').map(str::to_string).collect()
                    }
                    _ => Vec::new(),
                };
                let local = id(UserId::local());
                assert_eq!(local, crate::prototype::entry::LOCAL);
                let got = (
                    text(d.fields.get(TX)),
                    text(d.user_view(&local).get(USER_TX)),
                );
                assert_eq!(Some(got), real, "{at}, data {k}");
            }
        }
    }
    assert!(
        user_states > 0 && undos > 0,
        "the baselines hold user state and Undo"
    );
}
