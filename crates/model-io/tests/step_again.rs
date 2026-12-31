//! A STEP file whose reader was cut off is read again, unlike one that is damaged.
#![cfg(unix)]

#[path = "common/reader.rs"]
#[allow(dead_code)]
mod reader;

use modeling_module::operation::import::read_ahead;
use modeling_module::step_error::{ImportError, WalkError};
use occara::step::ReadWatch;
use project::Attachment;
use reader::{is_child, part_of, reader_with, AS_CHILD};
use std::path::{Path, PathBuf};

const PLATE: &str = include_str!("../../occara/tests/data/plate.step");

/// Ends like a process the system ends as memory runs out, once for each file it finds.
#[test]
#[ignore = "the other tests start it"]
fn child_that_is_cut_off_first() {
    if !is_child() {
        return;
    }
    let args: Vec<_> = std::env::args().collect();
    let after = args.iter().position(|arg| arg == AS_CHILD).unwrap() + 1;
    if std::fs::remove_file(&args[after]).is_ok() {
        // SAFETY: it ends this process.
        unsafe { libc::raise(libc::SIGKILL) };
    }
    model_io::step_reader::serve();
}

fn cut_off_next(marker: &Path) {
    std::fs::write(marker, "").unwrap();
}

#[test]
fn a_file_whose_reader_was_cut_off_is_read_again() {
    let marker: PathBuf =
        std::env::temp_dir().join(format!("cadara-cut-off-{}", std::process::id()));
    let marker_arg = marker.to_str().unwrap();
    reader_with("child_that_is_cut_off_first", &[marker_arg]).install();
    let read = |file: &Attachment| read_ahead(file, &ReadWatch::new()).unwrap();

    let file = Attachment::new(PLATE.into());
    cut_off_next(&marker);
    assert_eq!(read(&file), Err(ImportError::NoMemory));
    assert!(read(&file).is_ok());

    let (cache, view, part) = part_of(PLATE);
    let errors = || {
        let built = cache.built(&view, part).unwrap();
        let errors = built.errors.iter().map(|error| error.error.clone());
        (errors.collect::<Vec<_>>(), built.bodies.len())
    };
    let cut_off = (vec![WalkError::Import(ImportError::NoMemory)], 0);
    cut_off_next(&marker);
    assert_eq!(errors(), cut_off);
    assert!(cache.is_partial(&view, part));
    // Drawing asks each frame, which starts no read each time.
    assert_eq!(errors(), cut_off);
    cache.read_again();
    assert_eq!(errors(), (vec![], 1));
    assert!(!cache.is_partial(&view, part));
}
