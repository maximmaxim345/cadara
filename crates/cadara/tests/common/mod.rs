#![allow(dead_code)]

use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use storage::files::{deserialize_project, unarchive_project};

/// The file `file` of the recorded projects.
pub fn baseline_path(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/baselines")
        .join(file)
}

/// Opens the recorded project `file` as the app imports it, with the attachments it holds.
pub fn open_baseline(file: &str) -> Arc<project::ProjectView> {
    let bytes = std::fs::read(baseline_path(file)).expect("the baseline is readable");
    let archive = unarchive_project(&bytes).expect("the baseline unarchives");
    let reg = modules::registry();
    let mut project = deserialize_project(&archive.project_file, &reg).expect("the baseline loads");
    for (id, bytes) in archive.attachments {
        project
            .insert_attachment(id, bytes)
            .expect("the archive holds attachments of its project");
    }
    let missing = project.missing_attachments();
    assert!(missing.is_empty(), "{file} lacks {missing:?}");
    Arc::new(project.create_view(&reg).expect("the baseline replays"))
}

/// Whether this run writes its records instead of checking them, which only `CADARA_RECORD=1` asks for.
pub fn recording() -> bool {
    std::env::var_os("CADARA_RECORD").is_some_and(|v| v == "1")
}

/// Fails a recording run after it wrote `what`, so it never passes as a check.
pub fn written(what: &str) -> ! {
    panic!("Wrote {what}, run again without CADARA_RECORD to check it.");
}

/// Where `now` differs from `recorded`, numbers compared relative to their size and at least 1.
pub fn differences(at: &str, recorded: &Value, now: &Value, tolerance: f64, out: &mut Vec<String>) {
    match (recorded, now) {
        (Value::Number(a), Value::Number(b)) => {
            let close = match (a.as_f64(), b.as_f64()) {
                (Some(a), Some(b)) => (a - b).abs() <= tolerance * a.abs().max(b.abs()).max(1.0),
                _ => a == b,
            };
            if !close {
                out.push(format!("{at}: recorded {a}, now {b}"));
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (index, (a, b)) in a.iter().zip(b).enumerate() {
                let label = a["name"]
                    .as_str()
                    .or_else(|| a["id"].as_str())
                    .map_or_else(|| index.to_string(), str::to_owned);
                differences(&format!("{at}[{label}]"), a, b, tolerance, out);
            }
        }
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() => {
            for (key, a) in a {
                differences(&format!("{at}.{key}"), a, &b[key], tolerance, out);
            }
        }
        (a, b) if a != b => out.push(format!("{at}: recorded {a}, now {b}")),
        _ => {}
    }
}
