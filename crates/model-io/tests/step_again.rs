//! A STEP file whose reader was cut off is read again, unlike one that is damaged.
#![cfg(unix)]

#[path = "common/reader.rs"]
#[allow(dead_code)]
mod reader;

use model_cache::ModelCache;
use modeling_module::operation::import::read_ahead;
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::step_error::{ImportError, WalkError};
use modeling_module::ModelingModule;
use occara::step::ReadWatch;
use project::{Attachment, ChangeBuilder, DataId, Project, ProjectView};
use reader::{is_child, project_of, reader_with, AS_CHILD};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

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

/// `view` with one more step in `part`, behind its import.
fn edited(project: &mut Project, view: &ProjectView, part: DataId) -> Arc<ProjectView> {
    let reg = modules::registry();
    let mut changes = ChangeBuilder::from(view);
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let step = Create {
        id: Uuid::new_v4(),
        before: None,
        name: "Sketch".into(),
        operation: ModelingOperation::Sketch(Sketch::default()),
        part_number: None,
        joins_touching: true,
        folder: None,
    };
    data.apply_persistent(ModelingTransaction::Create(step), &mut changes);
    project.apply_changes(changes, &reg).unwrap();
    Arc::new(project.create_view(&reg).unwrap())
}

#[test]
fn a_file_whose_reader_was_cut_off_is_read_again_once_the_user_asks() {
    let marker: PathBuf =
        std::env::temp_dir().join(format!("cadara-cut-off-{}", std::process::id()));
    let marker_arg = marker.to_str().unwrap();
    reader_with("child_that_is_cut_off_first", &[marker_arg]).install();
    let read = |file: &Attachment| read_ahead(file, &ReadWatch::new()).unwrap();

    let file = Attachment::new(PLATE.into());
    cut_off_next(&marker);
    assert_eq!(read(&file), Err(ImportError::NoMemory));
    assert!(read(&file).is_ok(), "an import tries again");

    let (mut project, view, part) = project_of(PLATE);
    let cache = ModelCache::new(modules::kinds());
    let errors = |view: &Arc<ProjectView>| {
        let built = cache.built(view, part).unwrap();
        let errors = built.errors.iter().map(|error| error.error.clone());
        (errors.collect::<Vec<_>>(), built.bodies.len())
    };
    let cut_off = (vec![WalkError::Import(ImportError::NoMemory)], 0);
    cut_off_next(&marker);
    assert_eq!(errors(&view), cut_off);
    assert!(cache.is_partial(&view, part));

    // The next reader would take the marker away.
    cut_off_next(&marker);
    assert_eq!(errors(&view), cut_off, "drawing asks each frame");
    let view = edited(&mut project, &view, part);
    assert_eq!(errors(&view), cut_off, "so does a change of another step");
    assert!(marker.exists(), "neither starts a reader");
    std::fs::remove_file(&marker).unwrap();

    cache.read_again(&view, part);
    assert_eq!(errors(&view), (vec![], 1));
    assert!(!cache.is_partial(&view, part));
}

#[test]
fn a_file_read_again_is_not_taken_unread_from_a_build_an_assistant_made() {
    let marker: PathBuf =
        std::env::temp_dir().join(format!("cadara-cut-off-shelf-{}", std::process::id()));
    let marker_arg = marker.to_str().unwrap();
    reader_with("child_that_is_cut_off_first", &[marker_arg]).install();
    let (_, view, part) = project_of(PLATE);
    let window = ModelCache::new(modules::kinds());
    let shelf = window.shelf(None);
    let mut call = ModelCache::new(modules::kinds());
    call.build_on(&shelf);
    cut_off_next(&marker);
    for cache in [&window, &call] {
        assert!(cache.built(&view, part).unwrap().bodies.is_empty());
    }

    window.read_again(&view, part);
    assert_eq!(window.built(&view, part).unwrap().bodies.len(), 1);
    assert!(!window.is_partial(&view, part));
}
