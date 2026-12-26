//! The baseline projects of `crates/cadara/tests/data/baselines` replay to the
//! saved data recorded natively, bit for bit on every platform and on the web.
//! Replaying runs the sketch solver for some changes (`settle_plain_expressions`)
//! and recomputes pattern copies, both with `sketch_solver::math`, which gives
//! the same bits everywhere (`docs/specs/saved-format.md` section 13).
//!
//! Each baseline has its record `data/replay/<name>.json`: per data, every
//! field of its persistent data, every item of a list field on its own, and
//! its user data, each as a hash of its JSON with the numbers left out and
//! the list of its `f64` numbers, and the same for the persistent data of
//! each data without a document (the material library, the branch list). A
//! native run with `CADARA_RECORD=1`
//! (`CADARA_RECORD=1 cargo nextest run -p replay-check --test replay`) writes
//! them and then fails, so a recording run never passes. A new baseline needs
//! its record file to exist before it compiles, `{}` will do. The copy of a baseline
//! that `tests/upgrade.rs` upgraded is checked the same way.

use annotations::AnnotationsModule;
use assembly_module::AssemblyModule;
use drawing_module::DrawingModule;
use materials::MaterialsModule;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::ModelingModule;
use render_setup::RenderSetupModule;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io::Read;
use wasm_bindgen_test::wasm_bindgen_test;

mod solves;

/// The replayed data as recorded, and the path of every number it holds by record path.
struct Replay {
    record: Value,
    paths: BTreeMap<String, Vec<String>>,
}

impl Replay {
    /// Adds `value` at `at` as the hash of its JSON without numbers and the list of its numbers.
    fn part(&mut self, at: &str, value: Value) -> Value {
        let mut numbers = Vec::new();
        let mut paths = Vec::new();
        let shape = without_numbers(value, String::new(), &mut numbers, &mut paths);
        self.paths.insert(at.to_owned(), paths);
        serde_json::json!({ "shape": hash(&shape), "numbers": numbers })
    }

    /// Adds every field of `data` at `at`, a list field item by item.
    fn fields(&mut self, at: &str, data: &impl Serialize) -> Value {
        let Value::Object(fields) = serde_json::to_value(data).expect("saved data serializes")
        else {
            panic!("{at} serializes as a map");
        };
        fields
            .into_iter()
            .map(|(key, field)| {
                let at = format!("{at}.{key}");
                let field = match field {
                    Value::Array(items) => items
                        .into_iter()
                        .enumerate()
                        .map(|(index, item)| self.part(&format!("{at}[{index}]"), item))
                        .collect(),
                    field => self.part(&at, field),
                };
                (key, field)
            })
            .collect::<Map<_, _>>()
            .into()
    }
}

/// `value` with each `f64` replaced by a marker, the numbers and their paths collected in order.
fn without_numbers(
    value: Value,
    at: String,
    numbers: &mut Vec<f64>,
    paths: &mut Vec<String>,
) -> Value {
    match value {
        Value::Number(number) if number.is_f64() => {
            numbers.push(number.as_f64().expect("an f64 number"));
            paths.push(at);
            Value::String("f64".into())
        }
        Value::Array(items) => items
            .into_iter()
            .enumerate()
            .map(|(index, item)| without_numbers(item, format!("{at}[{index}]"), numbers, paths))
            .collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(key, field)| {
                let field = without_numbers(field, format!("{at}.{key}"), numbers, paths);
                (key, field)
            })
            .collect::<Map<_, _>>()
            .into(),
        value => value,
    }
}

/// The FNV-1a hash of `value` as JSON.
fn hash(value: &Value) -> Value {
    let hash = serde_json::to_vec(value)
        .expect("JSON serializes")
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        });
    hash.to_string().into()
}

/// The project log of a `.cadara` archive, or the log itself.
fn log_of(archive: &[u8]) -> Vec<u8> {
    wasm_libc::init();
    let mut log = Vec::new();
    if archive.starts_with(b"CADARA") {
        log.extend_from_slice(archive);
    } else {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).expect("a zip archive");
        zip.by_name("project.log")
            .expect("the archive holds a project")
            .read_to_end(&mut log)
            .expect("the project unpacks");
    }
    log
}

/// `log` with each change that solves a sketch on replay storing what the solve settles on,
/// as this build writes it when the change is made, and how many changes it stored a solve in.
fn with_stored_solves(log: &[u8]) -> (Vec<u8>, usize) {
    let reg = modules::registry();
    let project = project::Project::from_bytes(log, &reg).expect("the baseline loads");
    let body = String::from_utf8(project::format::decode(log).expect("a CADara file"))
        .expect("the body is UTF-8");
    let saved: Value = serde_json::from_str(&body).expect("the body is JSON");
    let modeling =
        serde_json::to_value(<ModelingModule as module::Module>::uuid()).expect("a module id");
    // The loader reads `module` before `data`, so the changes are put in place as text.
    let (mut out, mut rest, mut stored) = (String::new(), body.as_str(), 0);
    for entry in saved["log"].as_array().expect("a log") {
        let Some(changes) = entry["payload"]["Changes"].as_array() else {
            continue;
        };
        let mut transactions: BTreeMap<&str, Vec<ModelingTransaction>> = BTreeMap::new();
        let mut order = Vec::new();
        for transaction in changes.iter().filter_map(|c| c.get("Transaction")) {
            if transaction["args"]["module"] == modeling {
                let data = transaction["id"].as_str().expect("a data id");
                let tx = serde_json::from_value(transaction["args"]["data"].clone())
                    .expect("a modeling transaction");
                transactions.entry(data).or_default().push(tx);
                order.push(data);
            }
        }
        let solves = |tx: &ModelingTransaction| {
            matches!(
                tx,
                ModelingTransaction::SetExpression {
                    expression: Some(_),
                    ..
                } | ModelingTransaction::DeleteParameter { value: Some(_), .. }
            )
        };
        if !transactions.values().flatten().any(solves) {
            continue;
        }
        let lamport = entry["lamport"].as_u64().expect("a Lamport time");
        let before = lamport.checked_sub(1).map(|as_of| {
            project
                .create_view_at(&reg, project.current_branch(), as_of)
                .expect("the baseline replays")
        });
        let mut settled: BTreeMap<&str, std::vec::IntoIter<ModelingTransaction>> = transactions
            .iter()
            .map(|(data, txs)| {
                let id: project::DataId =
                    serde_json::from_value((*data).into()).expect("a data id");
                let part = before
                    .as_ref()
                    .and_then(|view| view.open_data_by_id::<ModelingModule>(id))
                    .map_or_else(PersistentData::default, |part| part.persistent.clone());
                (*data, part.settled(txs.clone()).into_iter())
            })
            .collect();
        let mut olds: BTreeMap<&str, std::vec::IntoIter<ModelingTransaction>> = transactions
            .into_iter()
            .map(|(data, txs)| (data, txs.into_iter()))
            .collect();
        let session = entry["session"].as_str().expect("a session");
        let start = format!(r#""lamport":{lamport},"session":"{session}""#);
        let at = rest.find(&start).expect("the entry is saved");
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        for data in order {
            let old = olds
                .get_mut(data)
                .and_then(Iterator::next)
                .expect("one per change");
            let new = settled
                .get_mut(data)
                .and_then(Iterator::next)
                .expect("one per change");
            if old == new {
                continue;
            }
            stored += 1;
            let text = serde_json::to_string(&old).expect("a transaction serializes");
            let at = rest
                .find(&text)
                .expect("the change is saved as this build writes it");
            out.push_str(&rest[..at]);
            out.push_str(&serde_json::to_string(&new).expect("a transaction serializes"));
            rest = &rest[at + text.len()..];
        }
    }
    out.push_str(rest);
    (project::format::encode(out.as_bytes()), stored)
}

/// `log` as autosave writes it when its entries come in groups of up to `group`.
fn saved_in_pieces(log: &[u8], group: usize) -> Vec<u8> {
    let reg = modules::registry();
    let whole = project::Project::from_bytes(log, &reg).expect("the baseline loads");
    let body: Value = serde_json::from_slice(&project::format::decode(log).expect("a CADara file"))
        .expect("the body is JSON");
    let id = serde_json::from_value(body["uuid"].clone()).expect("a project id");
    let mut project = project::Project::for_guest(id, whole.root(), project::UserId::local());
    let mut growing = project::GrowingLog::default();
    let mut file = Vec::new();
    for entries in whole.log().chunks(group) {
        for entry in entries {
            project.write_unchecked(entry.clone());
        }
        growing
            .take(&project, &reg)
            .expect("the baseline serializes");
        file = growing.file();
    }
    file
}

/// Replays a project log.
fn replay(log: &[u8]) -> Replay {
    let reg = modules::registry();
    let project = project::Project::from_bytes(log, &reg).expect("the baseline loads");
    let view = project.create_view(&reg).expect("the baseline replays");
    let mut documents: Vec<_> = view.documents().collect();
    documents.sort_by_key(|d| (d.path().cloned(), d.id));
    let mut replay = Replay {
        record: Value::Null,
        paths: BTreeMap::new(),
    };
    let mut out = Map::new();
    for document in documents {
        for (index, data) in document.data().iter().enumerate() {
            let name = format!("{} {index}", document.name());
            let persistent = format!("{name}.persistent");
            let user = format!("{name}.user");
            let (persistent, user) =
                if let Some(part) = view.open_data_by_id::<ModelingModule>(*data) {
                    (
                        replay.fields(&persistent, part.persistent),
                        replay.part(
                            &user,
                            serde_json::to_value(part.persistent_user)
                                .expect("saved data serializes to JSON"),
                        ),
                    )
                } else if let Some(assembly) = view.open_data_by_id::<AssemblyModule>(*data) {
                    (
                        replay.fields(&persistent, assembly.persistent),
                        replay.part(
                            &user,
                            serde_json::to_value(assembly.persistent_user)
                                .expect("saved data serializes to JSON"),
                        ),
                    )
                } else if let Some(drawing) = view.open_data_by_id::<DrawingModule>(*data) {
                    (
                        replay.fields(&persistent, drawing.persistent),
                        replay.part(
                            &user,
                            serde_json::to_value(drawing.persistent_user)
                                .expect("saved data serializes to JSON"),
                        ),
                    )
                } else if let Some(setup) = view.open_data_by_id::<RenderSetupModule>(*data) {
                    (
                        replay.fields(&persistent, setup.persistent),
                        replay.part(&user, Value::Null),
                    )
                } else if let Some(comments) = view.open_data_by_id::<AnnotationsModule>(*data) {
                    (
                        replay.fields(&persistent, comments.persistent),
                        replay.part(&user, Value::Null),
                    )
                } else {
                    panic!(
                    "{name} is neither a part, an assembly, a drawing, a render setup nor comments"
                );
                };
            let entry = serde_json::json!({
                "data": data.uuid(),
                "persistent": persistent,
                "user": user,
            });
            assert!(
                out.insert(name.clone(), entry).is_none(),
                "{name} is unique"
            );
        }
    }
    let mut outside: Vec<project::DataId> = view
        .data_ids()
        .filter(|id| view.owner_of(*id).is_none())
        .collect();
    outside.sort();
    for data in outside {
        let name = format!("outside {}", data.uuid());
        let persistent = format!("{name}.persistent");
        let persistent = if let Some(library) = view.open_data_by_id::<MaterialsModule>(data) {
            replay.fields(&persistent, library.persistent)
        } else if let Some(list) = view.open_data_by_id::<project::BranchesModule>(data) {
            replay.fields(&persistent, list.persistent)
        } else {
            panic!("{name} is neither a material library nor a branch list");
        };
        out.insert(
            name,
            serde_json::json!({ "data": data.uuid(), "persistent": persistent }),
        );
    }
    replay.record = out.into();
    replay
}

/// Where `now` differs from `recorded`, numbers named by their path in the replayed data.
fn differences(at: &str, recorded: &Value, now: &Value, replay: &Replay, out: &mut Vec<String>) {
    match (recorded, now) {
        (Value::Object(a), Value::Object(b)) if b.contains_key("numbers") => {
            if a.get("shape") != b.get("shape") {
                out.push(format!("{at}: changed other than in its numbers"));
                return;
            }
            let numbers = |v: &Map<String, Value>| -> Vec<f64> {
                v["numbers"]
                    .as_array()
                    .expect("a list of numbers")
                    .iter()
                    .map(|n| n.as_f64().expect("a number"))
                    .collect()
            };
            let paths = &replay.paths[at];
            for (index, (a, b)) in numbers(a).into_iter().zip(numbers(b)).enumerate() {
                if a.to_bits() != b.to_bits() {
                    let diff = b - a;
                    out.push(format!(
                        "{at}{}: recorded {a:?}, now {b:?}, off by {diff:e}",
                        paths[index]
                    ));
                }
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            for key in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
                let at = if at.is_empty() {
                    key.clone()
                } else {
                    format!("{at}.{key}")
                };
                differences(
                    &at,
                    a.get(key).unwrap_or(&Value::Null),
                    b.get(key).unwrap_or(&Value::Null),
                    replay,
                    out,
                );
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (index, (a, b)) in a.iter().zip(b).enumerate() {
                differences(&format!("{at}[{index}]"), a, b, replay, out);
            }
        }
        (a, b) if a != b => out.push(format!("{at}: recorded {a}, now {b}")),
        _ => {}
    }
}

/// Checks that `archive` replays to its record, again saved in pieces, and again with every solve
/// stored as this build writes it, which replays without the solver.
fn check(name: &str, archive: &[u8], recorded: &str) {
    let log = log_of(archive);
    let now = replay(&log);
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("CADARA_RECORD").is_some_and(|v| v == "1") {
        let path = format!(
            "{}/tests/data/replay/{name}.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = serde_json::to_string_pretty(&now.record).expect("a record serializes");
        std::fs::write(path, text + "\n").expect("the record is writable");
        panic!("Wrote {name}.json, run again without CADARA_RECORD to check it.");
    }
    let recorded: Value = serde_json::from_str(recorded).expect("the record is JSON");
    let mut out = Vec::new();
    differences("", &recorded, &now.record, &now, &mut out);
    assert!(
        out.is_empty(),
        "{name} replays differently, {} differences:\n{}",
        out.len(),
        out.join("\n")
    );

    let pieces = replay(&saved_in_pieces(&log, 3));
    assert!(
        pieces.record == now.record,
        "{name} saved in pieces replays differently"
    );

    let (stored, _) = with_stored_solves(&log);
    let now = replay(&stored);
    let mut out = Vec::new();
    differences("", &recorded, &now.record, &now, &mut out);
    assert!(
        out.is_empty(),
        "{name} with its solves stored replays differently, {} differences:\n{}",
        out.len(),
        out.join("\n")
    );
}

macro_rules! baselines {
    ($($test:ident: $name:literal,)*) => {
        $(
            #[wasm_bindgen_test(unsupported = test)]
            fn $test() {
                check(
                    $name,
                    include_bytes!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../cadara/tests/data/baselines/",
                        $name,
                        ".cadara"
                    )),
                    include_str!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/tests/data/replay/",
                        $name,
                        ".json"
                    )),
                );
            }
        )*

        #[cfg(not(target_arch = "wasm32"))]
        #[test]
        fn every_baseline_has_a_replay_record() {
            let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../cadara/tests/data/baselines");
            let mut missing: Vec<String> = std::fs::read_dir(dir)
                .expect("the baselines are listed")
                .map(|entry| entry.expect("the baselines are listed").path())
                .filter(|file| file.extension().is_some_and(|e| e == "cadara"))
                .filter_map(|file| Some(file.file_stem()?.to_str()?.to_owned()))
                .filter(|name| ![$($name),*].contains(&name.as_str()))
                .collect();
            missing.sort();
            assert!(missing.is_empty(), "Add {missing:?} to `baselines!`.");
        }
    };
}

baselines! {
    align: "align",
    ball_arms: "ball-arms",
    body_materials: "body-materials",
    closed_loft: "closed-loft",
    coil: "coil",
    comments: "comments",
    combine_gap: "combine-gap",
    datum_axes: "datum-axes",
    draft: "draft",
    taper: "taper",
    datum_planes: "datum-planes",
    delete_face: "delete-face",
    copies_of_copies: "copies-of-copies",
    drybox: "Drybox",
    drybox_1: "Drybox-1",
    door_on_two_hinges: "door-on-two-hinges",
    drawing: "drawing",
    example: "example",
    example_desk_lamp: "example-desk-lamp",
    exploded_views: "exploded-views",
    flat_loft: "flat-loft",
    four_bar: "four-bar",
    hole_pockets: "hole-pockets",
    gears: "gears",
    four_bar_together: "four-bar-together",
    flexible_door: "flexible-door",
    holes: "holes",
    joint_conflict: "joint-conflict",
    lid: "lid",
    move_face: "move-face",
    materials: "materials",
    named_views: "named-views",
    offset_face: "offset-face",
    thicken: "thicken",
    merged_peers: "merged-peers",
    lid_snap: "lid-snap",
    pin_in_hole: "pin-in-hole",
    ball_in_socket: "ball-in-socket",
    polygons: "polygons",
    round_holes: "round-holes",
    settled_angle: "settled-angle",
    settled_copies: "settled-copies",
    settled_sketch: "settled-sketch",
    shared_copy_ids: "shared-copy-ids",
    sketch_fillets: "sketch-fillets",
    sketch_offset: "sketch-offset",
    sketch_offset_curves: "sketch-offset-curves",
    slider_crank: "slider-crank",
    step_assembly: "step-assembly",
    step_assembly_replaced: "step-assembly-replaced",
    step_import: "step-import",
    step_import_mirrored: "step-import-mirrored",
    step_replaced: "step-replaced",
    sweep_chain: "sweep-chain",
    tangent_loft: "tangent-loft",
    tester_a: "tester-a",
    tester_b: "tester-b",
    tester_b_limits: "tester-b-limits",
    rib: "rib",
    contour_flange: "contour-flange",
    flange: "flange",
    convert_to_sheet: "convert-to-sheet",
    thread: "thread",
    text_on_curves: "text-on-curves",
}

/// The copy of `settled-sketch` that `tests/upgrade.rs` upgraded natively, whose new changes
/// store what their solves settled on, so it replays without the solver.
#[wasm_bindgen_test(unsupported = test)]
fn upgraded_settled_sketch() {
    check(
        "upgraded-settled-sketch",
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/upgraded/settled-sketch.log"
        )),
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/replay/upgraded-settled-sketch.json"
        )),
    );
}

/// The two baselines made to solve on replay each hold one change whose solve gets stored.
#[wasm_bindgen_test(unsupported = test)]
fn the_settled_baselines_each_store_one_solve() {
    for archive in [
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../cadara/tests/data/baselines/settled-angle.cadara"
        ))
        .as_slice(),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../cadara/tests/data/baselines/settled-sketch.cadara"
        )),
    ] {
        assert_eq!(with_stored_solves(&log_of(archive)).1, 1);
    }
}
