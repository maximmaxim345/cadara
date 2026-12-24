use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::topo::name::TopoRef;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const FEATURE: u128 = 4;

/// An 80 x 60 x 40 box hollowed with walls `wall` thick and its top open.
fn open_box(wall: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(xy, 100, (-40.0, -30.0), (40.0, 30.0))),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 40.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    let top = built
        .shape
        .faces()
        .find(|f| f.centroid().is_some_and(|c| (c.z() - 40.0).abs() < 1e-6))
        .expect("the box has a top");
    let top = built
        .names
        .reference(&Shape::from_face(&top), &built.shape)
        .expect("the top is named");
    add(
        &mut pd,
        3,
        ModelingOperation::Shell(Shell {
            thickness: -wall,
            faces: vec![top],
        }),
    );
    pd
}

/// The four outer edges of the box's bottom.
fn bottom_edges(pd: &PersistentData) -> Vec<TopoRef> {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
        .shape
        .edges()
        .filter(|e| {
            e.centroid().is_some_and(|c| {
                c.z().abs() < 1e-6
                    && ((c.x().abs() - 40.0).abs() < 1e-6 || (c.y().abs() - 30.0).abs() < 1e-6)
            })
        })
        .map(|e| {
            built
                .names
                .reference(&Shape::from_edge(&e), &built.shape)
                .expect("the edge is named")
        })
        .collect()
}

fn chamfer(edges: Vec<TopoRef>, distance: f64) -> ModelingOperation {
    ModelingOperation::Chamfer(Chamfer {
        distance,
        target: ChamferTarget::Edges(edges),
    })
}

fn fillet(edges: Vec<TopoRef>, radius: f64) -> ModelingOperation {
    ModelingOperation::Fillet(Fillet {
        radius,
        target: FilletTarget::Edges(edges),
    })
}

/// The warnings of the feature `make` builds on the bottom edges of a box with walls `wall` thick.
fn warnings(wall: f64, make: fn(Vec<TopoRef>, f64) -> ModelingOperation, size: f64) -> Vec<String> {
    let mut pd = open_box(wall);
    let edges = bottom_edges(&pd);
    assert_eq!(edges.len(), 4);
    add(&mut pd, FEATURE, make(edges, size));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
        .warnings
        .iter()
        .filter(|w| w.step == Uuid::from_u128(FEATURE))
        .map(|w| w.message.clone())
        .collect()
}

#[test]
fn a_chamfer_through_a_thin_wall_warns() {
    assert_eq!(
        warnings(0.4, chamfer, 2.0),
        vec!["The chamfer cuts through a face behind its edges, so the body crosses itself. Try a smaller distance."]
    );
}

#[test]
fn a_fillet_through_a_thin_wall_warns() {
    assert_eq!(
        warnings(0.4, fillet, 2.0),
        vec!["The fillet cuts through a face behind its edges, so the body crosses itself. Try a smaller radius."]
    );
}

#[test]
fn a_chamfer_that_stays_in_the_wall_does_not_warn() {
    assert!(warnings(0.4, chamfer, 0.5).is_empty());
    assert!(warnings(0.4, fillet, 0.5).is_empty());
    assert!(warnings(4.0, chamfer, 2.0).is_empty());
}
