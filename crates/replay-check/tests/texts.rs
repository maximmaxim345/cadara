//! A text has the same letters natively and on the web, bit for bit, and in every later version: a region saved on one is found again by its name.
//!
//! `data/texts.json` holds the numbers as recorded, each as the hexadecimal of its bits.
//! A native run with `CADARA_RECORD=1`
//! (`CADARA_RECORD=1 cargo nextest run -p replay-check --test texts`) writes them and then
//! fails, so a recording run never passes.

use serde_json::{Map, Value};
use sketch_text::{set, BuiltInFont, Side};
use wasm_bindgen_test::wasm_bindgen_test;

const RECORD: &str = include_str!("data/texts.json");

/// Straight and round letters, pairs that move together, an accent, a dot and Greek and Cyrillic where a font has them.
const TEXT: &str = "AVToWa, Größe Ø5 & fi \u{3a9}\u{416}";

fn letters() -> Value {
    BuiltInFont::ALL
        .into_iter()
        .map(|font| {
            let text = set(font, TEXT);
            let lines: Vec<String> = text
                .letters
                .iter()
                .map(|letter| {
                    let mut line = format!("{} {}:", letter.letter, letter.nth);
                    let outlines = letter
                        .areas
                        .iter()
                        .flat_map(|area| std::iter::once(&area.outer).chain(&area.holes));
                    for edge in outlines.flat_map(|outline| &outline.edges) {
                        let places: Vec<_> = match &edge.shape {
                            Side::Line(ends) => ends.to_vec(),
                            Side::Curve(pieces) => pieces.iter().flatten().copied().collect(),
                        };
                        line += &format!(" {}", edge.number);
                        for [x, y] in places {
                            line += &format!(" {:x},{:x}", x.to_bits(), y.to_bits());
                        }
                    }
                    line
                })
                .collect();
            let numbers = serde_json::json!({
                "width": text.width,
                "capital": text.capital,
                "missing": text.missing.iter().collect::<String>(),
                "letters": lines,
            });
            (font.name().to_owned(), numbers)
        })
        .collect::<Map<_, _>>()
        .into()
}

#[test]
#[wasm_bindgen_test]
fn texts_come_out_as_recorded() {
    wasm_libc::init();
    let now = letters();
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("CADARA_RECORD").is_some_and(|v| v == "1") {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/texts.json");
        let text = serde_json::to_string_pretty(&now).expect("the numbers serialize");
        std::fs::write(path, text + "\n").expect("the record is writable");
        panic!("wrote {path}, run the test again without CADARA_RECORD");
    }
    let recorded: Value = serde_json::from_str(RECORD).expect("the record is JSON");
    assert_eq!(now, recorded);
}
