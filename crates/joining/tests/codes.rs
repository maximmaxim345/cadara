//! Codes, passes and names as people and files write them.

use joining::{BadName, Code, Name, NoCode, Pass, Secret, MAX_NAME};
use wasm_bindgen_test::wasm_bindgen_test;

#[test]
#[wasm_bindgen_test]
fn a_code_reads_as_it_is_written() {
    for _ in 0..200 {
        let code = Code::random();
        let text = code.text();
        assert_eq!(text.len(), 9);
        assert_eq!(text.find('-'), Some(4), "{text}");
        assert!(!text.contains(['O', '0', 'I', '1']));
        assert_eq!(Code::parse(&text), Ok(code));
    }
    assert_ne!(Code::random(), Code::random());
}

#[test]
#[wasm_bindgen_test]
fn case_spaces_and_dashes_do_not_matter() {
    let code = Code::parse("4K7P-WQ2M").unwrap();
    for text in [
        "4k7pwq2m",
        "4K7P WQ2M",
        " 4K7P-WQ2M\n",
        "4K 7P\u{a0}wq\u{2013}2M",
        "4-K-7-P-W-Q-2-M",
    ] {
        assert_eq!(Code::parse(text).as_ref(), Ok(&code), "{text}");
    }
    let long = format!("4K7PWQ2M{}", "A".repeat(100_000));
    for text in [
        "",
        "4K7P",
        "4K7P WQ2",
        "4K7P WQ2MA",
        "4K7P WQ20",
        "ÄÖÜß4K7P",
        "4K7P.WQ2M",
        &long,
    ] {
        assert_eq!(Code::parse(text), Err(NoCode), "{text}");
    }
}

#[test]
#[wasm_bindgen_test]
fn a_pass_survives_its_file_and_hides_itself() {
    let pass = Pass::random();
    let json = serde_json::to_string(&pass).unwrap();
    assert_eq!(serde_json::from_str::<Pass>(&json).unwrap(), pass);
    let shown = format!("{pass:?}");
    assert_eq!(shown, "Pass { room: Room(32 bytes), secret: Secret }");
    let shown = format!("{:?}", Code::parse("4K7P WQ2M").unwrap());
    assert!(
        !shown.contains("4K7P") && !shown.contains("WQ2M"),
        "{shown}"
    );
    // An error does not repeat what it could not read.
    for text in ["\"abc\"", "\"Zm9v\"", "5"] {
        let error = serde_json::from_str::<Secret>(text)
            .unwrap_err()
            .to_string();
        assert!(!error.contains("abc") && !error.contains("Zm9v"), "{error}");
    }
}

#[test]
#[wasm_bindgen_test]
fn a_name_fits_into_a_sentence() {
    let name = |text: &str| Name::try_from(text.to_owned());
    assert_eq!(name("  Alex Ö. 林 ").unwrap().as_str(), "Alex Ö. 林");
    assert!(name(&"ö".repeat(MAX_NAME)).is_ok());
    let long = "ö".repeat(MAX_NAME + 1);
    for text in [
        "",
        "  ",
        "a\nb",
        "a\u{202e}b",
        "a\u{2066}b",
        "a\u{0}",
        &long,
    ] {
        assert_eq!(name(text), Err(BadName), "{text:?}");
    }
    assert!(serde_json::from_str::<Name>("\"a\\nb\"").is_err());
}
