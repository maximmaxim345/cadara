//! What a tablet held upright shows: the tool gallery.
//!
//! The project is the one of `edit_in_place_values.rs`.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The Assembly on screen in a window of 820 x 1180.
fn assembly() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place-values");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.density(true);
    shell.resize(820.0, 1180.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    shell
}

#[test]
fn the_gallery_shows_the_whole_reason_of_a_greyed_tool() {
    let mut shell = assembly();
    shell.msg("gallery");
    let texts = shell.texts();
    for reason in ["Select a part to move it", "Select a part to ground"] {
        assert!(texts.join(" ").contains(reason), "{reason} in {texts:?}");
    }
    for line in texts
        .iter()
        .filter(|text| text.starts_with("Select a part"))
    {
        let room = shell.text_bounds(line).expect("it shows").width;
        let width = icara::text_width(line, icara::theme::TEXT_TINY);
        assert!(width <= room + 0.5, "{line} is {width} wide in {room}");
    }
}
