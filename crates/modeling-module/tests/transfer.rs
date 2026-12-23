use modeling_module::body::FileColor;
use modeling_module::occurrence::Occurrence;
use modeling_module::persistent_data::{BuiltModel, Derive, PersistentData};
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use nalgebra::Isometry3;
use occara::shape::Shape;
use std::sync::Arc;
use uuid::Uuid;

mod common;

fn two_cubes() -> Arc<BuiltModel> {
    let mut pd = PersistentData::default();
    common::cube(&mut pd, 0.0, 1);
    common::cube(&mut pd, 3.0, 3);
    Arc::new(pd.build())
}

fn round_trip(model: &Arc<BuiltModel>) -> Arc<BuiltModel> {
    let mut writer = Writer::new();
    let index = writer.model(model);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.finish(&index).unwrap()).unwrap();
    Arc::clone(reader.model(index).unwrap())
}

fn face_names(model: &BuiltModel, shape: &Shape) -> Vec<Option<String>> {
    shape
        .faces()
        .map(|f| {
            model
                .names
                .name_of(&Shape::from_face(&f))
                .map(|n| format!("{n:?}"))
        })
        .collect()
}

#[test]
fn a_model_read_back_names_the_faces_of_its_shape_and_bodies() {
    let model = two_cubes();

    let read = round_trip(&model);

    let names = face_names(&model, &model.shape);
    assert!(names.iter().all(Option::is_some));
    assert_eq!(face_names(&read, &read.shape), names);
    assert_eq!(read.bodies.len(), 2);
    for (body, original) in read.bodies.iter().zip(&model.bodies) {
        assert_eq!(body.id, original.id);
        assert_eq!(
            face_names(&read, &body.shape),
            face_names(&model, &original.shape)
        );
    }
}

#[test]
fn a_source_placed_twice_reads_back_as_one_model() {
    let source = two_cubes();
    let place = |x: f64| Occurrence {
        id: Uuid::new_v4(),
        data: project::DataId::from_uuid(Uuid::from_u128(0xda7a)),
        source: Arc::clone(&source),
        placement: Isometry3::translation(x, 0.0, 0.0),
        grounded: false,
        shown: true,
        file_color: None,
    };
    let assembly = Arc::new(BuiltModel {
        occurrences: vec![place(0.0), place(10.0)],
        ..(*source).clone()
    });

    let read = round_trip(&assembly);

    let [a, b] = &read.occurrences[..] else {
        panic!("both instances read back");
    };
    assert!(Arc::ptr_eq(&a.source, &b.source));
    assert_eq!(b.placement, Isometry3::translation(10.0, 0.0, 0.0));
}

#[test]
fn the_colors_of_imported_files_read_back_with_the_bodies_and_the_instances() {
    let color = |code| {
        Some(FileColor {
            color: [code, 0, 255],
            file: "gearbox.step".into(),
        })
    };
    let mut source = (*two_cubes()).clone();
    source.bodies[1].file_color = color(1);
    let place = |file_color| Occurrence {
        id: Uuid::new_v4(),
        data: project::DataId::from_uuid(Uuid::from_u128(0xda7a)),
        source: Arc::new(source.clone()),
        placement: Isometry3::identity(),
        grounded: false,
        shown: true,
        file_color,
    };
    let assembly = Arc::new(BuiltModel {
        occurrences: vec![place(None), place(color(2))],
        ..source.clone()
    });

    let read = round_trip(&assembly);

    let placed: Vec<_> = read.occurrences.iter().map(|o| &o.file_color).collect();
    assert_eq!(placed, [&None, &color(2)]);
    let bodies = &read.occurrences[1].source.bodies;
    let bodies: Vec<_> = bodies.iter().map(|body| &body.file_color).collect();
    assert_eq!(bodies, [&None, &color(1)]);
}

#[derive(Clone, Debug, PartialEq)]
struct Faces(Vec<u8>);

impl Derive for Faces {
    fn to_bytes(&self) -> Vec<u8> {
        self.0.clone()
    }
}

#[test]
fn what_a_viewer_derived_reads_back_with_each_model_of_a_message() {
    let source = two_cubes();
    source.derived.set(Faces(vec![12, 0, 7]));
    let place = |x: f64| Occurrence {
        id: Uuid::new_v4(),
        data: project::DataId::from_uuid(Uuid::from_u128(0xda7a)),
        source: Arc::clone(&source),
        placement: Isometry3::translation(x, 0.0, 0.0),
        grounded: false,
        shown: true,
        file_color: None,
    };
    let assembly = Arc::new(BuiltModel {
        occurrences: vec![place(0.0), place(10.0)],
        ..(*source).clone()
    });
    assembly.derived.set(Faces(vec![3]));

    let read = round_trip(&assembly);

    assert_eq!(
        read.occurrences.iter().map(|o| o.data).collect::<Vec<_>>(),
        assembly
            .occurrences
            .iter()
            .map(|o| o.data)
            .collect::<Vec<_>>()
    );
    let faces = |model: &BuiltModel| model.derived.get(|bytes| Some(Faces(bytes.to_vec())));
    assert_eq!(faces(&read), Some(Faces(vec![3])));
    assert_eq!(
        faces(&read.occurrences[0].source),
        Some(Faces(vec![12, 0, 7]))
    );
}
