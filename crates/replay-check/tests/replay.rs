//! The baseline projects of `crates/cadara/tests/data/baselines` replay to the
//! saved data recorded natively, on every platform and on the web. Replaying
//! runs the sketch solver for some changes (`settle_plain_expressions`) and
//! recomputes pattern copies, both with the platform's math, so every `f64`
//! compares within [`TOLERANCE`] and everything else exactly.
//!
//! Each baseline has its record `data/replay/<name>.json`: per data, every
//! field of its persistent data, every item of a list field on its own, and
//! its user data, each as a hash of its JSON with the numbers left out and
//! the list of its `f64` numbers. A native run with `CADARA_RECORD=1`
//! (`CADARA_RECORD=1 cargo nextest run -p replay-check --test replay`) writes
//! them and then fails, so a recording run never passes. A new baseline needs
//! its record file to exist before it compiles, `{}` will do.
//!
//! `CADARA_EXACT_REPLAY=1` compares the numbers bit for bit instead, which
//! holds only on the machine that recorded them, since the math library
//! comes with the operating system.

use assembly_module::AssemblyModule;
use modeling_module::ModelingModule;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io::Read;
use wasm_bindgen_test::wasm_bindgen_test;

/// Relative to the number and absolute below 1, like `crates/cadara/tests/baselines.rs`, since replay math differs by platform.
const TOLERANCE: f64 = 1e-6;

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

fn replay(archive: &[u8]) -> Replay {
    wasm_libc::init();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).expect("a zip archive");
    let mut log = Vec::new();
    zip.by_name("project.log")
        .expect("the archive holds a project")
        .read_to_end(&mut log)
        .expect("the project unpacks");
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register_references::<AssemblyModule>();
    let project = project::Project::from_bytes(&log, &reg).expect("the baseline loads");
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
                } else {
                    panic!("{name} is neither a part nor an assembly");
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
    replay.record = out.into();
    replay
}

/// Whether `a` and `b` agree, within [`TOLERANCE`] or bit for bit when `exact`.
fn close(a: f64, b: f64, exact: bool) -> bool {
    if exact {
        a.to_bits() == b.to_bits()
    } else {
        (a - b).abs() <= TOLERANCE * a.abs().max(b.abs()).max(1.0)
    }
}

/// Where `now` differs from `recorded`, numbers named by their path in the replayed data.
fn differences(
    at: &str,
    recorded: &Value,
    now: &Value,
    replay: &Replay,
    exact: bool,
    out: &mut Vec<String>,
) {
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
                if !close(a, b, exact) {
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
                    exact,
                    out,
                );
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (index, (a, b)) in a.iter().zip(b).enumerate() {
                differences(&format!("{at}[{index}]"), a, b, replay, exact, out);
            }
        }
        (a, b) if a != b => out.push(format!("{at}: recorded {a}, now {b}")),
        _ => {}
    }
}

fn check(name: &str, archive: &[u8], recorded: &str) {
    let now = replay(archive);
    #[cfg(target_arch = "wasm32")]
    let exact = false;
    #[cfg(not(target_arch = "wasm32"))]
    let exact = std::env::var_os("CADARA_EXACT_REPLAY").is_some_and(|v| v == "1");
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
    differences("", &recorded, &now.record, &now, exact, &mut out);
    assert!(
        out.is_empty(),
        "{name} replays differently, {} differences:\n{}",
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
    coil: "coil",
    drybox: "Drybox",
    drybox_1: "Drybox-1",
    example: "example",
    example_desk_lamp: "example-desk-lamp",
    holes: "holes",
    pin_in_hole: "pin-in-hole",
    polygons: "polygons",
    settled_angle: "settled-angle",
    settled_sketch: "settled-sketch",
    sketch_fillets: "sketch-fillets",
    sketch_offset: "sketch-offset",
    sweep_chain: "sweep-chain",
    tester_a: "tester-a",
    tester_b: "tester-b",
    tester_b_limits: "tester-b-limits",
}
