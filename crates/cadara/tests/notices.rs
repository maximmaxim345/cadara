//! Where the shell shows the notices a workspace asks for.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

#[test]
fn a_notice_shows_above_the_open_drawer_on_a_phone() {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("drawer");
    let notice = "Extrude 1 uses Sketch 1, so it must stay after it.";
    shell.show_notice(notice);

    let texts = shell.texts();
    let at = |text: &str| {
        texts
            .iter()
            .position(|t| t == text)
            .unwrap_or_else(|| panic!("the window shows `{text}` in {texts:#?}"))
    };
    assert!(
        at(notice) > at("Design"),
        "the notice stacks above the drawer that holds the Design panel"
    );
}

/// A phone with the drawer open over a part of eight parameters, whose rows fill the drawer.
fn phone_with_full_drawer() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for n in 1..=8 {
        shell.workspace_msg(&format!("addparam:p{n}={n}"));
    }
    shell.key("Escape");
    shell.msg("drawer");
    shell
}

#[test]
fn a_tap_on_the_notice_above_the_drawer_reaches_the_row_under_it() {
    let notice = "Extrude 1 uses Sketch 1, so it must stay after it.";
    let mut shell = phone_with_full_drawer();
    let before = shell.dump();
    shell.show_notice(notice);
    // The left end of the notice lies over the name of a parameter row, its middle over the
    // row's value field.
    let bounds = shell
        .text_bounds(notice)
        .expect("the window shows the notice");
    let at = iced::Point::new(bounds.x + 8.0, bounds.center_y());
    shell.click_at(at);
    let through_notice = shell.dump();

    let mut shell = phone_with_full_drawer();
    shell.click_at(at);
    let without_notice = shell.dump();
    assert_ne!(
        before, without_notice,
        "the tap lands on a row of the drawer"
    );
    assert_eq!(
        through_notice, without_notice,
        "the tap acts on the row as if no notice showed"
    );
}
