use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::Operation;
use uuid::Uuid;

fn ex() -> Extrude {
    Extrude {
        sketch_id: Uuid::nil(),
        extent: ExtrudeExtent::Blind { depth: 1.0 },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    }
}

#[test]
fn extrude_set_extent_changes_only_extent() {
    let mut e = ex();
    e.apply_change(ExtrudeChange::SetExtent(ExtrudeExtent::Symmetric {
        depth: 7.5,
    }));
    assert_eq!(e.extent, ExtrudeExtent::Symmetric { depth: 7.5 });
    assert_eq!(e.mode(), ExtrudeMode::Add);
}

#[test]
fn extrude_set_sketch_id_changes_only_sketch_id() {
    let mut e = ex();
    let new_id = Uuid::new_v4();
    e.apply_change(ExtrudeChange::SetSketchId(new_id));
    assert_eq!(e.sketch_id, new_id);
    assert_eq!(e.extent, ExtrudeExtent::Blind { depth: 1.0 });
}

#[test]
fn extrude_set_mode_changes_only_mode() {
    let mut e = ex();
    e.apply_change(ExtrudeChange::SetMode(Some(ExtrudeMode::Subtract)));
    assert_eq!(e.mode(), ExtrudeMode::Subtract);
    assert_eq!(e.extent, ExtrudeExtent::Blind { depth: 1.0 });
}

use modeling_module::operation::fillet::{Fillet, FilletChange, FilletTarget};
use modeling_module::topo::name::{
    Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};

fn test_ref(kind: SubshapeKind, marker: u128) -> TopoRef {
    TopoRef {
        name: TopoName {
            step: Uuid::from_u128(marker),
            kind,
            tag: NameTag::FilletFace,
            parents: vec![],
        },
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [0.0; 3],
            size: 0.0,
            geometry: GeometryKey::Unknown,
        },
        adjacency: vec![],
    }
}

#[test]
fn fillet_default_has_no_target_yet() {
    // Inert until picked: the pickable edges stay the upstream ones.
    let f = Fillet::default();
    assert_eq!(f.target, FilletTarget::Edges(Vec::new()));
}

#[test]
fn fillet_set_radius_changes_only_radius() {
    let mut f = Fillet {
        radius: 0.5,
        target: FilletTarget::WholeBody,
    };
    f.apply_change(FilletChange::SetRadius(1.25));
    assert_eq!(f.radius, 1.25);
    assert_eq!(f.target, FilletTarget::WholeBody);
}

#[test]
fn fillet_set_target_replaces_target_leaves_radius() {
    let mut f = Fillet {
        radius: 0.5,
        target: FilletTarget::WholeBody,
    };
    f.apply_change(FilletChange::SetTarget(FilletTarget::Face(Box::new(
        test_ref(SubshapeKind::Face, 3),
    ))));
    assert_eq!(
        f.target,
        FilletTarget::Face(Box::new(test_ref(SubshapeKind::Face, 3)))
    );
    assert_eq!(f.radius, 0.5);
}

#[test]
fn fillet_set_target_to_edges() {
    let mut f = Fillet::default();
    let edges = vec![
        test_ref(SubshapeKind::Edge, 0),
        test_ref(SubshapeKind::Edge, 2),
    ];
    f.apply_change(FilletChange::SetTarget(FilletTarget::Edges(edges.clone())));
    assert_eq!(f.target, FilletTarget::Edges(edges));
}
