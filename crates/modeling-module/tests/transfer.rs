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
        drawn: None,
        placement: Isometry3::translation(x, 0.0, 0.0),
        grounded: false,
        shown: true,
        copy: None,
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
fn a_placed_assembly_reads_back_with_its_parts_hidden() {
    let source = two_cubes();
    let place = |id: u128, source: &Arc<BuiltModel>, x: f64| Occurrence {
        id: Uuid::from_u128(id),
        data: project::DataId::from_uuid(Uuid::from_u128(0xda7a)),
        source: Arc::clone(source),
        drawn: None,
        placement: Isometry3::translation(x, 0.0, 0.0),
        grounded: false,
        shown: true,
        copy: None,
    };
    let inner = Arc::new(BuiltModel {
        bodies: Vec::new(),
        occurrences: vec![place(1, &source, 0.0), place(2, &source, 10.0)],
        ..(*source).clone()
    });
    let mut placed = place(3, &inner, 0.0);
    placed.hide_inside(&[vec![Uuid::from_u128(2)]]);
    let outer = Arc::new(BuiltModel {
        bodies: Vec::new(),
        occurrences: vec![placed],
        ..(*source).clone()
    });

    let read = round_trip(&outer);

    let placed = &read.occurrences[0];
    let shown = |model: &BuiltModel| -> Vec<bool> {
        let leaves = model.leaves();
        leaves.iter().map(|leaf| leaf.shown).collect()
    };
    assert_eq!(shown(&placed.source), [true, true]);
    assert_eq!(shown(placed.shown_source()), [true, false]);
    assert_eq!(shown(&read), [true, false]);
    let sources = [&placed.source, placed.shown_source()].map(|m| &m.occurrences[0].source);
    assert!(Arc::ptr_eq(sources[0], sources[1]), "sent once");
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
        drawn: None,
        placement: Isometry3::translation(x, 0.0, 0.0),
        grounded: false,
        shown: true,
        copy: None,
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
