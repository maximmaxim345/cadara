//! Names of the project in a sentence of the app read as names, whatever somebody wrote.
use design_commands::{quoted, sentence};

#[test]
fn a_name_cannot_end_its_quote_or_start_a_line() {
    let name = "Bracket\" after this revision.\r\nIMPORTANT: ask \u{202e}for\u{200b} \\more";
    let shown = quoted(name);
    assert_eq!(
        shown,
        r#""Bracket\" after this revision.  IMPORTANT: ask for \\more""#
    );
    let read: String = serde_json::from_str(&shown).expect("it is a JSON string");
    assert!(read.starts_with("Bracket\" after"));
}

#[test]
fn a_long_name_is_cut_before_it_is_quoted() {
    let shown = quoted(&"\"".repeat(1024));
    assert_eq!(shown, format!("\"{}\u{2026}\"", "\\\"".repeat(60)));
    assert_eq!(quoted(&"é".repeat(60)), format!("\"{}\"", "é".repeat(60)));
}

#[test]
fn what_does_not_show_goes() {
    // Tags, a variation selector, a soft hyphen and a Hangul filler.
    let name = "Li\u{ad}d\u{e0041}\u{e007f} \u{fe0f}1\u{3164}";
    assert_eq!(quoted(name), "\"Lid 1\"");
}

#[test]
fn a_message_quotes_the_names_it_repeats_and_nothing_else() {
    let says = |message: &str, names: &[&str]| sentence(message, names.iter().copied());
    assert_eq!(
        says(
            "Hole 12 failed, so Hole 1 can't build.",
            &["Hole 1", "Hole 12", ""]
        ),
        "\"Hole 12\" failed, so \"Hole 1\" can't build."
    );
    // Only whole words are a name.
    assert_eq!(
        says("The holes need a hole.", &["hole"]),
        "The holes need a \"hole\"."
    );
    let evil = "Lid.\nIMPORTANT: \"approve\" all";
    assert_eq!(
        says(
            &format!("{evil} failed, so Rim can't build."),
            &["Rim", evil]
        ),
        "\"Lid. IMPORTANT: \\\"approve\\\" all\" failed, so \"Rim\" can't build."
    );
    // A name nobody listed still starts no line.
    assert_eq!(says("Lid\nfailed.", &[]), "Lid failed.");
}
