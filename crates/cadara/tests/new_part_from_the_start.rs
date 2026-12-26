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

/// Where the button that starts a part shows, `None` without one.
fn button(shell: &ShellHarness) -> Option<iced::Rectangle> {
    shell.text_bounds("+ New part")
}

#[test]
fn the_button_opens_an_empty_part_in_a_project_of_its_own() {
    for size in [DESKTOP, PHONE] {
        let mut shell = first_launch(size);
        for name in ["Untitled 1", "Untitled 2"] {
            let new = button(&shell).expect("the button shows");
            shell.page_click(new.center());
            shell.settle_page();
            assert_eq!(shell.tab_kind(), Some("Part"));
            assert_eq!(shell.shown_tab().as_deref(), Some(name));
            let view = shell.project_view().expect("it is open");
            assert_eq!(view.documents().count(), 1);
            shell.msg("home");
            shell.settle_page();
            assert!(shell.text_bounds(name).is_some(), "{name} is recent");
        }
    }
}

#[test]
fn the_button_is_in_the_header_where_that_has_room_else_first_on_the_page() {
    // A tablet held upright and a window as narrow as the header gets have no room.
    let sizes = [(DESKTOP, true), ((900.0, 700.0), true)];
    let small = [
        ((820.0, 1180.0), false),
        ((610.0, 900.0), false),
        (PHONE, false),
    ];
    for (size, header) in sizes.into_iter().chain(small) {
        for lesson in [true, false] {
            let mut shell = if lesson {
                first_launch(size)
            } else {
                ShellHarness::new()
            };
            shell.density(size.0 < 900.0);
            shell.resize(size.0, size.1);
            shell.settle_page();
            let new = button(&shell).expect("the button shows");
            let import = shell.text_bounds("Import").expect("the pill shows");
            let beside = (new.center_y() - import.center_y()).abs() < 2.0;
            assert_eq!(beside, header, "{size:?} {lesson}: {new:?} {import:?}");
            assert!(new.y + new.height < 200.0, "{size:?} {lesson}: {new:?}");
            for heading in ["Recent projects", "Learning Center"] {
                let below = shell.text_bounds(heading).expect("the section shows");
                assert!(new.y < below.y, "{size:?} {lesson}: {heading}");
            }
        }
    }
}

#[test]
fn only_the_home_page_has_the_button() {
    for size in [DESKTOP, PHONE] {
        let mut shell = first_launch(size);
        shell.msg("openproject:0");
        shell.settle_page();
        assert!(button(&shell).is_none(), "the page of a project");
        shell.msg("nav:1");
        shell.settle_page();
        assert!(button(&shell).is_none(), "the page of a collection");
    }
}

#[test]
fn without_a_project_one_button_opens_a_part() {
    for size in [DESKTOP, PHONE] {
        let mut shell = ShellHarness::new();
        shell.resize(size.0, size.1);
        // The examples are a project too.
        shell.msg("delproject:0");
        shell.msg("confirmdelproject");
        shell.settle_page();
        assert!(button(&shell).is_none(), "it would say the same twice");
        let part = shell.text_bounds("New part").expect("the button shows");
        let project = shell.text_bounds("New project").expect("the button shows");
        assert!(part.x < project.x);
        assert!(part.y + part.height < size.1, "it needs no scrolling");
        shell.page_click(part.center());
        shell.settle_page();
        assert_eq!(shell.shown_tab().as_deref(), Some("Untitled 1"));
    }
}

#[test]
fn the_lessons_offered_to_a_new_user_leave_the_button_at_the_top() {
    let mut shell = first_launch(PHONE);
    shell.msg("delproject:0");
    shell.msg("confirmdelproject");
    shell.settle_page();
    let new = button(&shell).expect("the lessons push the other one down");
    assert!(new.y < 100.0, "{new:?}");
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

/// A desktop window with a part made by the button on screen.
fn part_by_the_button() -> ShellHarness {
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
fn a_project_of_the_button_is_renamed_with_its_part() {
    let mut shell = part_by_the_button();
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
    let mut shell = part_by_the_button();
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
    let mut shell = part_by_the_button();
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
    // Named after the button made it, also like its part.
    for name in ["Kitchen", "hook"] {
        let mut shell = part_by_the_button();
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
    let mut shell = part_by_the_button();
    let was = names(&shell);
    let index = listed(&mut shell);
    shell.msg(&format!("openproject:{index}"));
    shell.msg("newdoc");
    assert_eq!(names(&shell), [was[0].as_str(), "Untitled 2"]);
    rename(&mut shell, "hook");
    assert_eq!(names(&shell), [was[0].as_str(), "hook"]);
}
