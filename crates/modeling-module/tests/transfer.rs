use modeling_module::model_names::ModelNames;
use modeling_module::occurrence::Occurrence;
use modeling_module::persistent_data::{BuiltModel, Derive, PersistentData};
use modeling_module::transfer::{Crossed, ModelIndex, ReadError, Reader, Writer};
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
        Reader::read(&writer.message(&index).unwrap()).unwrap();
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

/// The two sides of a link models cross.
#[derive(Default)]
struct Link {
    worker: Crossed,
    page: Crossed,
    /// What the page shows, the model it read last.
    shown: Vec<Arc<BuiltModel>>,
}

impl Link {
    /// Sends `model` beside what the page holds, and returns it as read and the message.
    fn send(&mut self, model: &Arc<BuiltModel>) -> (Arc<BuiltModel>, Vec<u8>) {
        let held = self.page.held(&self.shown);
        let mut writer = Writer::beside(std::mem::take(&mut self.worker), held.ids());
        let index = writer.model(model);
        let message = writer.message(&index).unwrap();
        self.worker = writer.into_crossed();
        let mut reader = Reader::default();
        let index: ModelIndex = reader.take(&message, &mut self.page).unwrap();
        let read = Arc::clone(reader.model(index).unwrap());
        self.shown = vec![Arc::clone(&read)];
        (read, message)
    }
}

/// An assembly placing `source` at `x`.
fn placing(source: &Arc<BuiltModel>, x: f64) -> Arc<BuiltModel> {
    let occurrence = Occurrence {
        id: Uuid::from_u128(1),
        source: Arc::clone(source),
        placement: Isometry3::translation(x, 0.0, 0.0),
        grounded: false,
        shown: true,
    };
    let shape = occurrence.placed_shape().unwrap();
    Arc::new(BuiltModel {
        shape: shape.clone(),
        names: ModelNames::placed([(occurrence.clone(), shape)]),
        occurrences: vec![occurrence],
        ..PersistentData::default().build()
    })
}

#[test]
fn a_model_placing_others_reads_back_with_the_shape_and_names_of_what_it_shows() {
    let model = placing(&two_cubes(), 10.0);

    let read = round_trip(&model);

    let names = face_names(&model, &model.shape);
    assert_eq!(names.len(), 12);
    assert!(names.iter().all(Option::is_some));
    assert_eq!(face_names(&read, &read.shape), names);
    assert_eq!(read.shape.bounding_box(), model.shape.bounding_box());
}

#[test]
fn a_model_that_crossed_and_is_still_held_does_not_cross_again() {
    let mut link = Link::default();
    let source = two_cubes();
    let (part, first) = link.send(&source);

    let (read, message) = link.send(&placing(&source, 10.0));

    assert!(Arc::ptr_eq(&read.occurrences[0].source, &part));
    assert!(message.len() * 10 < first.len());
    let (again, _) = link.send(&source);
    assert!(Arc::ptr_eq(&again, &part));
}

#[test]
fn a_model_the_reader_let_go_crosses_again() {
    let mut link = Link::default();
    let source = two_cubes();
    let (part, first) = link.send(&source);
    drop(part);
    link.shown.clear();

    let (read, message) = link.send(&placing(&source, 10.0));

    assert!(message.len() > first.len());
    let read = &read.occurrences[0].source;
    assert_eq!(
        face_names(read, &read.shape),
        face_names(&source, &source.shape)
    );
}

#[test]
fn a_model_that_crosses_again_is_the_one_the_reader_still_has() {
    let mut link = Link::default();
    let source = two_cubes();
    let (part, first) = link.send(&source);
    link.shown.clear();

    let (read, message) = link.send(&placing(&source, 10.0));

    assert!(message.len() > first.len());
    assert!(Arc::ptr_eq(&read.occurrences[0].source, &part));
}

#[test]
fn a_held_model_counts_among_those_of_the_later_messages() {
    let mut link = Link::default();
    let source = two_cubes();
    let (part, _) = link.send(&source);
    let held = link.page.held([&part]);
    let mut writer = Writer::beside(std::mem::take(&mut link.worker), held.ids());
    let models = [Arc::clone(&source), two_cubes(), placing(&source, 10.0)];

    let messages = models.map(|model| {
        let index = writer.model(&model);
        writer.message(&index).unwrap()
    });

    let mut reader = Reader::default();
    let [first, second, placed] = messages.map(|message| {
        let index: ModelIndex = reader.take(&message, &mut link.page).unwrap();
        Arc::clone(reader.model(index).unwrap())
    });
    assert!(Arc::ptr_eq(&first, &part));
    assert!(!Arc::ptr_eq(&second, &part));
    assert!(Arc::ptr_eq(&placed.occurrences[0].source, &part));
}

#[test]
fn a_message_naming_a_model_not_held_is_not_read() {
    let mut link = Link::default();
    let source = two_cubes();
    let (_part, _) = link.send(&source);
    let (_, message) = link.send(&placing(&source, 10.0));

    let read = Reader::default().take::<ModelIndex>(&message, &mut Crossed::default());

    assert!(matches!(read, Err(ReadError::NotHeld)));
}

#[derive(Clone, Debug, PartialEq)]
struct Faces(Vec<u8>);

impl Derive for Faces {
    fn to_bytes(&self) -> Vec<u8> {
        self.0.clone()
    }
}

#[test]
fn an_assembly_places_the_parts_of_the_messages_before_its_own() {
    let parts = [two_cubes(), two_cubes()];
    let place = |part: usize, x: f64| Occurrence {
        id: Uuid::new_v4(),
        source: Arc::clone(&parts[part]),
        placement: Isometry3::translation(x, 0.0, 0.0),
        grounded: false,
        shown: true,
    };
    let assembly = Arc::new(BuiltModel {
        occurrences: vec![place(0, 0.0), place(1, 10.0), place(0, 20.0)],
        ..(*parts[0]).clone()
    });
    let mut writer = Writer::new();
    let messages = [&parts[0], &parts[1], &assembly].map(|model| {
        let index = writer.model(model);
        writer.message(&index).unwrap()
    });

    let (mut reader, mut crossed) = (Reader::default(), Crossed::default());
    let read = messages.map(|message| {
        let index: ModelIndex = reader.take(&message, &mut crossed).unwrap();
        Arc::clone(reader.model(index).unwrap())
    });

    let placed: Vec<_> = read[2].occurrences.iter().map(|o| &o.source).collect();
    for (placed, part) in placed.into_iter().zip([0, 1, 0]) {
        assert!(Arc::ptr_eq(placed, &read[part]));
    }
    assert_eq!(
        read[2].shape.faces().count(),
        3 * read[0].shape.faces().count()
    );
    let named = face_names(&read[2], &read[2].shape);
    assert!(named.iter().all(Option::is_some));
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
