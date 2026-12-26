use modeling_module::inputs::Halt;
use modeling_module::occurrence::Occurrence;
use modeling_module::persistent_data::{BuiltModel, Derive, PersistentData, WallThread};
use modeling_module::step_error::{StepError, WalkError};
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

#[test]
fn an_assembly_read_with_its_part_kept_places_the_kept_one() {
    let sent = two_cubes();
    let (kept, other) = (
        round_trip(&sent),
        Arc::new(BuiltModel {
            errors: vec![StepError {
                step: Uuid::from_u128(1),
                error: WalkError::Halted(Halt::Stopped),
                suppressed: None,
            }],
            ..(*sent).clone()
        }),
    );
    sent.derived.set(Faces(vec![12, 0, 7]));
    let assembly = Arc::new(BuiltModel {
        occurrences: vec![Occurrence {
            id: Uuid::new_v4(),
            data: project::DataId::from_uuid(Uuid::nil()),
            source: Arc::clone(&sent),
            drawn: None,
            placement: Isometry3::identity(),
            grounded: false,
            shown: true,
            copy: None,
            document: None,
        }],
        ..(*sent).clone()
    });
    let mut writer = Writer::new();
    let placed = (writer.model(&assembly), writer.model(&sent));
    let message = writer.finish(&placed).unwrap();
    let source = |offered: &Arc<BuiltModel>| {
        let (reader, _) = Reader::read_sharing(&message, |(_, part): &(ModelIndex, ModelIndex)| {
            [(*part, Arc::clone(offered))].into()
        })
        .unwrap();
        Arc::clone(&reader.model(placed.0).unwrap().occurrences[0].source)
    };

    assert!(Arc::ptr_eq(&source(&kept), &kept));
    assert_eq!(kept.derived.bytes().as_deref(), Some(&[12, 0, 7][..]));
    assert!(!Arc::ptr_eq(&source(&other), &other));
    for (placed_part, taken) in [(kept, true), (other, false)] {
        let mut offered = (*assembly).clone();
        offered.occurrences[0].source = placed_part;
        let offered = Arc::new(offered);
        let (reader, _) =
            Reader::read_sharing(&message, |(whole, _): &(ModelIndex, ModelIndex)| {
                [(*whole, Arc::clone(&offered))].into()
            })
            .unwrap();
        assert_eq!(
            Arc::ptr_eq(reader.model(placed.0).unwrap(), &offered),
            taken
        );
    }
}

#[test]
fn a_kept_part_whose_thread_or_datum_shows_otherwise_is_not_taken() {
    let sent = two_cubes();
    let step = Uuid::from_u128(1);
    let thread = WallThread {
        bore: 4.2,
        diameter: 5.0,
        pitch: 0.8,
    };
    let threaded = BuiltModel {
        threads: vec![(step, thread)],
        ..(*sent).clone()
    };
    let drawn_out = BuiltModel {
        datum_reach: vec![(step, vec![nalgebra::Point3::new(9.0, 0.0, 0.0)])],
        ..(*sent).clone()
    };
    let mut writer = Writer::new();
    let part = writer.model(&sent);
    let message = writer.finish(&part).unwrap();
    for (offered, taken) in [
        (Arc::clone(&sent), true),
        (Arc::new(threaded), false),
        (Arc::new(drawn_out), false),
    ] {
        let (reader, _) = Reader::read_sharing(&message, |part: &ModelIndex| {
            [(*part, Arc::clone(&offered))].into()
        })
        .unwrap();
        assert_eq!(Arc::ptr_eq(reader.model(part).unwrap(), &offered), taken);
    }
}

#[test]
fn a_part_with_many_sketches_is_kept_when_it_is_sent_again() {
    let build = || {
        let mut pd = PersistentData::default();
        for i in 0..6_u32 {
            common::cube(&mut pd, 3.0 * f64::from(i), 1 + 2 * u128::from(i));
        }
        Arc::new(pd.build())
    };
    let kept = build();
    let mut writer = Writer::new();
    let index = writer.model(&build());
    let message = writer.finish(&index).unwrap();

    let (reader, index) = Reader::read_sharing(&message, |index: &ModelIndex| {
        [(*index, Arc::clone(&kept))].into()
    })
    .unwrap();

    assert!(Arc::ptr_eq(reader.model(index).unwrap(), &kept));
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
        document: None,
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
        data: project::DataId::from_uuid(Uuid::nil()),
        source: Arc::clone(&source),
        drawn: None,
        placement: Isometry3::translation(x, 0.0, 0.0),
        grounded: false,
        shown,
        copy: None,
        document: None,
    };
    let assembly = Arc::new(BuiltModel {
        occurrences: vec![place(0.0, true), place(10.0, true), place(50.0, false)],
        ..(*source).clone()
    });
    let mut writer = Writer::new();
    let indices = [writer.model(&source), writer.model(&assembly)];
    let bytes = writer.finish(&indices).unwrap();

    let (reader, [_, index]) = Reader::read_sharing(&bytes, |[source, _]: &[ModelIndex; 2]| {
        [(*source, Arc::clone(&held))].into()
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
        document: None,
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

    fn size(&self) -> usize {
        self.0.len()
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
        document: None,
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
