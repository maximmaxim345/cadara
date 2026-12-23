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
        source: Arc::clone(&source),
        placement: Isometry3::translation(x, 0.0, 0.0),
        grounded: false,
        shown: true,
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
fn a_model_the_reader_holds_takes_the_place_of_the_one_sent() {
    let source = two_cubes();
    let held = two_cubes();
    let place = |x: f64, shown: bool| Occurrence {
        id: Uuid::new_v4(),
        source: Arc::clone(&source),
        placement: Isometry3::translation(x, 0.0, 0.0),
        grounded: false,
        shown,
    };
    let assembly = Arc::new(BuiltModel {
        occurrences: vec![place(0.0, true), place(10.0, true), place(50.0, false)],
        ..(*source).clone()
    });
    let mut writer = Writer::new();
    let indices = [writer.model(&source), writer.model(&assembly)];
    let bytes = writer.finish(&indices).unwrap();

    let (reader, [_, index]) = Reader::read_with(&bytes, |[source, _]: &[ModelIndex; 2]| {
        vec![(*source, Arc::clone(&held))]
    })
    .unwrap();

    let read = reader.model(index).unwrap();
    for occurrence in &read.occurrences {
        assert!(Arc::ptr_eq(&occurrence.source, &held));
    }
    // Its own shape and names are those of what it shows.
    assert_eq!(read.shape.faces().count(), source.shape.faces().count() * 2);
    let (low, high) = read.shape.bounding_box().unwrap();
    let (_, high_source) = source.shape.bounding_box().unwrap();
    assert!(low[0] < 1.0 && (high[0] - high_source[0] - 10.0).abs() < 1e-3);
    let names = face_names(read, &read.shape);
    assert!(names.iter().all(Option::is_some));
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
        source: Arc::clone(&source),
        placement: Isometry3::translation(x, 0.0, 0.0),
        grounded: false,
        shown: true,
    };
    let assembly = Arc::new(BuiltModel {
        occurrences: vec![place(0.0), place(10.0)],
        ..(*source).clone()
    });
    assembly.derived.set(Faces(vec![3]));

    let read = round_trip(&assembly);

    let faces = |model: &BuiltModel| model.derived.get(|bytes| Some(Faces(bytes.to_vec())));
    assert_eq!(faces(&read), Some(Faces(vec![3])));
    assert_eq!(
        faces(&read.occurrences[0].source),
        Some(Faces(vec![12, 0, 7]))
    );
}
