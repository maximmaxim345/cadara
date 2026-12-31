//! A project somebody else sends, with a part that imports a STEP file.

use cadara_lib::harness::ShellHarness;
use modeling_module::expression::LengthUnit;
use modeling_module::operation::import::FileFormat;
use project::{Attachment, ChangeBuilder, FolderPath, Project};
use std::path::Path;
use std::sync::Arc;

pub const PLATE: &str = include_str!("../../../occara/tests/data/plate.step");

pub fn shell() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell
}

pub fn assert_shows(shell: &ShellHarness, text: &str) {
    assert!(shell.shows_text(text), "{text}: {:#?}", shell.texts());
}

/// A project with a part that imports `contents`, as a changed app can send one.
fn project_with_a_part_of(contents: &str) -> Vec<u8> {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut changes = ChangeBuilder::from(&view);
    let file = Attachment::new(contents.into());
    let id = file.id();
    model_io::step_import::add_document(
        &view,
        &mut changes,
        &FolderPath::Root,
        Path::new("gift.step"),
        Arc::new(file),
        FileFormat::Step,
        LengthUnit::Millimeter,
    )
    .unwrap();
    project.apply_changes(changes, &reg).unwrap();
    let log = storage::files::serialize_project(&project, &reg).unwrap();
    storage::files::archive_project(&log, [(id, contents.as_bytes())]).unwrap()
}

/// Imports a project with a part that imports `contents`, then opens the part.
pub fn open_a_part_of(shell: &mut ShellHarness, contents: &str) {
    let folder = shell.projects_dir().with_extension("files");
    std::fs::create_dir_all(&folder).unwrap();
    let archive = folder.join("Gift.cadara");
    std::fs::write(&archive, project_with_a_part_of(contents)).unwrap();
    shell.import_archive(&archive);
    shell.settle();
    // Its card builds the part before anybody opens it.
    shell.make_thumbnails();
    shell.msg("opendoc:0");
    shell.settle_drawn();
    assert_eq!(shell.tab_kind(), Some("Part"));
    shell.driver_msg("edit:0");
    shell.settle();
}
