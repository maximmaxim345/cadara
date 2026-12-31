//! What an assistive tool on macOS finds behind the view of the window
//! (`docs/specs/ux-core.md` 6.6), without one running: the test asks the view itself.
//!
//! A program of its own, since `AppKit` answers only on the main thread.

const NAME: &str = "the_view_answers_for_the_page";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let is = |flag: &str| args.iter().any(|arg| arg == flag);
    if is("--list") {
        if cfg!(all(debug_driver, target_os = "macos")) && !is("--ignored") {
            println!("{NAME}: test");
        }
    } else {
        #[cfg(all(debug_driver, target_os = "macos"))]
        the_view_answers_for_the_page();
    }
}

#[cfg(all(debug_driver, target_os = "macos"))]
fn the_view_answers_for_the_page() {
    use cadara_lib::harness::{Said, ShellHarness};

    #[track_caller]
    fn one<'a>(said: &'a [Said], title: &str) -> &'a Said {
        let mut all = said.iter().filter(|said| said.title == title);
        let first = all.next().unwrap_or_else(|| panic!("{title} in {said:#?}"));
        assert_eq!(all.next(), None, "one {title}");
        first
    }

    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:datum");
    shell.settle_page();
    assert_eq!(shell.told().nodes.len(), 1, "no tool asked yet");
    shell.put_behind_view();
    assert_eq!(shell.told().nodes.len(), 1, "making the view asks nothing");

    let said = shell.said_by_view();
    assert!(said.len() > 30, "{said:#?}");
    for (role, title) in [
        ("AXToolbar", "Tools"),
        ("AXTabGroup", "Documents"),
        ("AXButton", "Undo"),
        ("AXRadioButton", "Untitled 1"),
        ("AXButton", "Accept"),
    ] {
        assert_eq!(one(&said, title).role, role, "{title}");
    }
    let undo = one(&said, "Undo");
    assert!(!undo.enabled && undo.hit, "{undo:?}");
    let cancel = one(&said, "Cancel");
    assert!(cancel.enabled && cancel.hit, "{cancel:?}");
    let redo = one(&said, "Redo");
    assert!(!redo.help.is_empty(), "why it is greyed: {redo:?}");
    for area in said.iter().filter(|said| said.depth == 2) {
        assert!(
            area.place.width > 0.0 && area.place.height > 0.0,
            "{area:?}"
        );
    }
    let field = (said.iter())
        .find(|said| said.role == "AXTextField")
        .expect("the dialog has a number");
    assert!(field.value.ends_with("mm"), "{field:?}");

    for (percent, scale) in [(150, 1.5), (200, 2.0), (100, 1.0)] {
        shell.msg(&format!("interfacesize:{percent}"));
        shell.settle_page();
        assert!((shell.page_size().1 - scale).abs() < 0.001, "{percent} %");
        let said = shell.said_by_view();
        for title in ["Accept", "Cancel"] {
            let found = one(&said, title);
            let drawn = shell.text_bounds(title).expect("the button shows its name");
            let (found_at, drawn_at) = (found.place.center(), drawn.center());
            let off = found_at - iced::Point::new(drawn_at.x * scale, drawn_at.y * scale);
            assert!(
                off.x.abs() < 2.0 && off.y.abs() < 2.0 && found.place.width > drawn.width * scale,
                "{title} at {percent} %: {found:?}, drawn at {drawn:?}"
            );
            assert!(found.hit, "{title} at {percent} %");
        }
    }

    assert!(shell.act_in_view("Cancel", false));
    let focused = shell.focused_in_view().expect("the ring is on Cancel");
    assert_eq!(focused.title, "Cancel");
    assert!(shell.act_in_view("Cancel", true));
    let said = shell.said_by_view();
    assert!(said.iter().all(|said| said.title != "Accept"), "it closed");
    assert!(!shell.act_in_view("Undo", true), "a greyed one stays put");
    println!("{NAME}: ok");
}
