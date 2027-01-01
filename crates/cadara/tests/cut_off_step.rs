//! A part whose STEP file could not be read as memory ran out. It has a file of its own, since a
//! process reads all its STEP files with the reader it installs first.
#![cfg(all(debug_driver, unix))]

#[path = "common/gift.rs"]
mod gift;

use gift::{assert_shows, open_a_part_of, PLATE};
use model_io::step_reader::{Reader, ARGUMENT};

/// The system ends a reader with the signal that nothing can catch when memory runs out.
#[test]
fn a_part_whose_reader_was_cut_off_builds_once_it_is_opened_again() {
    const CUT_OFF: &str = "Reading the imported file was cut off, most likely because memory ran out. Close other programs, then import or open it again.";
    let short = std::env::temp_dir().join(format!("cadara-short-{}", std::process::id()));
    std::fs::write(&short, "").unwrap();
    let script = "if [ -e \"$1\" ]; then kill -9 $$; fi; exec \"$0\" \"$2\"";
    let app = env!("CARGO_BIN_EXE_hinagata");
    let args = ["-c", script, app, short.to_str().unwrap(), ARGUMENT];
    Reader::new("/bin/sh".into(), args.map(Into::into).to_vec()).install();
    let mut shell = gift::shell();
    open_a_part_of(&mut shell, PLATE);
    assert_shows(&shell, CUT_OFF);

    std::fs::remove_file(&short).unwrap();
    shell.driver_msg("cancel");
    shell.msg("closetab:1");
    shell.msg("opendoc:0");
    shell.settle_drawn();
    assert!(!shell.shows_text(CUT_OFF));
    assert!(!shell.drawn_mesh().unwrap().mesh.indices.is_empty());
}
