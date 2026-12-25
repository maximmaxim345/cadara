//! What a tablet held upright shows: the tool gallery and the title box of a part edited in place.
//!
//! The project is the one of `edit_in_place_values.rs`.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::advanced::graphics::text::{cosmic_text::fontdb, font_system};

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

/// Adds a narrow face as the sans serif font of the system.
fn install_narrow_font() {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../icara/fonts/SourceSerif4-Regular.ttf"
    );
    let mut fonts = font_system().write().expect("the font system is free");
    let faces = fonts.raw().db_mut();
    faces.push_face_info(fontdb::FaceInfo {
        id: fontdb::ID::dummy(),
        source: fontdb::Source::File(file.into()),
        index: 0,
        families: vec![(
            "Installed".to_owned(),
            fontdb::Language::English_UnitedStates,
        )],
        post_script_name: "Installed".to_owned(),
        style: fontdb::Style::Normal,
        weight: fontdb::Weight::NORMAL,
        stretch: fontdb::Stretch::Normal,
        monospaced: false,
    });
    faces.set_sans_serif_family("Installed");
}

#[test]
fn the_gallery_shows_the_whole_reason_of_a_greyed_tool() {
    // The app draws in the font it ships, whatever the system has.
    install_narrow_font();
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

#[test]
fn the_back_button_lies_inside_the_outline_of_the_title_box() {
    let mut shell = assembly();
    shell.workspace_msg("partinplace:1");
    shell.settle();
    shell.msg("drawer");
    let back = shell
        .text_bounds("\u{2039} Back to Untitled 2")
        .expect("the drawer shows the title box");
    let button = back.x - 6.0;
    let edge = workspace_kit::view_frame::FLOAT_MARGIN;
    assert!(
        button >= edge + 2.0,
        "the button starts at {button}, the box at {edge}"
    );
}
