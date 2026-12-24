//! The projection the user chose is saved with the camera of a document
//! (`docs/specs/saved-format.md` section 6), also in a view nobody moved.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

const WINDOW: iced::Size = iced::Size::new(1280.0, 800.0);

/// A project whose only document, made by `new`, is on screen in tab 1.
fn empty_document(new: &str) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(WINDOW.width, WINDOW.height);
    shell.msg("newproject:Projection test");
    shell.msg(new);
    shell.settle();
    shell
}

fn is_orthographic(shell: &ShellHarness) -> bool {
    shell
        .camera()
        .expect("the view has a camera")
        .is_orthographic()
}

/// Leaves the document on screen as `leave` says and opens it again.
fn reopen(shell: &mut ShellHarness, leave: &str) {
    match leave {
        "close the tab" => {
            shell.msg("closetab:1");
            shell.msg("tab:0");
        }
        "quit" => {
            shell.close_window();
            shell.restart();
            shell.resize(WINDOW.width, WINDOW.height);
            shell.msg("openproject:0");
        }
        _ => unreachable!("no such way to leave: {leave}"),
    }
    shell.msg("opendoc:0");
    shell.settle();
}

/// Draws a sketch of 40 by 25 and extrudes it by 8 as the first body of the Part on screen.
fn add_first_body(shell: &mut ShellHarness) {
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("tool:rect");
    for corner in [[0.0, 0.0, 0.0], [40.0, 25.0, 0.0]] {
        shell.settle_view();
        let camera = shell.camera().expect("the view has a camera");
        let at = camera
            .world_to_screen(corner, iced::Rectangle::with_size(WINDOW))
            .expect("the corner lies in front of the camera");
        shell.click_view(at);
    }
    shell.workspace_msg("finish");
    shell.settle();
    shell.workspace_msg("add:extrude");
    shell.workspace_msg("value:8");
    shell.workspace_msg("accept");
    shell.settle();
    let height = shell.drawn_height().expect("the Part has a body");
    assert!((height - 8.0).abs() < 1e-6, "{height}");
}

#[test]
fn a_projection_chosen_in_an_empty_document_opens_again() {
    for new in ["newdoc", "newassembly"] {
        for leave in ["close the tab", "quit"] {
            let mut shell = empty_document(new);
            shell.workspace_msg("projection");
            assert!(is_orthographic(&shell));
            reopen(&mut shell, leave);
            assert!(is_orthographic(&shell), "{new}, {leave}");
            shell.workspace_msg("projection");
            reopen(&mut shell, leave);
            assert!(!is_orthographic(&shell), "back, {new}, {leave}");
        }
    }
}

#[test]
fn the_first_body_keeps_the_chosen_projection() {
    for leave in ["close the tab", "quit"] {
        for reopened in [false, true] {
            let mut shell = empty_document("newdoc");
            shell.workspace_msg("projection");
            if reopened {
                reopen(&mut shell, leave);
            }
            let before = shell.camera().expect("the view has a camera");
            add_first_body(&mut shell);
            assert!(is_orthographic(&shell), "{leave}, {reopened}");
            let framed = shell.camera().expect("the view has a camera");
            assert_ne!(framed.target, before.target, "the body is framed");
            reopen(&mut shell, leave);
            assert!(is_orthographic(&shell), "reopened, {leave}, {reopened}");
        }
    }
}

#[test]
fn leaving_an_untouched_empty_document_writes_nothing() {
    for new in ["newdoc", "newassembly"] {
        for toggles in [0, 2] {
            let mut shell = empty_document(new);
            for _ in 0..toggles {
                shell.workspace_msg("projection");
            }
            let before = shell.log_len();
            shell.msg("home");
            assert_eq!(shell.log_len(), before, "home, {new}, {toggles}");
            shell.msg("tab:1");
            shell.settle();
            shell.page_hidden();
            assert_eq!(shell.log_len(), before, "page hidden, {new}, {toggles}");
            reopen(&mut shell, "close the tab");
            assert_eq!(shell.log_len(), before, "reopened, {new}, {toggles}");
            shell.close_window();
            assert_eq!(shell.log_len(), before, "quit, {new}, {toggles}");
        }
    }
}
