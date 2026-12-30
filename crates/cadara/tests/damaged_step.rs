//! A damaged STEP file, which crashes the kernel, reaches the app in every way a file can: it is
//! picked, put in place of another one, or lies in a project somebody else changed. Each says so
//! where it shows and the app goes on. The app itself reads the files here, as a child process.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use model_io::step_reader::{Reader, ARGUMENT};
use modeling_module::expression::LengthUnit;
use modeling_module::operation::import::FileFormat;
use project::{Attachment, ChangeBuilder, FolderPath, Project};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PLATE: &str = include_str!("../../occara/tests/data/plate.step");
const DAMAGED: &str = "The imported file can't be read and is probably damaged. Export it again from the program it comes from.";

/// The plate without the direction and length of one of its lines, a single line of the file.
fn damaged() -> String {
    let start = PLATE.find("#55 = VECTOR").expect("the plate has it");
    let end = start + PLATE[start..].find('\n').expect("its line ends") + 1;
    format!("{}{}", &PLATE[..start], &PLATE[end..])
}

/// A window whose STEP files the app reads.
fn shell() -> ShellHarness {
    let app = PathBuf::from(env!("CARGO_BIN_EXE_cadara"));
    Reader::new(app, vec![ARGUMENT.into()]).install();
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell
}

fn write(shell: &ShellHarness, name: &str, file: &str) -> PathBuf {
    let folder = shell.projects_dir().with_extension("files");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, file).unwrap();
    path
}

fn documents(shell: &ShellHarness) -> usize {
    shell.project_view().unwrap().documents().count()
}

fn assert_shows(shell: &ShellHarness, text: &str) {
    assert!(shell.shows_text(text), "{text}: {:#?}", shell.texts());
}

#[test]
fn a_damaged_file_adds_nothing_and_the_next_one_imports() {
    let mut shell = shell();
    shell.msg("newproject:Personal");
    shell.import_step(&write(&shell, "gift.step", &damaged()));
    shell.settle();
    assert_eq!(documents(&shell), 0);
    let banner = format!("Importing gift.step failed. {DAMAGED}");
    assert_eq!(shell.file_banner(), Some(banner.as_str()));

    shell.import_step(&write(&shell, "plate.step", PLATE));
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    assert_eq!(documents(&shell), 1);

    shell.driver_msg("edit:0");
    let gift = write(&shell, "gift.step", &damaged());
    shell.driver_msg(&format!("replacefile:{}", gift.display()));
    shell.settle();
    assert_shows(&shell, &format!("gift.step can't be used. {DAMAGED}"));
}

#[test]
fn a_damaged_file_is_not_placed_in_an_assembly() {
    let mut shell = shell();
    shell.msg("newproject:Personal");
    shell.msg("newassembly");
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    let before = documents(&shell);
    shell.import_into(&write(&shell, "gift.step", &damaged()));
    shell.settle();
    assert_eq!(documents(&shell), before);
    let banner = format!("Importing gift.step failed. {DAMAGED}");
    assert_eq!(shell.file_banner(), Some(banner.as_str()));
}

/// A project with a part that imports the damaged file, as a changed app can send one.
fn project_with_a_damaged_part() -> Vec<u8> {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut changes = ChangeBuilder::from(&view);
    let file = Attachment::new(damaged().into_bytes());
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
    let files = [(id, damaged())];
    let files = files.iter().map(|(id, file)| (*id, file.as_bytes()));
    storage::files::archive_project(&log, files).unwrap()
}

#[test]
fn a_part_with_a_damaged_file_says_so_on_its_step() {
    let mut shell = shell();
    let folder = shell.projects_dir().with_extension("files");
    std::fs::create_dir_all(&folder).unwrap();
    let archive = folder.join("Gift.cadara");
    std::fs::write(&archive, project_with_a_damaged_part()).unwrap();
    shell.import_archive(&archive);
    shell.settle();
    // Its card builds the part before anybody opens it.
    shell.make_thumbnails();
    shell.msg("opendoc:0");
    shell.settle_drawn();
    assert_eq!(shell.tab_kind(), Some("Part"));
    shell.driver_msg("edit:0");
    shell.settle();
    assert_shows(&shell, DAMAGED);
}
