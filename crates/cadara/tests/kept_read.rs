//! What was read from a large imported file is stored beside it, and the next session loads it.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use modeling_module::operation::import::KEPT_FROM;
use project::AttachmentId;
use std::time::{Duration, SystemTime};

const PLATE: &[u8] = include_bytes!("../../occara/tests/data/plate.step");

/// `file` with empty lines after its end, up to the size from which a read is kept.
fn large(file: &[u8]) -> Vec<u8> {
    let mut file = file.to_vec();
    file.resize(KEPT_FROM, b'\n');
    file
}

/// Starts the shell again and opens its only document.
fn reopen(shell: &mut ShellHarness) {
    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
}

#[test]
fn a_project_opened_again_loads_what_was_read_from_its_file() {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    let folder = shell.projects_dir().with_extension("files");
    std::fs::create_dir_all(&folder).unwrap();
    let plate = large(PLATE);
    let file = folder.join("plate.step");
    std::fs::write(&file, &plate).unwrap();
    shell.import_step(&file);
    shell.settle();
    assert!(shell.shows_text("Plate"), "{:#?}", shell.texts());
    shell.quit();
    workspace_kit::background::finish();
    let id = AttachmentId::of(&plate);
    let stored = storage::layout::reads_dir(shell.projects_dir()).join(id.to_string());
    let read = std::fs::read(&stored).unwrap();

    // Reading the file again would write what was read again.
    let old = SystemTime::now() - Duration::from_secs(3600);
    let date = |to| {
        let file = std::fs::File::options().append(true).open(&stored);
        file.unwrap().set_modified(to).unwrap();
    };
    let written = || std::fs::metadata(&stored).unwrap().modified().unwrap() > old;
    date(old);
    reopen(&mut shell);
    assert!(shell.shows_text("Plate"), "{:#?}", shell.texts());
    workspace_kit::background::finish();
    assert!(!written());

    std::fs::write(&stored, &read[..read.len() / 2]).unwrap();
    date(old);
    reopen(&mut shell);
    assert!(shell.shows_text("Plate"), "{:#?}", shell.texts());
    workspace_kit::background::finish();
    assert!(written());
    assert!(std::fs::read(&stored).unwrap() == read);
}
