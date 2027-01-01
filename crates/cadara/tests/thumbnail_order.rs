//! Missing thumbnails render in the order someone looks at them, and none starts while the user
//! waits for a model.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::path::Path;
use workspace_kit::document_order::{document_order, Group, Placed};

/// The page of the example project, with none of its thumbnails rendered.
fn example_page() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell
}

/// The documents of the example project as its page lists them, main assembly, other assemblies
/// and parts, with how many of them are assemblies.
fn rows(shell: &ShellHarness) -> (Vec<String>, usize) {
    let view = shell.page_view();
    let placed = Placed::of(&view);
    let mut rows: Vec<_> = view
        .documents()
        .map(|d| (placed.group(d.kind(), d.primary()), d.name().into_owned()))
        .collect();
    rows.sort_by(|a, b| document_order((a.0, &a.1), (b.0, &b.1)));
    let assemblies = rows.iter().filter(|row| row.0 < Group::Part).count();
    (rows.into_iter().map(|row| row.1).collect(), assemblies)
}

/// The documents of the next `count` thumbnails.
fn next(shell: &mut ShellHarness, count: usize) -> Vec<String> {
    (0..count)
        .filter_map(|_| shell.render_next_document())
        .collect()
}

#[test]
fn a_project_page_gets_its_thumbnails_from_top_to_bottom() {
    let mut shell = example_page();
    shell.draw_scrolled(0.0);
    let (rows, _) = rows(&shell);
    assert_eq!(next(&mut shell, 3), rows[..3]);
}

#[test]
fn the_rows_scrolled_into_view_get_their_thumbnails_first() {
    let mut shell = example_page();
    shell.draw_scrolled(-1000.0);
    let (rows, _) = rows(&shell);
    let first = next(&mut shell, 3);
    let end = &rows[rows.len() / 2..];
    assert!(
        first.iter().all(|name| end.contains(name)),
        "{first:?} are in view at the end of the page"
    );
}

#[test]
fn an_assembly_in_view_follows_the_parts_in_view_in_the_browser() {
    let mut shell = example_page();
    shell.build_parts_first();
    shell.draw_scrolled(0.0);
    let (rows, assemblies) = rows(&shell);
    let first = next(&mut shell, rows.len());
    assert_eq!(first.len(), rows.len());
    assert_eq!(first[..3], rows[assemblies..][..3], "the parts in view");
    let view = shell.page_view();
    let name = |data| {
        let document = view.open_document(view.owner_of(data)?)?;
        Some(document.name().into_owned())
    };
    let place = |name: &str| first.iter().position(|n| n == name).expect("it renders");
    for document in view.documents() {
        for part in view.references(document.primary()) {
            let part = name(part).expect("the project holds what it places");
            assert!(place(&part) < place(&document.name()), "{first:?}");
        }
    }
}

#[test]
fn opening_a_project_while_its_card_is_made_shows_the_rows_first_in_the_browser() {
    let mut shell = ShellHarness::new();
    shell.restart();
    shell.build_parts_first();
    shell.resize(1440.0, 900.0);
    for _ in 0..4 {
        assert!(
            !shell.run_thumbnail_job(),
            "the lamp on the card needs all its parts"
        );
    }
    shell.msg("openproject:0");
    shell.draw_scrolled(0.0);
    let (rows, assemblies) = rows(&shell);
    assert_eq!(next(&mut shell, 3), rows[assemblies..][..3]);
}

#[test]
fn the_documents_of_the_open_folder_render_before_the_main_one_and_the_others() {
    let mut shell = example_page();
    shell.msg("newfolder:Small");
    shell.msg("newdoc:Small");
    shell.show_folder("Small");
    let (rows, _) = rows(&shell);
    assert_eq!(next(&mut shell, 2), ["Untitled 1", &rows[0]]);
}

#[test]
fn a_document_changed_while_its_thumbnail_waits_renders_once() {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    shell.workspace_msg("editparamvalue:thickness");
    shell.workspace_msg("paramexpr:40");
    shell.workspace_msg("paramcommit");
    shell.settle();
    shell.msg("home");
    let mut rendered: Vec<_> = std::iter::from_fn(|| shell.render_next_document()).collect();
    rendered.sort();
    let mut once = rendered.clone();
    once.dedup();
    assert!(!rendered.is_empty());
    assert_eq!(rendered, once);
}

#[test]
fn an_open_draft_keeps_thumbnails_from_starting() {
    let mut shell = example_page();
    assert!(shell.starts_thumbnails(), "the Projects page shows them");
    shell.msg("opendoc:0");
    shell.settle();
    assert!(shell.starts_thumbnails(), "the document is built");
    shell.workspace_msg("add:extrude");
    assert!(!shell.starts_thumbnails(), "a draft is open");
    shell.msg("tab:0");
    assert!(shell.starts_thumbnails(), "its tab is no longer on screen");
}

#[test]
fn coming_back_to_the_page_from_an_unchanged_document_asks_for_nothing_again() {
    let mut shell = example_page();
    let documents = shell.thumbnails().len();
    let waiting = shell.thumbnails_asked_for();
    assert!(waiting >= documents, "{waiting} for {documents} documents");
    let mut come_back = || {
        shell.msg("opendoc:0");
        let before = shell.thumbnails_asked_for();
        shell.msg("tab:0");
        shell.thumbnails_asked_for() - before
    };
    // The first time asks for the document and those placing it.
    come_back();
    assert_eq!(come_back(), 0, "of {documents} documents");
}
