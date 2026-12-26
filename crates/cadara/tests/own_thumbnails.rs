//! Each project keeps the thumbnails of its own documents, also next to a copy of it, whose
//! documents have the same ids.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The Part of the project `Pair`, a plate as thick as its parameter `thickness`.
const PLATE: &str = "Untitled 1";

/// The shell on the first page of a projects folder holding only the project `Pair`.
fn pair() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell
}

/// Quits the shell and starts it again in a window of the same size.
fn restart(shell: &mut ShellHarness) {
    shell.restart();
    shell.resize(1440.0, 900.0);
}

/// The shell on the project `Pair` and the empty collection `Prints`.
fn pair_beside_a_collection() -> ShellHarness {
    let mut shell = pair();
    std::fs::create_dir(shell.projects_dir().join("Prints"))
        .expect("the projects folder is writable");
    restart(&mut shell);
    shell
}

/// Copies the project `Pair` to the project `copy`, as a file manager does.
fn copy_pair(shell: &mut ShellHarness, copy: &str) {
    let copy = shell.projects_dir().join(copy);
    std::fs::create_dir(&copy).expect("the projects folder is writable");
    std::fs::copy(
        storage::layout::log_path(&shell.projects_dir().join("Pair")),
        storage::layout::log_path(&copy),
    )
    .expect("the projects folder is writable");
    restart(shell);
}

/// Opens the page of `project` and lets its thumbnails render.
fn open(shell: &mut ShellHarness, project: &str) {
    shell.msg("nav:0");
    shell.click_text(project);
    shell.render_thumbnails();
}

/// Makes the plate of `project` 40 mm thick instead of 8 mm and leaves its tab.
fn thicken_plate(shell: &mut ShellHarness, project: &str) {
    open(shell, project);
    shell.msg("opendoc:0");
    shell.settle();
    shell.workspace_msg("editparamvalue:thickness");
    shell.workspace_msg("paramexpr:40");
    shell.workspace_msg("paramcommit");
    shell.settle();
    shell.msg("closetab:1");
    shell.msg("save");
    shell.render_thumbnails();
}

#[test]
fn editing_a_copy_leaves_the_thumbnails_of_the_original() {
    let mut shell = pair();
    copy_pair(&mut shell, "Second");
    open(&mut shell, "Pair");
    let thin = shell
        .project_thumbnail("Pair", PLATE)
        .expect("the plate renders");

    thicken_plate(&mut shell, "Second");

    assert_ne!(
        shell.project_thumbnail("Second", PLATE).as_ref(),
        Some(&thin)
    );
    assert_eq!(shell.project_thumbnail("Pair", PLATE).as_ref(), Some(&thin));
    restart(&mut shell);
    open(&mut shell, "Pair");
    assert_eq!(
        shell.project_thumbnail("Pair", PLATE).as_ref(),
        Some(&thin),
        "the stored thumbnail is the original's too"
    );
}

/// The `.cadara` archive of the project `Pair`, the only one listed.
fn export_pair(shell: &mut ShellHarness) -> Vec<u8> {
    let archive = shell.projects_dir().join("Pair.cadara");
    shell.msg(&format!("exportproject:0:{}", archive.display()));
    std::fs::read(archive).expect("the export is written")
}

/// Imports `archive` from a file named `name`.
fn import(shell: &mut ShellHarness, name: &str, archive: &[u8]) {
    let file = shell.projects_dir().join(name);
    std::fs::write(&file, archive).expect("the file is written");
    shell.import_archive(&file);
    workspace_kit::background::finish();
    shell.settle();
}

#[test]
fn an_import_renders_its_own_thumbnails() {
    let mut shell = pair();
    let archive = export_pair(&mut shell);
    thicken_plate(&mut shell, "Pair");
    let thick = shell
        .project_thumbnail("Pair", PLATE)
        .expect("the plate renders");

    import(&mut shell, "Second.cadara", &archive);
    shell.render_thumbnails();

    assert_eq!(
        shell.project_thumbnail("Pair", PLATE).as_ref(),
        Some(&thick)
    );
    let thin = shell
        .project_thumbnail("Second", PLATE)
        .expect("the plate renders");
    assert_ne!(thin, thick);
}

#[test]
fn an_import_in_the_place_of_a_project_deleted_outside_renders_its_own_thumbnails() {
    let mut shell = pair();
    let archive = export_pair(&mut shell);
    thicken_plate(&mut shell, "Pair");
    let thick = shell
        .project_thumbnail("Pair", PLATE)
        .expect("the plate renders");
    std::fs::remove_dir_all(shell.projects_dir().join("Pair")).expect("the project is there");
    restart(&mut shell);

    import(&mut shell, "Pair.cadara", &archive);
    shell.render_thumbnails();

    let thin = shell
        .project_thumbnail("Pair", PLATE)
        .expect("the plate renders");
    assert_ne!(thin, thick);
}

#[test]
fn a_moved_project_keeps_its_thumbnails() {
    let mut shell = pair_beside_a_collection();
    open(&mut shell, "Pair");
    let plate = shell.project_thumbnail("Pair", PLATE);
    assert!(plate.is_some());

    shell.msg("movetocollection:0:Prints");
    assert_eq!(shell.project_thumbnail("Prints/Pair", PLATE), plate);

    restart(&mut shell);
    open(&mut shell, "Pair");
    assert_eq!(
        shell.project_thumbnail("Prints/Pair", PLATE),
        plate,
        "the stored thumbnail moved along"
    );
}

#[test]
fn a_project_moved_while_its_thumbnails_render_gets_them() {
    let mut shell = pair_beside_a_collection();
    shell.click_text("Pair");
    shell.msg("movetocollection:0:Prints");
    shell.render_thumbnails();
    assert!(shell.project_thumbnail("Prints/Pair", PLATE).is_some());
    assert!(
        !shell
            .projects_dir()
            .join(".library/thumbnails/Pair")
            .exists(),
        "nothing is left under the old folder"
    );
}

/// Stores the thumbnail of the plate the way versions before this layout did, for every project
/// holding its id, and drops the one of the project.
fn store_as_before(shell: &mut ShellHarness) -> std::path::PathBuf {
    let thumbnails = shell.projects_dir().join(".library/thumbnails");
    let own = thumbnails.join("Pair");
    for entry in std::fs::read_dir(&own).expect("the thumbnails are stored") {
        let entry = entry.expect("the folder is readable");
        if entry.path().extension().is_some_and(|e| e == "png") {
            std::fs::rename(entry.path(), thumbnails.join(entry.file_name()))
                .expect("the projects folder is writable");
        }
    }
    // They kept nothing beside the pictures.
    std::fs::remove_dir_all(&own).expect("the projects folder is writable");
    restart(shell);
    thumbnails
}

fn files_in(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir)
        .expect("the folder is there")
        .filter(|entry| entry.as_ref().is_ok_and(|entry| entry.path().is_file()))
        .count()
}

#[test]
fn a_thumbnail_an_older_version_stored_shows_until_the_project_renders_its_own() {
    let mut shell = pair();
    open(&mut shell, "Pair");
    let plate = shell.project_thumbnail("Pair", PLATE);
    let thumbnails = store_as_before(&mut shell);
    assert!(files_in(&thumbnails) > 0);

    shell.msg("search:Untitled");
    assert_eq!(shell.project_thumbnail("Pair", PLATE), plate);

    open(&mut shell, "Pair");
    assert_eq!(files_in(&thumbnails), 0, "the older files are gone");
    assert!(files_in(&thumbnails.join("Pair")) > 0);
}
