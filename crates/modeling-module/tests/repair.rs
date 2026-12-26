use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletChange, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::step_error::{FilletError, WalkError};
use modeling_module::topo::name::{
    CurveFragmentKey, FragmentStart, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use modeling_module::transfer::{Crossed, ModelIndex, Reader, Writer};
use module::DataSection;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::add;

const SKETCH: u128 = 100;
const EXTRUDE: u128 = 200;
const FILLET: u128 = 300;

fn spine_ref(pd: &PersistentData, incident: [u128; 2]) -> TopoRef {
    let mut keys = [
        CurveFragmentKey {
            entity: Uuid::from_u128(incident[0]),
            start: FragmentStart::Own,
        },
        CurveFragmentKey {
            entity: Uuid::from_u128(incident[1]),
            start: FragmentStart::Own,
        },
    ];
    keys.sort_unstable();
    let name = TopoName {
        step: Uuid::from_u128(EXTRUDE),
        kind: SubshapeKind::Edge,
        tag: NameTag::ExtrudeSpineEdge { incident: keys },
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
    let target = spine_ref(&pd, [20, 21]);
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet::new(0.1, FilletTarget::Edges(vec![target]))),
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
    let filleted_mass = healthy.shape.volume();
    assert!(filleted_mass < 1.0, "the fillet removes material");

    break_referenced_corner(&mut pd);
    let broken = pd.build();
    assert!(
        broken
            .errors
            .iter()
            .any(|e| e.step == Uuid::from_u128(FILLET)
                && e.error == WalkError::Fillet(FilletError::MissingTarget)),
        "{:?}",
        broken.errors
    );
    // The walk skipped the fillet, leaving the plain triangle prism.
    assert!((broken.shape.volume() - 0.5).abs() < 1e-6);

    // Reselecting another corner edge is a normal feature edit.
    let repaired_ref = spine_ref(&pd, [22, 24]);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(FILLET),
        change: ModelingChange::Fillet(FilletChange::SetTarget(FilletTarget::Edges(vec![
            repaired_ref,
        ]))),
    });
    let repaired = pd.build();
    assert!(repaired.errors.is_empty(), "{:?}", repaired.errors);
    assert!(
        repaired.shape.volume() < 0.5,
        "the fillet rebuilds on the reselected edge: {}",
        repaired.shape.volume()
    );
}

#[test]
fn a_fillet_that_keeps_some_edges_warns_of_the_lost_ones() {
    let mut pd = filleted_box();
    let kept = spine_ref(&pd, [22, 23]);
    let lost = pd
        .steps()
        .iter()
        .find_map(|s| match &s.operation {
            ModelingOperation::Fillet(Fillet {
                target: FilletTarget::Edges(edges),
                ..
            }) => edges.first().cloned(),
            _ => None,
        })
        .expect("the fillet holds its edge");
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(FILLET),
        change: ModelingChange::Fillet(FilletChange::SetTarget(FilletTarget::Edges(vec![
            lost, kept,
        ]))),
    });
    break_referenced_corner(&mut pd);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let warning = built
        .warnings
        .iter()
        .find(|w| w.step == Uuid::from_u128(FILLET))
        .expect("the fillet warns");
    assert_eq!(
        warning.message,
        "1 of 2 picked edges was lost after an earlier step changed."
    );
    assert_eq!(
        warning.pick_again,
        Some(WalkError::Fillet(FilletError::MissingTarget))
    );
    assert!(built.shape.volume() < 0.5, "the kept edge is rounded");
}

#[test]
fn a_pick_whose_name_is_gone_warns_when_its_position_alone_finds_it() {
    let mut pd = filleted_box();
    for change in [
        SketchChange::DeleteEntity {
            id: Uuid::from_u128(20),
        },
        SketchChange::AddEntity {
            id: Uuid::from_u128(25),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(10),
                end: Uuid::from_u128(11),
            },
        },
    ] {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(
        built.shape.volume() < 1.0,
        "the edge at (1, 0) is still rounded"
    );
    let warning = built
        .warnings
        .iter()
        .find(|w| w.step == Uuid::from_u128(FILLET))
        .expect("the fillet warns");
    assert_eq!(
        warning.message,
        "A pick was repaired from its position, check it."
    );
}

#[test]
fn a_kept_model_stands_for_a_sent_one_only_while_both_hold_the_same() {
    let edit = |step: u128, change: ModelingChange| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(step),
        change,
    };
    let healthy = filleted_box();
    let mut failed = healthy.clone();
    break_referenced_corner(&mut failed);
    let mut repaired = healthy.clone();
    for change in [
        SketchChange::DeleteEntity {
            id: Uuid::from_u128(20),
        },
        SketchChange::AddEntity {
            id: Uuid::from_u128(25),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(10),
                end: Uuid::from_u128(11),
            },
        },
    ] {
        repaired.apply(edit(SKETCH, ModelingChange::Sketch(change)));
    }
    let mut rounder = healthy.clone();
    rounder.apply(edit(
        FILLET,
        ModelingChange::Fillet(FilletChange::SetRadius(0.2)),
    ));
    let parts = [healthy, failed, repaired, rounder];
    let sent = parts.map(|part| Arc::new(part.build()));
    let kept = sent.each_ref().map(|model| {
        let mut writer = Writer::new();
        let index = writer.model(model);
        let (reader, index): (Reader, ModelIndex) =
            Reader::read(&writer.message(&index).unwrap()).unwrap();
        Arc::clone(reader.model(index).unwrap())
    });
    assert!(!sent[1].errors.is_empty() && !sent[2].warnings.is_empty());

    for (i, sent) in sent.iter().enumerate() {
        let mut writer = Writer::new();
        let index = writer.model(sent);
        let message = writer.message(&index).unwrap();
        for (j, kept) in kept.iter().enumerate() {
            let mut reader = Reader::default();
            reader
                .take_sharing(&message, &mut Crossed::default(), |index: &ModelIndex| {
                    [(*index, Arc::clone(kept))].into()
                })
                .unwrap();
            let taken = Arc::ptr_eq(reader.model(index).unwrap(), kept);
            assert_eq!(taken, i == j, "{i} {j}");
        }
    }
}
