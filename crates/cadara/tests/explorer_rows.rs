//! The rows of folders on the project page.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The page of an empty project.
fn project_page() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell
}

#[test]
fn a_new_folder_with_a_taken_name_gets_the_next_free_number() {
    let mut shell = project_page();
    for _ in 0..3 {
        shell.msg("newfolder:Parts");
    }
    let names: Vec<String> = shell.folders().into_iter().map(|(path, _)| path).collect();
    assert_eq!(names, ["/Parts", "/Parts (2)", "/Parts (3)"]);
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn the_folders_above_a_kept_draft_are_marked_after_a_restart() {
    let mut shell = project_page();
    shell.msg("newfolder:Plain");
    shell.msg("newdoc:Outer/Inner");
    shell.workspace_msg("add:datum");
    shell.quit();
    shell.restart();
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    let marked = [("/Outer", true), ("/Outer/Inner", true), ("/Plain", false)];
    assert_eq!(
        shell.folders(),
        marked.map(|(path, drafted)| (path.to_owned(), drafted))
    );
}

#[test]
fn choosing_rename_from_a_folder_menu_keeps_the_new_folder_name() {
    let mut shell = project_page();
    shell.resize(390.0, 844.0);
    shell.msg("newfolder:HoldMe");
    shell.settle_page();
    let add = shell
        .text_bounds("+ New folder")
        .expect("the folder button");
    shell.page_tap(add.center());
    shell.page_type("Survive");
    hold(&mut shell, "HoldMe");
    assert_eq!(shell.folders().len(), 1);
    let rename = shell.text_bounds("Rename").expect("the menu command");
    shell.page_tap(rename.center());
    shell.page_type("Other");
    shell.page_key("Enter");
    let names: Vec<_> = shell.folders().into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["/Other", "/Survive"]);
}

#[test]
fn starting_a_folder_keeps_the_rename_in_the_project_heading() {
    let mut shell = project_page();
    shell.resize(390.0, 844.0);
    shell.msg("renameproject:0");
    shell.msg("draft:Survive");
    shell.settle_page();
    let add = shell
        .text_bounds("+ New folder")
        .expect("the folder button");
    shell.page_tap(add.center());
    shell.page_type("Other");
    shell.page_key("Enter");
    assert!(shell.projects_dir().join("Survive").is_dir());
    assert_eq!(shell.folders(), [("/Other".to_owned(), false)]);
}

fn hold(shell: &mut ShellHarness, label: &str) {
    use iced::touch::{Event, Finger};
    let row = shell.text_bounds(label).expect("the existing folder");
    let id = Finger(1);
    let position = row.center();
    shell.page_event(&iced::Event::Touch(Event::FingerPressed { id, position }));
    std::thread::sleep(icara::pointer::LONG_PRESS);
    shell.page_event(&iced::Event::Window(iced::window::Event::RedrawRequested(
        iced::time::Instant::now(),
    )));
    shell.page_event(&iced::Event::Touch(Event::FingerLifted { id, position }));
    shell.settle_page();
}

fn tap(shell: &mut ShellHarness, label: &str) {
    let point = shell
        .text_bounds(label)
        .unwrap_or_else(|| panic!("{label}: {:?}", shell.texts()))
        .center();
    shell.page_tap(point);
}

#[test]
fn moving_a_document_follows_the_renamed_destination_and_its_children() {
    for (new_name, target, expected) in [
        ("Survive", "Shop", "/Survive/Untitled 1"),
        ("Survive", "Shop / Inner", "/Survive/Inner/Untitled 1"),
        ("Taken", "Shop", "/Untitled 1"),
    ] {
        let mut shell = project_page();
        shell.resize(390.0, 844.0);
        shell.msg("newfolder:Shop");
        shell.msg("newfolder:Taken");
        shell.msg("newdoc");
        shell.msg("newdoc:Shop/Inner");
        shell.msg("tab:0");
        shell.settle_page();
        hold(&mut shell, "Shop");
        tap(&mut shell, "Rename");
        shell.page_type(new_name);
        shell.ui_msg("docmenu:0");
        shell.settle_page();
        tap(&mut shell, "Move to");
        tap(&mut shell, target);
        let view = shell.project_view().expect("the project is open");
        let paths: Vec<_> = view
            .documents()
            .filter_map(|doc| doc.path().map(ToString::to_string))
            .collect();
        assert!(
            paths.iter().any(|path| path == expected),
            "{expected}: {paths:?}"
        );
        assert_eq!(paths.len(), 2);
        assert!(shell.folders().iter().any(|(path, _)| path == "/Taken"));
        if new_name == "Survive" {
            assert!(paths.iter().any(|path| path == "/Survive/Inner/Untitled 2"));
            assert!(shell
                .folders()
                .iter()
                .all(|(path, _)| !path.starts_with("/Shop")));
        } else {
            assert!(shell.file_banner().is_some());
            assert!(paths.iter().any(|path| path == "/Shop/Inner/Untitled 2"));
        }
    }
}

/// "Shop" is already a folder beside the document. The menu is opened
/// while the field is still showing that conflicting name.
fn refused_document_rename(menu: &str, commands: &[&str]) {
    let mut shell = project_page();
    shell.resize(390.0, 844.0);
    shell.msg("newfolder:Shop");
    shell.msg("newdoc");
    shell.msg("newdoc:Shop/Inner");
    shell.msg("tab:0");
    shell.settle_page();
    hold(&mut shell, "Untitled 1");
    tap(&mut shell, "Rename");
    shell.page_type("Shop");
    shell.ui_msg(menu);
    shell.settle_page();
    for command in commands {
        tap(&mut shell, command);
    }

    assert!(shell.file_banner().is_some(), "{:?}", shell.texts());
    assert!(!shell.shows_text("Delete Untitled 1?"));
    let view = shell.project_view().expect("the project is open");
    let mut paths: Vec<_> = view
        .documents()
        .filter_map(|doc| doc.path().map(ToString::to_string))
        .collect();
    paths.sort();
    assert_eq!(paths, ["/Shop/Inner/Untitled 2", "/Untitled 1"]);
}

#[test]
fn a_refused_document_rename_stops_the_pending_move() {
    refused_document_rename("docmenu:0", &["Move to", "Shop / Inner"]);
}

#[test]
fn a_refused_document_rename_stops_the_pending_creation() {
    refused_document_rename("pagemenu", &["New part here"]);
}

#[test]
fn a_refused_document_rename_stops_the_pending_delete_prompt() {
    refused_document_rename("docmenu:0", &["Delete"]);
}

#[test]
fn enter_closes_a_menu_opened_before_the_folder_rename() {
    let mut shell = project_page();
    shell.resize(390.0, 844.0);
    shell.msg("newfolder:Shop");
    shell.msg("newdoc:Shop/Inner");
    shell.msg("tab:0");
    shell.settle_page();
    hold(&mut shell, "Shop");
    tap(&mut shell, "Rename");
    shell.page_type("Survive");
    hold(&mut shell, "1 item");
    assert!(shell.shows_text("Delete"));
    shell.page_key("Enter");
    assert!(!shell.shows_text("Delete"));
    assert!(shell
        .folders()
        .iter()
        .any(|(path, _)| path == "/Survive/Inner"));
}

#[test]
fn a_long_move_menu_scrolls_to_the_last_folder_on_a_phone() {
    let mut shell = project_page();
    shell.resize(360.0, 640.0);
    for n in 10..28 {
        shell.msg(&format!("newfolder:Shop{n}"));
    }
    shell.msg("newdoc");
    shell.msg("tab:0");
    shell.ui_msg("docmenu:0");
    shell.settle_page();
    tap(&mut shell, "Move to");
    let list = *shell.scrollers().last().expect("the destinations scroll");
    assert!(list.x >= 0.0 && list.x + list.width <= 360.0);
    shell.page_swipe_up(list);
    shell.page_tap(iced::Point::new(
        list.center_x(),
        list.y + list.height - 22.0,
    ));
    let view = shell.project_view().unwrap();
    let path = view.documents().next().unwrap().path().unwrap().to_string();
    assert_eq!(path, "/Shop27/Untitled 1");
}

#[test]
fn collapsed_rows_count_only_immediate_children_in_name_order() {
    let mut shell = project_page();
    shell.msg("newdoc");
    shell.change_project(|view, cb| {
        for i in (0..100).rev() {
            let path = format!("/Box {i:02}");
            view.create_folder(cb, path.try_into().unwrap()).unwrap();
        }
        for path in [
            "/Box 01/Plate",
            "/Box 01/Parts/Leg",
            "/Box 01/Parts/Foot",
            "/Box 02/Top",
        ] {
            let _doc = view
                .create_document::<modeling_module::ModelingModule>(cb, path.try_into().unwrap());
        }
    });
    shell.msg("tab:0");
    let view = shell.project_view().unwrap();
    let folders = view.folders();
    let mut expected = Vec::new();
    for folder in folders
        .iter()
        .filter(|f| f.parent() == project::FolderPath::Root)
    {
        let parent = project::FolderPath::Path(folder.clone());
        let subfolders = folders.iter().filter(|f| f.parent() == parent).count();
        let docs = view
            .documents()
            .filter(|d| d.path().is_some_and(|p| p.parent() == parent))
            .count();
        expected.push(folder.get_name().into_owned());
        expected.push(match subfolders + docs {
            1 => "1 item".to_owned(),
            count => format!("{count} items"),
        });
    }
    let actual: Vec<_> = shell
        .texts()
        .into_iter()
        .filter(|text| {
            text.starts_with("Box ") || text.ends_with(" item") || text.ends_with(" items")
        })
        .collect();
    assert_eq!(actual, expected);
    shell.msg("pagefilter:Box_01");
    assert!(shell.shows_text("2 items"));
    assert!(!shell.shows_text("Box 02"));
}
