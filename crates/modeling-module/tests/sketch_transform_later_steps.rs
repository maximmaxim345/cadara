//! Steps after a sketch keep the region and the edge they were given when its curves move.

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_commit::solve_edit;
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::sketch_transform::{move_changes, Transform};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const SKETCH: u128 = 1;
const EXTRUDE: u128 = 2;
const FILLET: u128 = 3;
const DEPTH: f64 = 5.0;
const SIDES: [Uuid; 4] = [id(110), id(111), id(112), id(113)];

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// A 40 x 20 rectangle from the origin: points 100 to 103, lines 110 to 113.
fn rectangle() -> Sketch {
    rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (40.0, 20.0))
}

/// The rectangle with its first corner on the corner of a hexagon to its left.
fn rectangle_on_a_hexagon() -> Sketch {
    let hexagon = id(77);
    let corner = polygon_part(hexagon, PolygonPart::Corner(0));
    let point = |id, x| SketchChange::AddPoint {
        id,
        point: SketchPoint {
            pos: Point2D::new(x, 0.0),
            fixed: false,
        },
    };
    let mut sketch = rectangle();
    for change in [
        point(id(4), -10.0),
        point(corner, 0.0),
        SketchChange::SetPolygon {
            id: hexagon,
            polygon: SketchPolygon {
                center: id(4),
                sides: 6,
                fit: PolygonFit::Circumscribed,
            },
        },
        SketchChange::SetEntity {
            id: SIDES[0],
            entity: SketchEntity::Line {
                start: corner,
                end: id(101),
            },
        },
        SketchChange::SetEntity {
            id: SIDES[3],
            entity: SketchEntity::Line {
                start: id(103),
                end: corner,
            },
        },
        SketchChange::DeletePoint { id: id(100) },
    ] {
        sketch.apply_change(change);
    }
    sketch
}

/// Where the edge straight up at the corner of point `corner` has its middle.
fn upright(sketch: &Sketch, corner: Uuid) -> [f64; 3] {
    let at = sketch.point_position(corner).expect("the corner is there");
    [at.x, at.y, DEPTH / 2.0]
}

/// `sketch` with the region of the rectangle extruded and the edge at point 102 filleted.
fn modeled(sketch: Sketch) -> PersistentData {
    let region = build_profile(id(SKETCH), &sketch)
        .region_containing(Point2D::new(20.0, 10.0))
        .expect("the rectangle is a region")
        .clone();
    let edge_at = upright(&sketch, id(102));
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(SKETCH),
            extent: ExtrudeExtent::Blind { depth: DEPTH },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::Regions(vec![RegionRef {
                boundary: region.key.boundary.clone(),
                key: region.key,
                probe: region.probe,
                pattern: None,
                accepted: Vec::new(),
            }]),
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let at = NameRegistry::fingerprint(e).centroid;
            at.iter().zip(&edge_at).all(|(a, b)| (a - b).abs() < 1e-9)
        })
        .expect("the body has the edge");
    let pick = built
        .names
        .reference(&edge, &built.shape)
        .expect("the edge is named");
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet {
            radius: 3.0,
            target: FilletTarget::Edges(vec![pick]),
            more_sets: vec![],
            end: None,
        }),
    );
    pd
}

/// Moves the rectangle of `sketch` under its extrude and fillet, and compares the bodies.
#[track_caller]
fn assert_the_body_moves_along(sketch: Sketch, transform: Transform) {
    let mut pd = modeled(sketch.clone());
    let before = pd.build();
    assert!(before.errors.is_empty(), "{:?}", before.errors);
    let transformed =
        move_changes(&sketch, &SIDES, transform, &[], id(0xd1a106)).expect("the rectangle moves");
    let changes =
        solve_edit(&sketch, None, transformed.changes, false).expect("no shape is asked for");
    for change in changes {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    }

    let after = pd.build();
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert!((after.shape.volume() - before.shape.volume()).abs() < 1e-6);
    let corners = [100, 101, 102, 103].map(|n| {
        let at = [(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)][n - 100];
        transform.place(Point2D::new(at.0, at.1))
    });
    let upright_at = |p: Point2D| {
        after.shape.edges().any(|e| {
            let at = NameRegistry::fingerprint(&Shape::from_edge(&e)).centroid;
            Point2D::new(at[0], at[1]).distance(p) < 1e-6
        })
    };
    let sharp = corners.map(upright_at);
    assert_eq!(sharp, [true, true, false, true], "the same edge is rounded");
}

#[test]
fn a_turned_rectangle_keeps_its_extrude_and_the_fillet_of_an_edge() {
    let turn = Transform {
        center: Point2D::new(5.0, 5.0),
        shift: Point2D::new(12.0, -3.0),
        angle: 0.5,
        ..Transform::default()
    };
    assert_the_body_moves_along(rectangle(), turn);
}

#[test]
fn a_rectangle_let_go_of_a_corner_keeps_its_extrude_and_the_fillet_of_an_edge() {
    let shift = Transform {
        shift: Point2D::new(12.0, 0.0),
        ..Transform::default()
    };
    assert_the_body_moves_along(rectangle_on_a_hexagon(), shift);
}
