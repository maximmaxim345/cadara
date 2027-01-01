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

#[test]
fn a_change_ends_the_refusal_before_it_and_no_other_notice() {
    let mut shell = ShellHarness::new();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    let uses = vec!["d"; 16_000].join("+");
    shell.workspace_msg(&format!("addparam:d=1{}", "0".repeat(280)));
    shell.workspace_msg(&format!("addparam:sum={uses}"));
    shell.workspace_msg("delparam:d");
    let refusal = "Couldn't delete “d”. Replacing it with its value would make a formula too long. Simplify the formulas that use it first.";
    assert_eq!(shell.notice().as_deref(), Some(refusal));
    shell.workspace_msg("addparam:a=1");
    assert_eq!(shell.notice(), None);
    shell.workspace_msg("delparam:d");
    assert_eq!(shell.notice().as_deref(), Some(refusal));
    shell.msg("undo");
    assert_eq!(shell.notice(), None);

    shell.workspace_msg("delparam:d");
    let notice = "Bracket is ready.";
    shell.show_notice(notice);
    shell.workspace_msg("addparam:b=1");
    assert_eq!(shell.notice().as_deref(), Some(notice));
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
    check_notice_passes_input(ShellHarness::tap_at);
}

#[test]
fn a_click_on_the_notice_above_the_drawer_reaches_the_row_under_it() {
    check_notice_passes_input(ShellHarness::click_at);
}

fn check_notice_passes_input(press: fn(&mut ShellHarness, iced::Point)) {
    // The suggestion bar can switch between mouse and touch hints independently of the drawer.
    let selected = |shell: &ShellHarness| {
        shell
            .dump()
            .into_iter()
            .find(|line| line.starts_with("debug dump parameters: selected=Some("))
    };
    let notice = "Extrude 1 uses Sketch 1, so it must stay after it.";
    let mut shell = phone_with_full_drawer();
    let before = selected(&shell);
    shell.show_notice(notice);
    // The left end of the notice lies over the name of a parameter row, its middle over the
    // row's value field.
    let bounds = shell
        .text_bounds(notice)
        .expect("the window shows the notice");
    let at = iced::Point::new(bounds.x + 8.0, bounds.center_y());
    press(&mut shell, at);
    let through_notice = selected(&shell);

    let mut shell = phone_with_full_drawer();
    press(&mut shell, at);
    let without_notice = selected(&shell).expect("the press selects a parameter row");
    assert_ne!(
        before.as_ref(),
        Some(&without_notice),
        "the press changes the selection"
    );
    assert_eq!(
        through_notice,
        Some(without_notice),
        "the press selects the same row through the notice"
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
    let read = |shell: &mut ShellHarness, image: &str| {
        shell.workspace_msg(image);
        workspace_kit::background::finish();
        shell.settle();
    };
    read(&mut shell, &broken);
    let banner = shell.file_banner().expect("the broken image says so");
    assert!(banner.starts_with("Adding broken.png failed."), "{banner}");
    read(&mut shell, &good);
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
        ("add:datum", "Datum 1", "cancel"),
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

/// Fails a file operation in windows of several sizes and closes its banner in each, which lies
/// over none of `buttons` and leaves `shown` on screen.
fn assert_failures_close_beside(shell: &mut ShellHarness, buttons: &[&str], shown: &str) {
    for (width, height) in [
        (390.0, 844.0),
        (844.0, 390.0),
        (820.0, 1180.0),
        (1440.0, 900.0),
    ] {
        let window = format!("{width} x {height}");
        shell.resize(width, height);
        let banner = format!(
            "Import failed in a window of {window}. Repair the file in the program it comes from."
        );
        shell.fail_file(&banner);
        let message = shell
            .text_bounds(&banner)
            .unwrap_or_else(|| panic!("the banner shows at {window}"));
        for button in buttons {
            let button = shell
                .text_bounds(button)
                .unwrap_or_else(|| panic!("`{button}` shows at {window}"));
            assert!(
                !message.expand(12.0).intersects(&button),
                "{message:?} leaves the button at {button:?} free at {window}"
            );
        }
        close_banner(shell, &banner);
        assert_eq!(shell.file_banner(), None, "its button works at {window}");
        assert!(shell.shows_text(shown), "`{shown}` stays at {window}");
    }
}

/// The shell with a coil whose pitch is the parameter `rise`.
fn part_with_a_parameter() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for name in [
        "addparam:rise=12",
        "add:coil",
        "axis:z",
        "value:pitch=rise",
        "accept",
    ] {
        shell.workspace_msg(name);
    }
    shell.settle();
    shell
}

#[test]
fn a_failure_closes_over_the_modal_export_dialog() {
    let mut shell = part_with_a_parameter();
    shell.workspace_msg("export");
    assert_failures_close_beside(&mut shell, &["Cancel"], "Cancel");
}

#[test]
fn a_failure_closes_over_the_tool_gallery() {
    let mut shell = part_with_a_parameter();
    for opened in ["gallery", "gallery:more"] {
        shell.msg(opened);
        assert_failures_close_beside(&mut shell, &["All tools"], "All tools");
        shell.msg("gallery:close");
    }
}

#[test]
fn a_failure_leaves_the_buttons_of_a_question_free() {
    let mut shell = part_with_a_parameter();
    shell.workspace_msg("delparam:rise");
    assert_failures_close_beside(&mut shell, &["Cancel", "Delete"], "Cancel");
}

#[test]
fn a_notice_centers_over_the_suggestion_bar() {
    let mut shell = ShellHarness::new();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.show_notice(EXPORTED);
    for (width, height) in [(1440.0, 900.0), (960.0, 700.0)] {
        shell.resize(width, height);
        let beside_panels = notice_center(&shell);
        let more = shell.text_bounds("More").expect("the bar shows").center_x();
        shell.msg("drawer");
        let alone = notice_center(&shell);
        let moved = more - shell.text_bounds("More").expect("the bar shows").center_x();
        assert!((alone - width / 2.0).abs() < 2.0, "{alone} of {width}");
        assert!(
            moved > 100.0 && (beside_panels - alone - moved).abs() < 1.0,
            "the panels move the notice from {alone} to {beside_panels} and the bar by {moved}"
        );
        shell.msg("drawer");
    }
}

#[test]
fn a_notice_lies_beside_a_dialog_that_leaves_it_room() {
    let mut shell = ShellHarness::new();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:datum");
    shell.show_notice(EXPORTED);
    shell.resize(1440.0, 900.0);
    let accept = shell.text_bounds("Accept").expect("the dialog shows");
    let notice = shell.text_bounds(EXPORTED).expect("the notice shows");
    assert!(
        notice.x > accept.x + accept.width,
        "{notice:?} right of the dialog with {accept:?}"
    );

    shell.resize(960.0, 700.0);
    let panels = shell.text_bounds("Design").expect("the panels show");
    let notice = shell.text_bounds(EXPORTED).expect("the notice shows");
    assert!(
        notice.x > panels.x + panels.width && notice.center_x() < 700.0,
        "{notice:?} centers in the width right of the panels"
    );
}

const EXPORTED: &str = "Exported bracket.step";

fn notice_center(shell: &ShellHarness) -> f32 {
    let notice = shell.text_bounds(EXPORTED);
    notice.expect("the notice shows").center_x()
}
