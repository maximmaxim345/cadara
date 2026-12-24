#![allow(dead_code)]

use serde_json::Value;

#[cfg(debug_driver)]
pub mod fillets;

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

/// A new Assembly whose Part, a 40 x 25 mm block 20 mm high, has the parameter `len` = 30 mm,
/// the Insert dialog open on it.
#[cfg(debug_driver)]
pub fn inserting_a_part_with_a_parameter() -> cadara_lib::harness::WorkspaceHarness {
    let mut assembly = cadara_lib::harness::WorkspaceHarness::assembly();
    let shown = assembly.data();
    let part = assembly
        .view()
        .documents()
        .find(|d| d.name() == "Part")
        .expect("the harness makes a Part")
        .data()[0];
    assembly.open_tab(part);
    assembly.msg("addparam:len=30");
    assembly.msg("add:sketch");
    assembly.msg("plane:xy");
    assembly.msg("tool:rect");
    assembly.click_sketch(0.0, 0.0);
    assembly.click_sketch(40.0, 25.0);
    assembly.msg("finish");
    assembly.msg("add:extrude");
    assembly.msg("accept");
    assembly.show_tab_of(shown);
    // `insertsrc` counts the documents by name, so `Part` follows `Assembly`.
    assembly.ui_msg("insertsrc:1");
    assembly
}
