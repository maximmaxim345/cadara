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

/// A black and a white pixel side by side.
const PIXELS: &[u8] = b"\x89PNG\x0d\x0a\x1a\x0a\x00\x00\x00\x0dIHDR\x00\x00\x00\x02\x00\x00\x00\x01\x08\x00\x00\x00\x00\xd1I V\x00\x00\x00\x0bIDATx\xdac`\xf8\x0f\x00\x01\x02\x01\x00\xd1\x1a\xcb\x8f\x00\x00\x00\x00IEND\xaeB`\x82";

#[test]
fn an_image_that_opens_ends_the_error_of_the_one_before() {
    let folder = std::env::temp_dir().join(format!("cadara-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let path = folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        format!("image:{}", path.display())
    };
    let broken = write("broken.png", b"no picture");
    let good = write("board.png", PIXELS);

    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg(&broken);
    let banner = shell.file_banner().expect("the broken image says so");
    assert!(banner.starts_with("Adding the image failed."), "{banner}");
    shell.workspace_msg(&good);
    assert_eq!(shell.file_banner(), None);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The shell with a part in a window of `width` by `height` whose last export failed, and the
/// banner's text.
fn after_a_failed_export(width: f32, height: f32) -> (ShellHarness, String) {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    // Export needs a body to open.
    shell.workspace_msg("add:coil");
    shell.workspace_msg("axis:z");
    shell.workspace_msg("accept");
    shell.settle();
    let missing = shell.projects_dir().join("missing").join("part.stl");
    shell.workspace_msg(&format!("export:stl:{}", missing.display()));
    shell.finish_export();
    let banner = shell
        .file_banner()
        .expect("the failed export shows")
        .to_owned();
    (shell, banner)
}

/// Presses the close button right of the message `banner`.
fn close_banner(shell: &mut ShellHarness, banner: &str) {
    let message = shell.text_bounds(banner).expect("the banner shows");
    let beside = iced::Point::new(message.x + message.width + 40.0, message.center_y());
    shell.click_at(beside);
}

#[test]
fn a_failure_shows_above_an_open_bottom_sheet_until_closed() {
    let (mut shell, banner) = after_a_failed_export(390.0, 844.0);
    for (open, title, close) in [
        ("add:datum", "Datum", "cancel"),
        ("export", "Export", "cancel"),
    ] {
        shell.workspace_msg(open);
        let message = shell
            .text_bounds(&banner)
            .unwrap_or_else(|| panic!("the banner shows with {title} open"));
        let sheet = shell.text_bounds(title).expect("the sheet is open");
        assert!(
            message.y > 0.0 && message.y + message.height < sheet.y,
            "{message:?} above {title} at {sheet:?}"
        );
        shell.workspace_msg(close);
    }

    shell.workspace_msg("export");
    close_banner(&mut shell, &banner);
    assert_eq!(shell.file_banner(), None, "its close button takes a tap");
}

#[test]
fn a_failure_shows_beside_an_open_side_sheet() {
    let (mut shell, banner) = after_a_failed_export(844.0, 390.0);
    shell.workspace_msg("add:datum");
    let message = shell.text_bounds(&banner).expect("the banner shows");
    assert!(
        message.x > 320.0 && message.x + message.width < 800.0,
        "{message:?} right of the sheet, with room for its close button"
    );
    close_banner(&mut shell, &banner);
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn a_failure_and_a_notice_show_together_above_the_open_drawer() {
    let (mut shell, banner) = after_a_failed_export(390.0, 844.0);
    shell.msg("drawer");
    let notice = "Extrude 1 uses Sketch 1, so it must stay after it.";
    shell.show_notice(notice);
    let texts = shell.texts();
    let at = |text: &str| texts.iter().position(|t| t == text);
    let drawer = at("Design");
    assert!(
        drawer.is_some() && at(notice) > drawer && at(&banner) > drawer,
        "{texts:#?}"
    );
}
