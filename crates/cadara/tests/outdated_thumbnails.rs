//! A thumbnail of the Projects page that shows something else than its project holds, as after
//! quitting with a tab open, renders again in the background.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::path::{Path, PathBuf};

/// The Assembly of the project `Pair`, which its card shows. It places the Part `Untitled 1`, a
/// plate as thick as its parameter `thickness`.
const MAIN: &str = "Untitled 2";

/// The shell on the project `Pair`, with every thumbnail rendered.
fn pair() -> ShellHarness {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    open_page(&mut shell);
    shell.render_thumbnails();
    shell
}

/// Shows the page of the first project with a card.
fn open_page(shell: &mut ShellHarness) {
    shell.msg("home");
    shell.msg("openproject:0");
}

/// Makes the plate `thickness` mm thick and leaves its tab open.
fn set_thickness(shell: &mut ShellHarness, thickness: u32) {
    open_page(shell);
    shell.msg("opendoc:0");
    shell.settle();
    shell.workspace_msg("editparamvalue:thickness");
    shell.workspace_msg(&format!("paramexpr:{thickness}"));
    shell.workspace_msg("paramcommit");
    shell.settle();
}

/// Starts the shell again, on the first page.
fn start(shell: &mut ShellHarness) {
    shell.restart();
    shell.resize(1440.0, 900.0);
}

/// How the assembly looks with the plate 40 mm thick, from a tab that was closed.
fn with_thick_plate() -> Vec<u8> {
    let mut shell = pair();
    set_thickness(&mut shell, 40);
    shell.msg("closetab:1");
    shell.render_thumbnails();
    picture(&shell).expect("the assembly renders")
}

fn picture(shell: &ShellHarness) -> Option<Vec<u8>> {
    shell.project_thumbnail("Pair", MAIN)
}

/// Copies the project `from` to `to` with its thumbnails left behind, as a file manager does.
fn copy_project(shell: &ShellHarness, from: &str, to: &str) {
    let to = shell.projects_dir().join(to);
    std::fs::create_dir_all(&to).expect("the projects folder is writable");
    std::fs::copy(
        storage::layout::log_path(&shell.projects_dir().join(from)),
        storage::layout::log_path(&to),
    )
    .expect("the projects folder is writable");
}

/// The projects whose thumbnails render now, in order.
fn rendered(shell: &mut ShellHarness) -> Vec<PathBuf> {
    std::iter::from_fn(|| shell.render_next_thumbnail()).collect()
}

#[test]
fn a_card_left_outdated_by_quitting_keeps_its_picture_until_the_new_one_is_there() {
    let thick = with_thick_plate();
    let mut shell = pair();
    let thin = picture(&shell).expect("the assembly renders");
    set_thickness(&mut shell, 40);
    shell.quit();
    start(&mut shell);

    assert_eq!(picture(&shell), Some(thin));
    assert_eq!(rendered(&mut shell), [PathBuf::from("Pair")]);
    assert_eq!(picture(&shell), Some(thick.clone()));

    start(&mut shell);
    assert_eq!(picture(&shell), Some(thick), "the new one is stored");
    assert!(rendered(&mut shell).is_empty(), "and known to be current");
}

#[test]
fn a_card_left_outdated_by_a_crash_renders_again() {
    let mut shell = pair();
    let thin = picture(&shell);
    set_thickness(&mut shell, 40);
    shell.msg("save");
    start(&mut shell);
    assert_eq!(rendered(&mut shell), [PathBuf::from("Pair")]);
    assert_ne!(picture(&shell), thin);
}

#[test]
fn a_project_left_as_it_was_renders_nothing_at_the_next_start() {
    let mut shell = pair();
    set_thickness(&mut shell, 40);
    set_thickness(&mut shell, 8);
    shell.quit();
    start(&mut shell);
    assert!(rendered(&mut shell).is_empty());
}

#[test]
fn a_project_page_renders_what_quitting_left_outdated_on_it() {
    let mut shell = pair();
    let assembly = shell.project_thumbnail("Pair", "Untitled 2");
    set_thickness(&mut shell, 40);
    shell.quit();
    start(&mut shell);
    open_page(&mut shell);
    shell.render_thumbnails();
    assert_ne!(shell.project_thumbnail("Pair", "Untitled 2"), assembly);
}

#[test]
fn a_document_undone_back_to_an_earlier_state_renders_again() {
    let mut shell = pair();
    let assembly = shell.project_thumbnail("Pair", "Untitled 2");
    shell.msg("deldoc:0");
    shell.msg("confirmdel");
    open_page(&mut shell);
    shell.render_thumbnails();
    assert_ne!(shell.project_thumbnail("Pair", "Untitled 2"), assembly);
    shell.msg("undo");
    open_page(&mut shell);
    shell.render_thumbnails();
    assert_eq!(shell.project_thumbnail("Pair", "Untitled 2"), assembly);
}

#[test]
fn an_empty_document_renders_once() {
    let mut shell = pair();
    open_page(&mut shell);
    shell.msg("deldoc:1");
    shell.msg("confirmdel");
    shell.msg("newdoc");
    shell.quit();
    start(&mut shell);
    assert_eq!(rendered(&mut shell), [PathBuf::from("Pair")]);
    start(&mut shell);
    assert!(rendered(&mut shell).is_empty());
}

#[test]
fn the_cards_of_the_page_on_screen_render_first() {
    let mut shell = pair();
    for project in ["A", "B", "C", "D", "E", "F", "G", "Prints/H"] {
        copy_project(&shell, "Pair", project);
    }
    start(&mut shell);
    shell.click_text("Prints");
    let order = rendered(&mut shell);
    assert_eq!(order.len(), 8, "every card but the current one renders");
    let shown = order
        .iter()
        .position(|project| project == Path::new("Prints/H"));
    // The first page had started one before the click.
    assert!(shown <= Some(1), "{order:?}");
}

#[test]
fn no_card_starts_to_render_beside_a_document() {
    let mut shell = pair();
    set_thickness(&mut shell, 40);
    for project in ["Second", "Third"] {
        copy_project(&shell, "Pair", project);
    }
    shell.msg("tab:0");
    shell.msg("tab:1");
    let beside = rendered(&mut shell);
    let copies = |rendered: &[PathBuf]| rendered.iter().filter(|p| *p != Path::new("Pair")).count();
    assert_eq!(copies(&beside), 1, "the one started before finishes");
    shell.msg("tab:0");
    assert_eq!(copies(&rendered(&mut shell)), 1, "the other follows");
}

#[test]
fn a_render_that_never_finishes_stops_after_three_starts() {
    let mut shell = pair();
    set_thickness(&mut shell, 40);
    shell.quit();
    for _ in 0..3 {
        start(&mut shell);
        shell.msg("home");
    }
    start(&mut shell);
    assert!(rendered(&mut shell).is_empty());
    open_page(&mut shell);
    assert!(
        !rendered(&mut shell).is_empty(),
        "its page still renders it"
    );
}

#[test]
fn a_thumbnail_another_version_stored_renders_again() {
    let mut shell = pair();
    let thin = picture(&shell);
    let dir = shell.projects_dir().join(".library/thumbnails/Pair");
    for entry in std::fs::read_dir(dir).expect("the thumbnails are stored") {
        let path = entry.expect("the folder is readable").path();
        if path.extension().is_some_and(|extension| extension == "png") {
            let other = image::RgbaImage::new(4, 4);
            other.save(path).expect("the thumbnail is writable");
        }
    }
    start(&mut shell);
    assert_eq!(rendered(&mut shell), [PathBuf::from("Pair")]);
    open_page(&mut shell);
    shell.render_thumbnails();
    assert_eq!(picture(&shell), thin);
}
