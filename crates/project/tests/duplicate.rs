//! A copy of a document counts as edited when it was made (`docs/specs/duplicate.md` section 2).

#[path = "common/minimal_test_module.rs"]
mod minimal_test_module;

use minimal_test_module::MinimalTestModule;
use project::{ChangeBuilder, ModuleRegistry, Project};
use wasm_bindgen_test::wasm_bindgen_test;

#[test]
#[wasm_bindgen_test]
fn a_copy_is_edited_when_it_was_made() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let original = view
        .create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap())
        .id;
    project.apply_changes(cb, &reg).unwrap();
    let copy = project
        .duplicate_document(original, "/d (2)".try_into().unwrap(), &reg)
        .unwrap();

    let view = project.create_view(&reg).unwrap();
    let times = project.document_edit_times(&view, &reg);
    assert!(times[&copy] >= times[&original]);
}
