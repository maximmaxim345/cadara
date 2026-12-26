use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::topo::name::{NameTag, RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::add;

const SKETCH: u128 = 100;
const BASE: u128 = 200;
const PULL: u128 = 300;
const FILLET: u128 = 400;

/// A 2 x 2 x 2 box standing on the XY plane.
fn cube() -> PersistentData {
    let corners = [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4u128)
            .map(|i| {
                let (x, y) = corners[i as usize];
                (
                    Uuid::from_u128(10 + i),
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
        BASE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: ExtrudeExtent::Blind { depth: 2.0 },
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

/// A reference to the built face or edge whose centroid lies at `at`.
fn reference_at(pd: &PersistentData, at: [f64; 3], edge: bool) -> TopoRef {
    let built = pd.build();
    let subs: Vec<Shape> = if edge {
        built.shape.edges().map(|e| Shape::from_edge(&e)).collect()
    } else {
        built.shape.faces().map(|f| Shape::from_face(&f)).collect()
    };
    let sub = subs
        .into_iter()
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the model has a subshape there");
    TopoRef {
        name: built
            .names
            .name_of(&sub)
            .expect("every subshape is named")
            .clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&sub),
        adjacency: vec![],
    }
}

fn pull(pd: &mut PersistentData, face: TopoRef, depth: f64, mode: ExtrudeMode) {
    add(
        pd,
        PULL,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::nil(),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(mode),
            owns_faces: false,
            regions: RegionSelection::Regions(vec![]),
            faces: vec![face],
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
}

fn assert_clean(pd: &PersistentData) {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
}

#[test]
fn bottom_face_pulls_away_from_the_body() {
    let mut pd = cube();
    let bottom = reference_at(&pd, [1.0, 1.0, 0.0], false);
    pull(&mut pd, bottom, 1.0, ExtrudeMode::Add);
    assert_clean(&pd);
    assert!((pd.shape().volume() - 12.0).abs() < 1e-6);
}

#[test]
fn negative_subtract_pushes_the_face_into_the_body() {
    let mut pd = cube();
    let top = reference_at(&pd, [1.0, 1.0, 2.0], false);
    pull(&mut pd, top, -0.5, ExtrudeMode::Subtract);
    assert_clean(&pd);
    assert!((pd.shape().volume() - 6.0).abs() < 1e-6);
}

#[test]
fn pulled_face_follows_an_upstream_resize() {
    let mut pd = cube();
    let top = reference_at(&pd, [1.0, 1.0, 2.0], false);
    pull(&mut pd, top, 1.0, ExtrudeMode::Add);
    for (point, x, y) in [(11, 3.0, 0.0), (12, 3.0, 3.0), (13, 0.0, 3.0)] {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(SKETCH),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: Uuid::from_u128(point),
                pos: Point2D::new(x, y),
            }),
        });
    }
    assert_clean(&pd);
    assert!((pd.shape().volume() - 27.0).abs() < 1e-6);
}

#[test]
fn fillet_on_a_pulled_cap_edge_survives_an_upstream_depth_change() {
    let mut pd = cube();
    let top = reference_at(&pd, [1.0, 1.0, 2.0], false);
    pull(&mut pd, top, 1.0, ExtrudeMode::Add);
    let edge = reference_at(&pd, [1.0, 0.0, 3.0], true);
    assert!(matches!(edge.name.tag, NameTag::FaceExtrudeCapEdge { .. }));
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet::new(0.2, FilletTarget::Edges(vec![edge]))),
    );
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(BASE),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: 3.0,
        })),
    });
    assert_clean(&pd);
    let volume = pd.shape().volume();
    assert!(volume < 16.0 - 1e-3 && volume > 15.0, "{volume}");
}

/// The model after the bottom of [`common::bottle`] is pulled 5 with the mode left to the depth.
fn bottle_bottom_pulled(faces_oriented: bool) -> modeling_module::persistent_data::BuiltModel {
    let mut pd = common::bottle(SKETCH, BASE);
    let bottom = reference_at(&pd, [0.0; 3], false);
    add(
        &mut pd,
        PULL,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::nil(),
            extent: ExtrudeExtent::Blind { depth: 5.0 },
            picked_mode: None,
            owns_faces: false,
            regions: RegionSelection::Regions(vec![]),
            faces: vec![bottom],
            faces_oriented,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd.build()
}

#[test]
fn a_revolved_bottom_pulls_away_from_the_body() {
    let before = common::bottle(SKETCH, BASE).build().shape.volume();
    let built = bottle_bottom_pulled(true);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let added = built.shape.volume() - before;
    let expected = std::f64::consts::PI * 20.0 * 20.0 * 5.0;
    assert!((added - expected).abs() < 1e-3 * expected, "{added}");
}

#[test]
fn a_saved_pull_of_a_revolved_bottom_builds_as_saved() {
    let before = common::bottle(SKETCH, BASE).build().shape.volume();
    let built = bottle_bottom_pulled(false);
    assert_eq!(built.warnings.len(), 1, "{:?}", built.warnings);
    assert!((built.shape.volume() - before).abs() < 1e-6);
}

#[test]
fn a_saved_extrude_given_new_faces_pulls_a_revolved_bottom_away_from_the_body() {
    let mut pd = common::bottle(SKETCH, BASE);
    let before = pd.build().shape.volume();
    let bottom = reference_at(&pd, [0.0; 3], false);
    let saved = Extrude {
        sketch_id: Uuid::nil(),
        extent: ExtrudeExtent::Blind { depth: 5.0 },
        picked_mode: None,
        owns_faces: false,
        regions: RegionSelection::Regions(vec![]),
        faces: Vec::new(),
        faces_oriented: false,
        ends_on_plane: false,
        taper: 0.0,
    };
    add(&mut pd, PULL, ModelingOperation::Extrude(saved.clone()));
    let picked = Extrude {
        faces: vec![bottom],
        faces_oriented: true,
        ..saved.clone()
    };
    for change in saved.changes_to(&picked) {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(PULL),
            change: ModelingChange::Extrude(change),
        });
    }
    let built = pd.build();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let added = built.shape.volume() - before;
    let expected = std::f64::consts::PI * 20.0 * 20.0 * 5.0;
    assert!((added - expected).abs() < 1e-3 * expected, "{added}");
}
