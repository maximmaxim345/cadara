//! What an assistant writes holds only characters a person sees, and emoji stay whole.
use design_commands::{shows, shows_in_line, text};

#[test]
fn characters_nobody_sees_are_refused() {
    let unseen = [
        '\u{ad}',
        '\u{34f}',
        '\u{115f}',
        '\u{180e}',
        '\u{200b}',
        '\u{200c}',
        '\u{200d}',
        '\u{202e}',
        '\u{2060}',
        '\u{2067}',
        '\u{2800}',
        '\u{3164}',
        '\u{fe00}',
        '\u{fe0f}',
        '\u{feff}',
        '\u{ffa0}',
        '\u{fff9}',
        '\u{13430}',
        '\u{1343f}',
        '\u{1bca0}',
        '\u{1d173}',
        '\u{e0041}',
        '\u{e0100}',
        '\u{0}',
        '\u{85}',
    ];
    for c in unseen {
        // Beside letters, digits and signs of scripts that never need one.
        let around = ["ab", "αβ", "жя", "12", "+-"].map(|two| two.split_at(two.len() / 2));
        let said = around.map(|(a, b)| {
            [
                format!("{a}{c}{b}"),
                format!("{c}{a}{b}"),
                format!("{a}{b}{c}"),
            ]
        });
        for said in said.into_iter().flatten() {
            assert!(!shows(&said), "{said:?}");
            assert!(!shows_in_line(&said), "{said:?}");
        }
    }
}

#[test]
fn emoji_keep_what_they_are_made_of() {
    let emoji = [
        "\u{2764}\u{fe0f}",
        "1\u{fe0f}\u{20e3}",
        "\u{1f469}\u{200d}\u{1f527}",
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        "\u{1f3f3}\u{fe0f}\u{200d}\u{1f308}",
        "\u{1f44d}\u{1f3fd}",
        "\u{1f9d1}\u{1f3fd}\u{200d}\u{1f52c}",
        "\u{1f1e9}\u{1f1ea}",
    ];
    for one in emoji {
        assert!(shows_in_line(&format!("Done {one} here")), "{one}");
        assert_eq!(text(one), one);
    }
    // Neither stands where no emoji is, or more than once.
    for one in [
        "1\u{fe0f}",
        "\u{2764}\u{fe0f}\u{fe0f}",
        "\u{1f469}\u{200d}",
        "\u{200d}\u{1f527}",
        "\u{1f469}\u{200d}\u{200d}\u{1f527}",
        "\u{1f469}\u{200d}x",
    ] {
        assert!(!shows(one), "{one:?}");
    }
    // The flag of a region spells it in letters nobody sees.
    assert!(!shows("\u{1f3f4}\u{e0067}\u{e0062}\u{e007f}"));
}

#[test]
fn other_scripts_and_lines_stay() {
    for said in ["配管 12", "Größe", "रेखा", "ขนาด", "עברית", "e\u{301}"] {
        assert!(shows_in_line(said), "{said}");
    }
    assert!(shows("a\n\tb"));
    assert!(!shows_in_line("a\nb"));
    assert!(!shows_in_line("a\tb"));
}

/// Each is written like this every day, and an assistant reads it back as it is.
#[test]
fn ordinary_words_keep_the_marks_of_their_script() {
    for (script, word) in [
        ("Persian", "دیواره\u{200c}ها را می\u{200c}خواهم"),
        ("Urdu", "خوب\u{200c}صورت"),
        ("Hindi", "क\u{94d}\u{200d}ष"),
        ("Bengali", "র\u{200d}\u{9cd}যাক"),
        ("Malayalam", "അവന\u{d4d}\u{200d} വന്നു"),
        ("Sinhala", "ශ\u{dca}\u{200d}රී ලංකා"),
        ("Khmer", "អាស៊\u{200c}ី"),
        ("Mongolian with a vowel apart", "ᠦᠨ\u{180e}ᠠ"),
        ("Mongolian with another form", "ᠭ\u{180b}ᠠ"),
        ("Japanese", "辻\u{e0100}さん"),
        ("Chinese", "㐂\u{fe00}"),
    ] {
        assert!(shows_in_line(word), "{script}: {word:?}");
        assert_eq!(text(word), word, "{script}");
    }
}

#[test]
fn the_marks_of_a_script_hide_no_text() {
    for hides in [
        // A letter in zeros and ones, between two that take one of them.
        "ه\u{200c}\u{200d}\u{200c}\u{200c}ه",
        "辻\u{e0100}\u{e0101}\u{e0102}",
        "ᠭ\u{180b}\u{180c}ᠠ",
        // Between words, beside digits and signs, and between two scripts.
        "ه \u{200c}ه",
        "۱\u{200c}۲",
        "१\u{200d}२",
        "ه\u{200c}؟",
        "ه\u{200c}a",
        "ه\u{200c}क",
        "ه\u{200c}",
        "ه\u{fe00}ه",
        "あ\u{e0100}",
    ] {
        assert!(!shows(hides), "{hides:?}");
    }
    assert_eq!(
        text("a\u{200c}b ه\u{200c}\u{200d}ه"),
        "a\u{fffd}b ه\u{fffd}\u{fffd}ه"
    );
}
