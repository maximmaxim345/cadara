//! The solids of a STEP file and their faces and edges come in the recorded order on every
//! platform and on the web, since the names of imported subshapes count them
//! (`docs/specs/attachments-and-step-import.md`). `CADARA_RECORD=1` writes
//! `data/frame-order.txt` from a native run and then fails, so a recording run never passes.

use std::fmt::Write;
use wasm_bindgen_test::wasm_bindgen_test;

/// A line per solid, face and edge: its kind, its area or length and its centroid.
fn order(file: &[u8]) -> String {
    wasm_libc::init();
    let model = occara::step::read(file).unwrap();
    let mut out = String::new();
    for solid in &model.solids {
        writeln!(out, "solid {}", solid.name.as_deref().unwrap_or("?")).unwrap();
        for face in solid.shape.faces() {
            let ([x, y, z], area) = face.centroid_and_area().unwrap();
            writeln!(out, "face {area} {x} {y} {z}").unwrap();
        }
        for edge in solid.shape.edges() {
            let ([x, y, z], length) = edge.centroid_and_length().unwrap();
            writeln!(out, "edge {length} {x} {y} {z}").unwrap();
        }
    }
    out
}

#[wasm_bindgen_test(unsupported = test)]
fn a_nested_assembly_reads_in_the_recorded_order() {
    let now = order(include_bytes!("data/frame.step"));
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("CADARA_RECORD").is_some_and(|v| v == "1") {
        let record = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/frame-order.txt");
        std::fs::write(record, &now).unwrap();
        panic!("Wrote {record}, run again without CADARA_RECORD to check it.");
    }
    let recorded = include_str!("data/frame-order.txt");
    assert_eq!(now.lines().count(), recorded.lines().count());
    for (now, recorded) in now.lines().zip(recorded.lines()) {
        let same = now.split(' ').zip(recorded.split(' ')).all(|(a, b)| {
            match (a.parse::<f64>(), b.parse::<f64>()) {
                (Ok(a), Ok(b)) => (a - b).abs() <= 1e-6 * b.abs().max(1.0),
                _ => a == b,
            }
        });
        assert!(same, "recorded {recorded}, now {now}");
    }
}
