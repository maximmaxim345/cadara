use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletChange, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    Create, ModelingTransaction, PersistentData, RepairTransactionHint, StepProblem,
};
use modeling_module::topo::name::{
    CurveFragmentKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use uuid::Uuid;

const SKETCH: u128 = 100;
const EXTRUDE: u128 = 200;
const FILLET: u128 = 300;

fn add(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: "x".into(),
        operation,
        part_number: None,
    }));
}

fn spine_ref(pd: &PersistentData, incident: [u128; 2]) -> TopoRef {
    let mut keys = [
        CurveFragmentKey {
            entity: Uuid::from_u128(incident[0]),
            fragment: 0,
        },
        CurveFragmentKey {
            entity: Uuid::from_u128(incident[1]),
            fragment: 0,
        },
    ];
    keys.sort_unstable();
    let name = TopoName {
        step: Uuid::from_u128(EXTRUDE),
        kind: SubshapeKind::Edge,
        tag: NameTag::ExtrudeSpineEdge {
            point: Uuid::nil(),
            incident: keys,
        },
        parents: vec![],
    };
    let fingerprint = pd.build().names.resolve(&name)[0].fingerprint;
    TopoRef {
        name,
        selector: RefSelector::Single,
        fingerprint,
        adjacency: vec![],
    }
}

fn filleted_box() -> PersistentData {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(10 + i as u128),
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
                    Uuid::from_u128(20 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(10 + i),
                        end: Uuid::from_u128(10 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
    };
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            mode: ExtrudeMode::Add,
            regions: RegionSelection::All,
            faces: Vec::new(),
        }),
    );
    let target = spine_ref(&pd, [20, 21]);
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet {
            radius: 0.1,
            target: FilletTarget::Edges(vec![target]),
        }),
    );
    pd
}

/// Cuts the corner at (1, 0) off entirely: the square becomes a triangle
/// and the filleted spine edge has no successor anywhere near it.
fn break_referenced_corner(pd: &mut PersistentData) {
    let changes = vec![
        SketchChange::DeletePoint {
            id: Uuid::from_u128(11),
        },
        SketchChange::AddEntity {
            id: Uuid::from_u128(24),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(10),
                end: Uuid::from_u128(12),
            },
        },
    ];
    for change in changes {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    }
}

#[test]
fn broken_fillet_reference_is_repairable_by_reselecting() {
    let mut pd = filleted_box();
    let healthy = pd.build();
    assert!(healthy.errors.is_empty(), "{:?}", healthy.errors);
    let filleted_mass = healthy.shape.mass();
    assert!(filleted_mass < 1.0, "the fillet removes material");

    break_referenced_corner(&mut pd);
    let broken = pd.build();
    assert!(
        broken.problems.iter().any(|p| matches!(
            p,
            StepProblem::RepairableReference {
                step,
                transaction_hint: RepairTransactionHint::FilletTarget,
                ..
            } if *step == Uuid::from_u128(FILLET)
        )),
        "{:?}",
        broken.problems
    );
    // The walk skipped the fillet, leaving the plain triangle prism.
    assert!((broken.shape.mass() - 0.5).abs() < 1e-6);

    // Reselecting another corner edge is a normal feature edit.
    let repaired_ref = spine_ref(&pd, [22, 24]);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(FILLET),
        change: ModelingChange::Fillet(FilletChange::SetTarget(FilletTarget::Edges(vec![
            repaired_ref,
        ]))),
    });
    let repaired = pd.build();
    assert!(repaired.problems.is_empty(), "{:?}", repaired.problems);
    assert!(
        repaired.shape.mass() < 0.5,
        "the fillet rebuilds on the reselected edge: {}",
        repaired.shape.mass()
    );
}
