//! The `View` menu under the view cube turns to the sides the cube hides.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::time::{Duration, Instant};
use modeling_workspace::viewport::camera::StandardView;

/// Whether the camera, which turns over a few frames, comes to look along `view`.
fn turns_to(shell: &mut ShellHarness, view: StandardView) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        shell.settle();
        let camera = shell.camera().expect("a tab is on screen");
        let mut turned = camera.clone();
        turned.set_view(view);
        if camera.front().distance(turned.front()) < 1e-4 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn the_menu_looks_at_the_hidden_sides() {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    for document in ["opendoc:0", "opendoc:1"] {
        shell.msg(document);
        shell.settle();
        for (name, view) in [
            ("Bottom", StandardView::Bottom),
            ("Back", StandardView::Back),
            ("Left", StandardView::Left),
        ] {
            shell.click_text("View");
            shell.click_text("Look from");
            shell.click_text(name);
            assert!(turns_to(&mut shell, view), "{name} in {document}");
        }
    }
}
