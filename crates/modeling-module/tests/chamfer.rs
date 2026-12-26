use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::step_error::{ChamferError, WalkError};
use modeling_module::topo::name::{
    CurveFragmentKey, FragmentStart, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use uuid::Uuid;

mod common;
use common::add;

const SKETCH: u128 = 100;
const EXTRUDE: u128 = 200;
const CHAMFER: u128 = 500;
const LINE_IDS: [u128; 4] = [20, 21, 22, 23];
const POINT_BASE: u128 = 10;

fn box_model() -> PersistentData {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(POINT_BASE + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4)
            .map(|i| {
                (
                    Uuid::from_u128(LINE_IDS[i]),
                    SketchEntity::Line {
                        start: Uuid::from_u128(POINT_BASE + i as u128),
                        end: Uuid::from_u128(POINT_BASE + ((i + 1) % 4) as u128),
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
    };
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd
}

/// The spine edge between lines 20 and 21 (corner at (1, 0)).
fn spine_name() -> TopoName {
    TopoName {
        step: Uuid::from_u128(EXTRUDE),
        kind: SubshapeKind::Edge,
        tag: NameTag::ExtrudeSpineEdge {
            incident: [
                CurveFragmentKey {
                    entity: Uuid::from_u128(LINE_IDS[0]),
                    start: FragmentStart::Own,
                },
                CurveFragmentKey {
                    entity: Uuid::from_u128(LINE_IDS[1]),
                    start: FragmentStart::Own,
                },
            ],
        },
        parents: vec![],
    }
}

fn chamfer_face_name(parent: TopoName) -> TopoName {
    TopoName {
        step: Uuid::from_u128(CHAMFER),
        kind: SubshapeKind::Face,
        tag: NameTag::ChamferFace,
        parents: vec![parent],
    }
}

#[test]
fn chamfer_reference_survives_sketch_edit() {
    let mut pd = box_model();
    let first = pd.build();
    let spine = spine_name();
    let fingerprint = first.names.resolve(&spine)[0].fingerprint;
    add(
        &mut pd,
        CHAMFER,
        ModelingOperation::Chamfer(Chamfer::new(
            0.1,
            ChamferTarget::Edges(vec![TopoRef {
                name: spine.clone(),
                selector: RefSelector::Single,
                fingerprint,
                adjacency: vec![],
            }]),
        )),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(
        built.shape.faces().count() > first.shape.faces().count(),
        "the chamfer must add a face"
    );
    assert_eq!(
        built.names.resolve(&chamfer_face_name(spine.clone())).len(),
        1
    );

    // Move the shared corner outward; the chamfer follows the edge.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(POINT_BASE + 1),
            pos: Point2D::new(1.5, -0.5),
        }),
    });
    let rebuilt = pd.build();
    assert!(rebuilt.errors.is_empty(), "{:?}", rebuilt.errors);
    let live = rebuilt.names.resolve(&chamfer_face_name(spine));
    assert_eq!(live.len(), 1, "the chamfer survives the sketch edit");
    let c = live[0].fingerprint.centroid;
    let to_new = ((c[0] - 1.5).powi(2) + (c[1] + 0.5).powi(2)).sqrt();
    assert!(to_new < 0.5, "chamfer sits at the moved corner: {c:?}");
}

#[test]
fn chamfer_reports_error_when_reference_dies() {
    let mut pd = box_model();
    let first = pd.build();
    let spine = spine_name();
    let fingerprint = first.names.resolve(&spine)[0].fingerprint;
    add(
        &mut pd,
        CHAMFER,
        ModelingOperation::Chamfer(Chamfer::new(
            0.1,
            ChamferTarget::Edges(vec![TopoRef {
                name: spine,
                selector: RefSelector::Single,
                fingerprint,
                adjacency: vec![],
            }]),
        )),
    );
    // Delete both lines at the corner and close as a triangle.
    for id in [LINE_IDS[0], LINE_IDS[1]] {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(SKETCH),
            change: ModelingChange::Sketch(SketchChange::DeleteEntity {
                id: Uuid::from_u128(id),
            }),
        });
    }
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH),
        change: ModelingChange::Sketch(SketchChange::AddEntity {
            id: Uuid::from_u128(24),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(POINT_BASE),
                end: Uuid::from_u128(POINT_BASE + 2),
            },
        }),
    });
    let rebuilt = pd.build();
    assert!(
        rebuilt
            .errors
            .iter()
            .any(|e| e.step == Uuid::from_u128(CHAMFER)
                && e.error == WalkError::Chamfer(ChamferError::MissingTarget)),
        "{:?}",
        rebuilt.errors
    );
}
