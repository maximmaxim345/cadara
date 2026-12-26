//! What a text says in each language, over the catalog in `tests/sample`.
//!
//! The language counts for the whole program, so all of it is one test per file.

use texts::{Language, Plural};

texts::area!(words, "sample", "tests/sample");

/// Numbers as Polish counts them.
const fn one_few_many(count: u64) -> Plural {
    match (count % 10, count % 100) {
        _ if count == 1 => Plural::One,
        (2..=4, 0..=11 | 15..) => Plural::Few,
        _ => Plural::Many,
    }
}

const MADE_UP: Language = Language::new("xx", one_few_many);

#[test]
fn a_text_follows_the_language_and_its_rules() {
    let delete = |count: u64| words::sample_delete("Lamp", count);

    assert_eq!(words::sample_close(), "Close");
    assert_eq!(delete(0), "Delete the project Lamp?");
    assert_eq!(
        delete(1),
        "Delete the project Lamp and the document inside it?"
    );
    assert_eq!(
        delete(22),
        "Delete the project Lamp and the 22 documents inside it?"
    );
    assert_eq!(
        words::sample_names_a_button(),
        "Press [Close] to go on.",
        "a named text is the text itself"
    );

    texts::set_language(MADE_UP);
    assert_eq!(words::sample_close(), "Klup");
    assert_eq!(delete(1), "Dok 1 ta Lamp vom?");
    assert_eq!(delete(3), "Doki 3 ta Lamp vom?");
    assert_eq!(delete(5), "Dokov 5 ta Lamp vom?");
    assert_eq!(delete(12), "Dokov 12 ta Lamp vom?");
    assert_eq!(delete(22), "Doki 22 ta Lamp vom?");
    assert_eq!(delete(0), "Dokov 0 ta Lamp vom?");
    assert_eq!(words::sample_names_a_button(), "Dali pa [Klup].");
    assert_eq!(words::sample_tool_title(), "Rundo");

    // What the translation lacks or gets wrong shows in English.
    assert_eq!(words::sample_only_english(), "Not translated");
    assert_eq!(words::sample_wrong_gap("Leg"), "Leg is hidden.");
    assert_eq!(words::sample_chooses_by_name("Leg"), "Leg is shown.");
    assert_eq!(words::sample_broken(), "Broken");
    assert_eq!(words::sample_function(), "Date");
    assert_eq!(words::sample_leaves_out("Leg"), "Dut.");

    texts::set_language(texts::TEST);
    assert_eq!(words::sample_close(), "‹Çlööšéé›");
    assert_eq!(
        words::sample_wrong_gap("Leg"),
        "‹Leg ïïš hïïddééñ.›",
        "a gap stays as it is"
    );
    assert_eq!(
        words::sample_names_a_button(),
        "‹Prééšš [‹Çlööšéé›] töö göö ööñ.›",
        "a sentence names the button as the button reads"
    );

    texts::set_language(MADE_UP);
    assert_eq!(words::sample_click(), "Klik");
    texts::ask_for_finger(|| true);
    assert_eq!(words::sample_click(), "Tap");
    assert_eq!(words::sample_no_touch(), "Klik to");
    texts::set_language(texts::ENGLISH);
    assert_eq!(
        words::sample_click(),
        "Tap a face, or tap Done on the keyboard"
    );
}
