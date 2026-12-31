//! How the view follows a dialog that opens and closes (`docs/specs/framing.md`).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

const PHONE: [f32; 2] = [390.0, 844.0];

/// The Part or the Assembly at `document` of the pair, framed in a window of `size`.
fn framed(document: usize, size: [f32; 2]) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(size[0], size[1]);
    shell.msg("openproject:0");
    shell.msg(&format!("opendoc:{document}"));
    shell.settle();
    shell.workspace_msg("fit");
    rests(&mut shell);
    shell
}

/// Lays the sheet out, then lets the camera frame beside it.
fn rests(shell: &mut ShellHarness) {
    shell.comes_to_rest();
    shell.settle();
}

fn width(shell: &ShellHarness) -> f32 {
    shell.scene_on_screen().expect("the scene is drawn").width
}

#[test]
fn a_closed_dialog_gives_the_scene_the_whole_free_view_again() {
    // The flat Part is as wide above a sheet, so it opens a floating dialog.
    for (document, opens, size) in [(0, "edit:1", [1000.0, 800.0]), (1, "joint", [375.0, 667.0])] {
        let mut shell = framed(document, size);
        let before = width(&shell);

        shell.workspace_msg(opens);
        rests(&mut shell);
        let beside = width(&shell);
        assert!(
            (beside / before - 1.0).abs() > 0.05,
            "{opens}: {beside} beside the dialog, {before} without"
        );

        shell.workspace_msg("cancel");
        rests(&mut shell);
        let after = width(&shell);
        assert!(
            (after - before).abs() < 1.0,
            "{opens}: {after} instead of {before}"
        );
    }
}

#[test]
fn an_opened_sheet_keeps_the_parts_clear_of_the_buttons_on_its_edge() {
    let mut shell = framed(1, PHONE);
    shell.workspace_msg("insertsrc:0");
    rests(&mut shell);
    shell.workspace_msg("accept");
    rests(&mut shell);

    shell.workspace_msg("joint");
    rests(&mut shell);

    let parts = shell.scene_on_screen().expect("the scene is drawn");
    let title = shell.text_bounds("All inputs").expect("the sheet is short");
    let buttons = title.y - 90.0;
    assert!(parts.y + parts.height < buttons, "{parts:?} {buttons}");
}

/// The tiles of the suggestion bar before `More`.
fn tiles(shell: &ShellHarness) -> Vec<String> {
    let mut texts = shell.texts();
    let more = texts.iter().rposition(|text| text == "More");
    texts.truncate(more.expect("the bar shows"));
    texts.split_off(texts.len() - 3)
}

#[test]
fn insert_leads_the_bar_until_something_else_is_selected() {
    let mut shell = framed(1, PHONE);
    shell.workspace_msg("insertsrc:0");
    rests(&mut shell);
    shell.workspace_msg("accept");
    rests(&mut shell);
    assert_eq!(tiles(&shell), ["Insert", "Joint", "Move"]);

    for part in ["part:1", "part:2"] {
        shell.workspace_msg(part);
        rests(&mut shell);
        assert_eq!(tiles(&shell)[0], "Joint", "{part}");
    }
}

/// A hole to measure is zoomed in on first, which leaves the rest of the part out of the view.
#[test]
fn measure_leaves_a_close_up_as_it_is() {
    for (document, size) in [(0, PHONE), (0, [1280.0, 800.0]), (1, [844.0, 390.0])] {
        for notches in [8.0, 40.0] {
            let mut shell = framed(document, size);
            let scene = shell.scene_on_screen().expect("the scene is drawn");
            let corner = iced::Point::new(scene.x + scene.width * 0.4, scene.center_y());
            shell.wheel_view(corner, notches);
            rests(&mut shell);
            let close = shell.camera();
            let scene = shell.scene_on_screen();
            assert!(
                scene.is_none_or(|scene| scene.width > size[0] || scene.height > size[1]),
                "{notches} notches in {size:?} show a part of it: {scene:?}"
            );

            shell.workspace_msg("measure");
            rests(&mut shell);
            assert!(shell.camera() == close, "{notches} in {size:?} opened");

            shell.workspace_msg("measure");
            rests(&mut shell);
            assert!(shell.camera() == close, "{notches} in {size:?} closed");
        }
    }
}

#[test]
fn measure_leaves_the_part_it_measures_in_view() {
    for (document, size) in [(0, [844.0, 390.0]), (1, [844.0, 390.0]), (1, PHONE)] {
        let mut shell = framed(document, size);
        let before = width(&shell);

        shell.workspace_msg("measure");
        rests(&mut shell);
        let free = shell.free_area().expect("the view has a free area");
        let scene = shell.scene_on_screen().expect("the scene is drawn");
        assert!(
            free.width < size[0] - 200.0 || free.height < size[1] - 200.0,
            "the panel takes room: {free:?} in {size:?}"
        );
        assert!(
            scene.is_within(&free.expand(1.0)),
            "document {document} in {size:?}: {scene:?} beside the panel in {free:?}"
        );

        shell.workspace_msg("measure");
        rests(&mut shell);
        let after = width(&shell);
        assert!((after - before).abs() < 1.0, "{after} instead of {before}");
    }
}

#[test]
fn a_part_closed_with_a_dialog_open_comes_back_framed_beside_it() {
    for size in [[1180.0, 820.0], PHONE] {
        let mut shell = ShellHarness::new();
        shell.resize(size[0], size[1]);
        shell.msg("newproject:Personal");
        shell.msg("newdoc");
        shell.settle_page();
        for msg in ["add:sketch", "plane:xy", "tool:rect"] {
            shell.workspace_msg(msg);
        }
        rests(&mut shell);
        // Off to one side, where the default view has the panels.
        for (x, y) in [(-83.0, -44.0), (-13.0, -19.0)] {
            let corner = shell.sketch_point(x, y);
            shell.page_click(corner);
        }
        for msg in ["finish", "add:extrude", "value:3", "accept", "add:fillet"] {
            shell.workspace_msg(msg);
            rests(&mut shell);
        }
        let corner = shell.world_point([-13.0, -44.0, 1.5]);
        shell.page_click(corner);
        rests(&mut shell);
        // The framing a document opens with, which is not saved.
        shell.workspace_msg("fit");
        rests(&mut shell);
        let before = width(&shell);

        shell.quit();
        shell.restart();
        shell.resize(size[0], size[1]);
        shell.msg("openproject:0");
        shell.msg("opendoc:0");
        rests(&mut shell);

        assert!(shell.shows_text("Fillet 1"), "the dialog is back");
        let free = shell.free_area().expect("the view has a free area");
        let scene = shell.scene_on_screen().expect("the scene is drawn");
        assert!(
            scene.is_within(&free.expand(1.0)),
            "{scene:?} in {free:?} of {size:?}"
        );
        assert!(
            (scene.width - before).abs() < 1.0,
            "{scene:?}, {before} wide before in {size:?}"
        );
    }
}
