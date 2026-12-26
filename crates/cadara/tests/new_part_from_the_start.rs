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

/// A desktop window with a part made by the card on screen.
fn part_by_the_card() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(DESKTOP.0, DESKTOP.1);
    shell.msg("newpart");
    shell
}

fn rename(shell: &mut ShellHarness, name: &str) {
    shell.msg("docrename");
    shell.msg(&format!("docname:{name}"));
    shell.msg("doccommit");
}

/// Shows the start page and gives where it lists the project of the tab on screen.
fn listed(shell: &mut ShellHarness) -> usize {
    let folder = shell.project_folder().to_path_buf();
    shell.msg("home");
    let path = folder.strip_prefix(shell.projects_dir());
    shell.project_index(&path.expect("it lies there").to_string_lossy())
}

fn rename_project(shell: &mut ShellHarness, name: &str) {
    let index = listed(shell);
    shell.msg(&format!("renameproject:{index}"));
    shell.msg(&format!("draft:{name}"));
    shell.msg("submitdraft");
}

/// What the project and the document of the tab on screen are called.
fn names(shell: &ShellHarness) -> [String; 2] {
    let folder = shell.project_folder().file_name().expect("it has a name");
    let project = folder.to_string_lossy().into_owned();
    [project, shell.shown_tab().expect("a tab is on screen")]
}

#[test]
fn a_project_of_the_card_is_renamed_with_its_part() {
    let mut shell = part_by_the_card();
    let was = names(&shell);
    assert_eq!(was[0], was[1]);
    rename(&mut shell, "hok");
    assert_eq!(names(&shell), ["hok", "hok"]);
    rename(&mut shell, "hook");
    assert_eq!(names(&shell), ["hook", "hook"]);
    // Another case is no other project on a disk that ignores it.
    rename(&mut shell, "Hook");
    assert_eq!(names(&shell), ["Hook", "Hook"]);

    shell.msg("undo");
    assert_eq!(names(&shell), ["hook", "hook"]);
    shell.msg("undo");
    shell.msg("undo");
    assert_eq!(names(&shell), was, "one step takes both names back");
    shell.msg("redo");
    assert_eq!(names(&shell), ["hok", "hok"]);

    shell.msg("home");
    shell.settle_page();
    assert!(shell.text_bounds("hok").is_some(), "the card has the name");
    assert!(shell.text_bounds(&was[0]).is_none());
}

#[test]
fn renaming_the_part_on_the_page_of_its_project_renames_the_project_too() {
    let mut shell = part_by_the_card();
    let was = names(&shell);
    let index = listed(&mut shell);
    shell.msg(&format!("openproject:{index}"));
    shell.msg("seldoc:0");
    shell.key("F2");
    shell.msg("draft:hook");
    shell.msg("submitdraft");
    shell.msg("tab:1");
    assert_eq!(names(&shell), ["hook", "hook"]);

    shell.msg("tab:0");
    shell.msg("undo");
    assert_eq!(shell.document_names(), [was[1].as_str()]);
    // The notice of the undo is on the page the project has now.
    shell.click_text("Redo");
    assert_eq!(shell.document_names(), ["hook"]);
    shell.msg("undo");
    shell.msg("tab:1");
    assert_eq!(names(&shell), was);
}

#[test]
fn a_taken_name_gets_a_number() {
    let mut shell = part_by_the_card();
    rename(&mut shell, "hook");
    shell.msg("newpart");
    let was = names(&shell);
    rename(&mut shell, "hook");
    assert_eq!(names(&shell), ["hook (2)", "hook"]);
    shell.msg("undo");
    assert_eq!(names(&shell), was);
}

#[test]
fn a_project_somebody_named_keeps_its_name() {
    // Named after the card made it, also like its part.
    for name in ["Kitchen", "hook"] {
        let mut shell = part_by_the_card();
        rename(&mut shell, "lamp");
        rename_project(&mut shell, name);
        shell.msg("tab:1");
        rename(&mut shell, "hook");
        rename(&mut shell, "shelf");
        assert_eq!(names(&shell), [name, "shelf"]);
        shell.msg("undo");
        assert_eq!(names(&shell), [name, "hook"]);
    }
}

#[test]
fn a_project_made_another_way_keeps_its_name() {
    for name in [None, Some("Hook")] {
        let mut shell = ShellHarness::new();
        shell.resize(DESKTOP.0, DESKTOP.1);
        shell.msg("newproject:Personal");
        if let Some(name) = name {
            shell.msg("renameproject:0");
            shell.msg(&format!("draft:{name}"));
            shell.msg("submitdraft");
        }
        shell.msg("newdoc");
        let project = names(&shell)[0].clone();
        rename(&mut shell, "lamp");
        assert_eq!(names(&shell), [project, "lamp".to_owned()]);
    }
}

#[test]
fn a_project_with_two_documents_keeps_its_name() {
    let mut shell = part_by_the_card();
    let was = names(&shell);
    let index = listed(&mut shell);
    shell.msg(&format!("openproject:{index}"));
    shell.msg("newdoc");
    assert_eq!(names(&shell), [was[0].as_str(), "Untitled 2"]);
    rename(&mut shell, "hook");
    assert_eq!(names(&shell), [was[0].as_str(), "hook"]);
}
