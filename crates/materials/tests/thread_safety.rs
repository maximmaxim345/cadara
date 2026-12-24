//! The library sits in project views that build threads share, so its types are `Send + Sync`.

use materials::{BuiltIn, Library, LibraryChange, Look, Material, MaterialChange, MaterialsModule};

const fn shared<T: Send + Sync>() {}

#[test]
fn library_types_are_send_and_sync() {
    shared::<MaterialsModule>();
    shared::<Library>();
    shared::<Material>();
    shared::<Look>();
    shared::<LibraryChange>();
    shared::<MaterialChange>();
    shared::<BuiltIn>();
}

#[test]
fn a_library_reads_alike_on_another_thread() {
    let mut library = Library::default();
    module::DataSection::apply(
        &mut library,
        LibraryChange::Add(
            materials::built_in_named("Steel")
                .expect("built in")
                .material(),
        ),
    );
    let shared = std::sync::Arc::new(library);
    let other = std::sync::Arc::clone(&shared);
    let names = std::thread::spawn(move || {
        other
            .materials()
            .iter()
            .map(|m| m.name.clone())
            .collect::<Vec<_>>()
    })
    .join()
    .expect("the thread ends");
    assert_eq!(names, ["Steel"]);
}
