//! A STEP file whose read was kept builds the same part as the file itself, on the web too
//! (`cargo make test-wasm`).

use model_io::step_import::add_document;
use modeling_module::operation::import::{contents, unkept, FileFormat, KEPT_FROM};
use modeling_module::ModelingModule;
use occara::shape::Shape;
use project::{Attachment, ChangeBuilder, FolderPath, Project};
use std::path::Path;
use std::sync::Arc;
use wasm_bindgen_test::wasm_bindgen_test;

const FILES: [&[u8]; 4] = [
    include_bytes!("../../occara/tests/data/bracket.step"),
    include_bytes!("../../occara/tests/data/frame-shared.step"),
    include_bytes!("../../occara/tests/data/mirrored.step"),
    include_bytes!("../../occara/tests/data/plate.step"),
];

/// `file` with empty lines after its end, up to the size from which a read is kept.
fn large(file: &[u8]) -> Attachment {
    let mut file = file.to_vec();
    file.resize(KEPT_FROM, b'\n');
    Attachment::new(file)
}

/// The name, middle and size of every face and edge of a Part importing `file`, in order.
fn named(file: Arc<Attachment>) -> Vec<String> {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let path = Path::new("file.step");
    let (_, data) = add_document(
        &view,
        &mut cb,
        &FolderPath::Root,
        path,
        file,
        FileFormat::Step,
        modeling_module::expression::LengthUnit::Millimeter,
    )
    .unwrap();
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let built = part.persistent.build_with(&view);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // Each import makes a step with an id of its own.
    let step = part.persistent.steps()[0].id.to_string();
    let name = |shape: Shape| {
        let name = built.names.name_of(&shape).unwrap();
        format!("{name:?}").replace(&step, "step")
    };
    let faces = built.shape.faces().map(|face| {
        let name = name(Shape::from_face(&face));
        format!("{name} {:?}", face.centroid_and_area().unwrap())
    });
    let edges = built.shape.edges().map(|edge| {
        let name = name(Shape::from_edge(&edge));
        format!("{name} {:?}", edge.centroid_and_length().unwrap())
    });
    faces.chain(edges).collect()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_kept_read_gives_every_face_and_edge_the_same_name() {
    wasm_libc::init();
    for file in FILES {
        let first = large(file);
        assert!(contents(&first).is_ok());
        let kept = unkept(&first).unwrap().to_bytes().unwrap();
        let later = Arc::new(large(file));
        later.keep_read(kept);
        let loaded = named(Arc::clone(&later));
        assert!(unkept(&later).is_none(), "the file itself is not read");
        let read = named(Arc::new(large(file)));
        assert!(!read.is_empty());
        assert_eq!(loaded, read);
    }
}
