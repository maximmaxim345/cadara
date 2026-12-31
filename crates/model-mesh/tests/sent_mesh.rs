use model_mesh::names_around::NamesAround;
use model_mesh::rich_mesh::{mesh_with, rich_mesh, RichMesh};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, Derive, ModelingTransaction, PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;
use std::sync::Arc;
use uuid::Uuid;

fn square() -> Sketch {
    let corners = [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)];
    let point = |i: usize| Uuid::from_u128(10 + i as u128);
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4)
            .map(|i| {
                let (x, y) = corners[i];
                let pos = Point2D::new(x, y);
                (point(i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..4)
            .map(|i| {
                let (start, end) = (point(i), point((i + 1) % 4));
                (
                    Uuid::from_u128(20 + i as u128),
                    SketchEntity::Line { start, end },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

fn extrude(depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(1),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        ..Extrude::default()
    })
}

/// A block with a taller extrude of its sketch previewing in its dialog.
fn previewed_block() -> Arc<modeling_module::persistent_data::BuiltModel> {
    let mut pd = PersistentData::default();
    for (id, operation) in [(1, ModelingOperation::Sketch(square())), (2, extrude(1.0))] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: String::new(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    let draft = Step {
        id: Uuid::from_u128(9),
        name: String::new(),
        operation: extrude(3.0),
        part_number: None,
        expressions: vec![],
        suppressed: false,
        merged: false,
        joins_touching: true,
        piece_marks: vec![],
    };
    let session = SessionData {
        draft: Some(Draft {
            item: draft,
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    Arc::new(pd.build_session(&session))
}

fn without_ids(mut mesh: RichMesh) -> RichMesh {
    mesh.mesh.id = Uuid::nil();
    for piece in &mut mesh.pieces {
        piece.key = 0;
        for part in &mut piece.parts {
            part.key = 0;
            part.source = Uuid::nil();
        }
    }
    if let Some(preview) = &mut mesh.preview {
        preview.added.mesh.id = Uuid::nil();
        preview.removed.mesh.id = Uuid::nil();
    }
    mesh
}

#[test]
fn a_mesh_sent_with_its_model_reads_back_as_meshed_here() {
    let model = previewed_block();
    let here = rich_mesh(&model);
    assert!(here.preview.is_some() && !here.faces.is_empty());
    mesh_with(&model);

    let mut writer = Writer::new();
    let index = writer.model(&model);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.message(&index).unwrap()).unwrap();
    let read = reader.model(index).unwrap();

    let sent = read.derived.get(RichMesh::from_bytes).unwrap();
    assert_eq!(without_ids(sent), without_ids(here));
}

#[test]
fn a_mesh_read_from_bytes_keeps_no_room_to_grow() {
    fn spare<T>(list: &Vec<T>) -> usize {
        list.capacity() - list.len()
    }
    let read = RichMesh::from_bytes(&rich_mesh(&previewed_block()).to_bytes()).unwrap();
    let around = |names: &NamesAround| names.iter().map(|name| spare(&name.parents)).sum::<usize>();
    let faces = read
        .faces
        .iter()
        .map(|face| around(&face.adjacency) + around(&face.edges) + spare(&face.name.parents));
    let edges = read
        .edges
        .iter()
        .map(|edge| around(&edge.adjacency) + spare(&edge.polyline) + spare(&edge.name.parents));
    let unnamed = read.unnamed_edges.iter().map(spare);
    assert_eq!(faces.chain(edges).chain(unnamed).sum::<usize>(), 0);
}

#[test]
fn every_face_of_a_body_an_add_draft_joins_keeps_that_body() {
    let mesh = rich_mesh(&previewed_block());

    assert!(!mesh.bodies.is_empty());
    assert!(mesh.bodies.iter().all(|&body| body == 0));
}

#[test]
fn a_sent_mesh_holds_its_triangles_as_little_endian_words_after_its_description() {
    let mesh = rich_mesh(&previewed_block());
    let bytes = mesh.to_bytes();

    let length = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap())).unwrap();
    let words = |values: &[u32]| {
        values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<u8>>()
    };
    let floats = |values: &[f32]| {
        values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<u8>>()
    };
    let preview = mesh.preview.as_ref().unwrap();
    let mut expected = Vec::new();
    for triangles in [&mesh.mesh, &preview.added.mesh, &preview.removed.mesh] {
        expected.extend(floats(bytemuck::cast_slice(&triangles.vertices)));
        expected.extend(words(&triangles.indices));
    }
    expected.extend(words(&mesh.bodies));
    expected.extend(floats(bytemuck::cast_slice(&mesh.normals)));
    assert_eq!(bytes[8 + length..], expected[..]);
    assert_eq!(
        bytemuck::cast_slice::<_, f32>(&mesh.mesh.vertices).len(),
        mesh.mesh.vertices.len() * 3
    );
}
