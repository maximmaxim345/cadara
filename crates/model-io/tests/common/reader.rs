//! A test program that reads STEP files as a child of itself, and the part a file makes.

use model_cache::ModelCache;
use model_io::step_import::add_document;
use model_io::step_reader::Reader;
use modeling_module::expression::LengthUnit;
use modeling_module::operation::import::FileFormat;
use modeling_module::persistent_data::BuiltModel;
use project::{Attachment, ChangeBuilder, DataId, FolderPath, Project, ProjectView};
use std::path::Path;
use std::sync::Arc;

/// Tells a test that a reader started it, as `--run-ignored all` runs it too.
pub const AS_CHILD: &str = "as-a-child";

pub fn is_child() -> bool {
    std::env::args().any(|arg| arg == AS_CHILD)
}

/// This program, running only the test `name` in place of the app's reader.
pub fn reader(name: &str) -> Reader {
    reader_with(name, &[])
}

/// Like [`reader`], with `more` behind [`AS_CHILD`].
pub fn reader_with(name: &str, more: &[&str]) -> Reader {
    let args = [
        &["--exact", name, AS_CHILD],
        more,
        &["--ignored", "--nocapture"],
    ]
    .concat();
    let program = std::env::current_exe().expect("the test runs");
    Reader::new(program, args.into_iter().map(Into::into).collect())
}

/// The triangulated model of a Part that imports `file`.
pub fn built(file: &str) -> Arc<BuiltModel> {
    let (cache, view, part) = part_of(file);
    cache.built(&view, part).unwrap()
}

/// A project with a Part that imports `file`, not built yet.
pub fn part_of(file: &str) -> (Arc<ModelCache>, Arc<ProjectView>, DataId) {
    let (_, view, part) = project_of(file);
    (Arc::new(ModelCache::new(modules::kinds())), view, part)
}

/// A project with a Part that imports `file`.
pub fn project_of(file: &str) -> (Project, Arc<ProjectView>, DataId) {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut changes = ChangeBuilder::from(&view);
    let contents = Arc::new(Attachment::new(file.as_bytes().to_vec()));
    let (_, part) = add_document(
        &view,
        &mut changes,
        &FolderPath::Root,
        Path::new("part.step"),
        contents,
        FileFormat::Step,
        LengthUnit::Millimeter,
    )
    .unwrap();
    project.apply_changes(changes, &reg).unwrap();
    let view = Arc::new(project.create_view(&reg).unwrap());
    (project, view, part)
}
