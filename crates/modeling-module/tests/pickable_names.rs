use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::topo::name::{
    CurveFragmentKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use uuid::Uuid;

mod common;
use common::{add, cube};

/// The vertical edge of `cube(_, _, 1)` where lines `a` and `b` of its sketch meet.
fn spine(a: u128, b: u128) -> TopoName {
    let key = |entity| CurveFragmentKey {
        entity: Uuid::from_u128(entity),
        fragment: 0,
    };
    TopoName {
        step: Uuid::from_u128(2),
        kind: SubshapeKind::Edge,
        tag: NameTag::ExtrudeSpineEdge {
            incident: [key(a), key(b)],
        },
        parents: vec![],
    }
}

fn edge_ref(built: &BuiltModel, name: TopoName) -> TopoRef {
    TopoRef {
        fingerprint: built.names.resolve(&name)[0].fingerprint,
        name,
        selector: RefSelector::Single,
        adjacency: vec![],
    }
}

/// A unit cube with its vertical edge at (1, 0) filleted.
fn filleted_cube() -> PersistentData {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let target = edge_ref(&pd.build(), spine(110, 111));
    add(
        &mut pd,
        3,
        ModelingOperation::Fillet(Fillet {
            radius: 0.2,
            target: FilletTarget::Edges(vec![target]),
        }),
    );
    pd
}

#[test]
fn fillet_keeps_the_names_of_untouched_edges() {
    let built = filleted_cube().build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let far = built.names.resolve(&spine(112, 113));
    assert_eq!(far.len(), 1, "the far spine edge keeps its extrude name");
    let c = far[0].fingerprint.centroid;
    assert!(c[0].abs() < 1e-9 && (c[1] - 1.0).abs() < 1e-9, "{c:?}");
}
