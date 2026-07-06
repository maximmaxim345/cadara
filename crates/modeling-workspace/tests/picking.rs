use modeling_module::operation::extrude::{
    Extrude, ExtrudeDirection, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::sketch::{Plane, Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{CapSide, NameTag};
use modeling_workspace::viewport::scene_nodes::rich_mesh;
use module::DataSection;
use uuid::Uuid;

const SKETCH_STEP: u128 = 100;

/// The demo box: unit square sketch extruded by 0.3.
fn demo_box() -> BuiltModel {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let sketch = Sketch {
        plane: Plane::XY,
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(1 + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(11 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(1 + i),
                        end: Uuid::from_u128(1 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
    };
    let mut pd = PersistentData::default();
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(SKETCH_STEP),
        before: None,
        name: "sketch".into(),
        operation: ModelingOperation::Sketch(sketch),
    }));
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(200),
        before: None,
        name: "extrude".into(),
        operation: ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH_STEP),
            depth: 0.3,
            direction: ExtrudeDirection::Normal,
            mode: ExtrudeMode::Add,
            regions: RegionSelection::All,
        }),
    }));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

#[test]
fn rich_mesh_names_faces() {
    let built = demo_box();
    let mesh = rich_mesh(&built);

    assert_eq!(mesh.faces.len(), 6);
    assert_eq!(mesh.edges.len(), 12);
    assert_eq!(mesh.unnamed, 0, "everything pickable must be named");
    for name in mesh
        .faces
        .iter()
        .map(|f| &f.name)
        .chain(mesh.edges.iter().map(|e| &e.name))
    {
        assert!(
            !matches!(name.tag, NameTag::UnnamedDiagnostic { .. }),
            "diagnostic name reached the pickable list: {name:?}"
        );
    }

    for side in [CapSide::Start, CapSide::End] {
        assert_eq!(
            mesh.faces
                .iter()
                .filter(
                    |f| matches!(&f.name.tag, NameTag::ExtrudeCap { side: s, .. } if *s == side)
                )
                .count(),
            1,
            "exactly one {side:?} cap"
        );
    }
    let spines = mesh
        .edges
        .iter()
        .filter(|e| matches!(e.name.tag, NameTag::ExtrudeSpineEdge { .. }))
        .count();
    let cap_edges = mesh
        .edges
        .iter()
        .filter(|e| matches!(e.name.tag, NameTag::ExtrudeCapEdge { .. }))
        .count();
    assert_eq!((spines, cap_edges), (4, 8));
}
