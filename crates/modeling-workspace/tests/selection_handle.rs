use glam::Vec3;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::session_data::SessionData;
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::scene_nodes::{rich_mesh, RichMesh};
use modeling_workspace::viewport::selection_handle::selection_handle;
use modeling_workspace::viewport::state::{ModelingViewportState, SelectedPick};
use modeling_workspace::viewport::value_handle::{HandleShape, SelectionTool};
use module::DataSection;
use uuid::Uuid;

/// A square on XY from `low` to `high` on both axes.
fn square(low: f64, high: f64, ids: u128) -> Sketch {
    let corners = [(low, low), (high, low), (high, high), (low, high)];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4u128)
            .map(|i| {
                let (x, y) = corners[usize::try_from(i).expect("a corner index")];
                (
                    Uuid::from_u128(ids + i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(ids + 10 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(ids + i),
                        end: Uuid::from_u128(ids + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    }
}

/// A 4 mm cube with a 2 mm square post standing 4 mm above its top.
fn cube_with_post() -> RichMesh {
    let extrude = |sketch: u128, depth| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(sketch),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(ExtrudeMode::Add),
            ..Extrude::default()
        })
    };
    let mut pd = PersistentData::default();
    for (id, operation) in [
        (1, ModelingOperation::Sketch(square(0.0, 4.0, 100))),
        (2, extrude(1, 4.0)),
        (3, ModelingOperation::Sketch(square(1.0, 3.0, 200))),
        (4, extrude(3, 8.0)),
    ] {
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
    rich_mesh(&pd.build_session(&SessionData::default()))
}

/// The knob's direction on the straight edge whose middle is `middle`.
fn knob_on_edge_at(mesh: &RichMesh, middle: Vec3) -> Vec3 {
    let edge = mesh
        .edges
        .iter()
        .find(|e| {
            let [a, b] = [e.polyline[0], e.polyline[e.polyline.len() - 1]];
            a.midpoint(b).distance(middle) < 1e-3
        })
        .expect("the model has the edge");
    let mut state = ModelingViewportState::default();
    state.view.selected.insert(SelectedPick {
        thread: None,
        name: edge.name.clone(),
        kind: SubshapeKind::Edge,
        fingerprint: edge.fingerprint,
        planar: false,
        adjacency: edge.adjacency.to_vec(),
    });
    let handle =
        selection_handle(&state, mesh, &[], SelectionTool::Edge).expect("an edge shows a knob");
    let HandleShape::Knob { zero, direction } = handle.shape else {
        panic!("an edge handle is a knob, got {:?}", handle.shape);
    };
    assert!(zero.distance(middle) < 1e-3, "the knob sits at {zero}");
    direction
}

#[test]
fn a_convex_edge_knob_points_into_the_material() {
    let direction = knob_on_edge_at(&cube_with_post(), Vec3::new(4.0, 2.0, 4.0));
    assert!(
        direction.distance(Vec3::new(-1.0, 0.0, -1.0).normalize()) < 1e-3,
        "points {direction}"
    );
}

#[test]
fn a_concave_edge_knob_points_into_the_empty_corner() {
    let direction = knob_on_edge_at(&cube_with_post(), Vec3::new(3.0, 2.0, 4.0));
    assert!(
        direction.distance(Vec3::new(1.0, 0.0, 1.0).normalize()) < 1e-3,
        "points {direction}"
    );
}
