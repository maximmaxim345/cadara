//! The way from the home page to an empty part (`docs/specs/projects.md`).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

const DESKTOP: (f32, f32) = (1440.0, 900.0);
const PHONE: (f32, f32) = (390.0, 844.0);

fn first_launch((width, height): (f32, f32)) -> ShellHarness {
    let mut shell = ShellHarness::first_launch();
    shell.resize(width, height);
    shell.settle_page();
    shell
}

#[test]
fn the_first_card_opens_an_empty_part_in_a_project_of_its_own() {
    for size in [DESKTOP, PHONE] {
        let mut shell = first_launch(size);
        let new = shell.text_bounds("+ New part").expect("the card shows");
        let example = shell.text_bounds("Examples").expect("the project shows");
        assert!(new.x < example.x || new.y < example.y, "it is the first");
        assert!(new.y + 100.0 < size.1, "no scrolling brings it up: {new:?}");
        for name in ["Untitled 1", "Untitled 2"] {
            let card = shell.text_bounds("+ New part").expect("the card shows");
            shell.page_click(card.center());
            shell.settle_page();
            assert_eq!(shell.tab_kind(), Some("Part"));
            assert_eq!(shell.shown_tab().as_deref(), Some(name));
            assert_eq!(
                shell
                    .project_view()
                    .expect("it is open")
                    .documents()
                    .count(),
                1
            );
            shell.msg("home");
            shell.settle_page();
            assert!(shell.text_bounds(name).is_some(), "{name} is recent");
        }
    }
}

#[test]
fn without_a_project_the_first_button_opens_a_part_too() {
    let mut shell = ShellHarness::new();
    shell.resize(DESKTOP.0, DESKTOP.1);
    // The examples are a project too.
    shell.msg("delproject:0");
    shell.msg("confirmdelproject");
    shell.settle_page();
    let part = shell.text_bounds("New part").expect("the button shows");
    let project = shell.text_bounds("New project").expect("the button shows");
    assert!(part.x < project.x);
    shell.page_click(part.center());
    shell.settle_page();
    assert_eq!(shell.shown_tab().as_deref(), Some("Untitled 1"));
}

/// The names of the documents made one after the other by `messages` in a project called `name`.
fn made(name: Option<&str>, messages: &[&str]) -> Vec<String> {
    let mut shell = ShellHarness::new();
    shell.resize(DESKTOP.0, DESKTOP.1);
    shell.msg("newproject:Personal");
    if let Some(name) = name {
        shell.msg("renameproject:0");
        shell.msg(&format!("draft:{name}"));
        shell.msg("submitdraft");
    }
    for message in messages {
        shell.msg("tab:0");
        shell.msg(message);
    }
    let mut names = shell.document_names();
    names.sort();
    names
}

#[test]
fn the_first_part_is_named_like_its_project() {
    assert_eq!(
        made(Some("Hook"), &["newdoc", "newdoc"]),
        ["Hook", "Untitled 1"]
    );
    assert_eq!(
        made(Some("Hook"), &["newassembly", "newdoc"]),
        ["Untitled 1", "Untitled 2"]
    );
    assert_eq!(made(None, &["newdoc"]), ["Untitled 1"]);
}
