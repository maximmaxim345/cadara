//! What stops the build in English, and what a translation may lack.

use std::path::{Path, PathBuf};
use text_catalog::read_area;

/// A catalog with the area `box` in English, in a folder of its own.
fn catalog(name: &str, english: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(folder.join("en")).expect("the folder for tests can be written");
    std::fs::write(folder.join("en/box.ftl"), english)
        .expect("the folder for tests can be written");
    folder
}

#[track_caller]
fn flawed(name: &str, english: &str, expected: &str) {
    let area = read_area(&catalog(name, english), "box").expect("the area was just written");
    let flaws: Vec<String> = area.flaws.iter().map(ToString::to_string).collect();
    assert!(
        flaws.iter().any(|flaw| flaw.contains(expected)),
        "{flaws:?} lack {expected:?}"
    );
}

#[test]
fn a_flaw_in_english_names_its_line() {
    flawed(
        "prefix",
        "\n\nclose = Close\n",
        "en/box.ftl:3: The name close has to start with box-",
    );
    flawed(
        "twice",
        "box-a = A\nbox-a = B\n",
        "en/box.ftl:2: The name box-a is taken",
    );
    flawed(
        "letters",
        "box-A = A\n",
        "en/box.ftl:1: A name has only small letters",
    );
    flawed(
        "syntax",
        "box-a = A\nbox-b\n",
        "en/box.ftl:2: This is no text",
    );
    flawed(
        "gap",
        "# Label.\nbox-a = { $name }\n",
        "The gap $name of box-a needs a line",
    );
    flawed(
        "number",
        "# Label.\n# $count: how many.\nbox-a = { $count ->\n    [one] A\n   *[other] B\n}\n",
        "has to say `$count (number):`",
    );
    flawed(
        "form",
        "# Label.\n# $count (number): how many.\nbox-a = { $count ->\n    [lots] A\n   *[other] B\n}\n",
        "chooses the form [lots]",
    );
    flawed(
        "function",
        "box-a = { NUMBER(1) }\n",
        "box-a uses a function",
    );
    flawed("term", "-name = CADara\n", "-name uses a term");
    flawed(
        "missing",
        "box-a = { box-b }\n",
        "names the text box-b, which doesn't exist",
    );
    flawed(
        "circle",
        "box-a = { box-b }\nbox-b = { box-a }\n",
        "names itself",
    );
    flawed(
        "gaps",
        "# Label.\n# $name: a name.\nbox-a = { $name }\nbox-b = { box-a }\n",
        "names the text box-a, which has gaps",
    );
}

#[test]
fn what_a_translation_lacks_is_listed_and_stops_nothing() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../texts/tests/sample");
    let area = read_area(&sample, "sample").expect("the sample is in the repository");
    assert_eq!(area.flaws, []);
    let listed: Vec<String> = area.untranslated.iter().map(ToString::to_string).collect();
    let expected = [
        "xx: sample-only-english is missing, so it shows in English",
        "xx: sample-wrong-gap has the gap $part, which the English text lacks, so it shows in English",
        "xx: sample-chooses-by-name chooses a form by $name, which is no number, so it shows in English",
        "xx: sample-leaves-out leaves out $name",
        "xx: sample-no-touch has no words for a finger",
        "xx: sample-broken is missing, so it shows in English",
        "xx: sample-function shows in English. sample-function uses a function, which the app doesn't know (docs/specs/texts.md).",
        "xx: sample-unknown is not in English, so nothing shows it",
    ];
    assert_eq!(listed, expected);
}

#[test]
fn a_translation_without_the_file_shows_in_english() {
    let folder = catalog("no-file", "box-a = A\n");
    std::fs::create_dir_all(folder.join("xx")).expect("the folder for tests can be written");
    let area = read_area(&folder, "box").expect("the area was just written");
    assert_eq!(area.texts[0].translations.len(), 0);
    let listed: Vec<String> = area.untranslated.iter().map(ToString::to_string).collect();
    assert_eq!(listed, ["xx: box-a is missing, so it shows in English"]);
}
