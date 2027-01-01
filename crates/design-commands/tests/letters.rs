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
        '\u{1bca0}',
        '\u{1d173}',
        '\u{e0041}',
        '\u{e0100}',
        '\u{0}',
        '\u{85}',
    ];
    for c in unseen {
        for said in [format!("a{c}b"), format!("{c}ab"), format!("ab{c}")] {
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
