//! A STEP file imports as a new Part document whose Import step holds the
//! file as an attachment, and the document builds into the file's solids,
//! without any UI crate and on the web too (`cargo make test-wasm`).

mod common;

use model_cache::ModelCache;
use model_io::step_import::add_document;
use modeling_module::expression::LengthUnit;
use modeling_module::operation::import::{FileFormat, Import};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use occara::step::{Content, Product};
use project::{Attachment, ChangeBuilder, DocumentId, FolderPath, Path as DocPath, Project};
use std::path::Path;
use std::sync::Arc;
use wasm_bindgen_test::wasm_bindgen_test;

/// Imports `bytes` as `file` into `folder` of `project` in one change.
fn import(project: &mut Project, folder: &FolderPath, file: &str, bytes: &[u8]) -> DocumentId {
    let reg = modules::registry();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let contents = Arc::new(Attachment::new(bytes.to_vec()));
    let id = add_document(
        &view,
        &mut cb,
        folder,
        Path::new(file),
        contents,
        FileFormat::Step,
        LengthUnit::Inch,
    )
    .unwrap()
    .0;
    project.apply_changes(cb, &reg).unwrap();
    id
}

#[wasm_bindgen_test(unsupported = test)]
fn a_step_file_imports_as_a_document_that_builds_its_solids() {
    wasm_libc::init();
    let file = occara::step::write(&Product {
        name: "Cube".into(),
        content: Content::Part(common::cube(10.0), None),
    })
    .unwrap();
    let reg = modules::registry();
    let mut project = Project::new();
    let folder = FolderPath::Path(DocPath::new("/imports".into()).unwrap());

    let first = import(&mut project, &folder, "cube.step", &file);
    let second = import(&mut project, &folder, "cube.step", &file);

    let view = Arc::new(project.create_view(&reg).unwrap());
    let paths: Vec<_> = [first, second]
        .map(|id| view.open_document(id).unwrap().path().cloned())
        .into();
    assert_eq!(
        paths,
        [
            Some(DocPath::new("/imports/cube".into()).unwrap()),
            Some(DocPath::new("/imports/cube 2".into()).unwrap()),
        ],
        "a taken name gets the next free number"
    );
    let ids = project.attachment_ids();
    assert_eq!(ids.len(), 1, "the same bytes are one attachment");
    let attachment = *ids.first().unwrap();
    let held: &[u8] = view.attachment(attachment).unwrap();
    assert_eq!(held, file.as_slice());

    let part = view.open_document(first).unwrap().primary();
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let steps = data.persistent.steps();
    assert_eq!(data.persistent.units().length, LengthUnit::Inch);
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].name, "cube.step");
    assert_eq!(
        steps[0].operation,
        ModelingOperation::Import(Import {
            attachment,
            file_name: "cube.step".into(),
            placed_as_written: true,
            part: None,
            names: None,
            format: FileFormat::Step,
        })
    );

    let built = ModelCache::new(modules::kinds())
        .built(&view, part)
        .unwrap();
    assert_eq!(built.bodies.len(), 1, "the file holds one solid");
    assert_eq!(built.bodies[0].label.as_deref(), Some("Cube"));
}
