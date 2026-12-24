//! A line splitting an outline edge of an extruded rectangle keeps every
//! name of the box, so a fillet on the corner next to the split resolves by name.

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_edit::trim_changes;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, Delete, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::topo::name::{TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const SKETCH: u128 = 1;
const EXTRUDE: u128 = 2;
const FILLET: u128 = 3;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn point(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

/// A 50 x 30 rectangle into -Y drawn like the rectangle tool, clockwise
/// from (0, 0): the right line 21 ends at the (50, -30) corner, the bottom line 22 starts there.
fn rect() -> Sketch {
    let corners = [(0.0, 0.0), (50.0, 0.0), (50.0, -30.0), (0.0, -30.0)];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| (id(10 + i as u128), point(*x, *y)))
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    id(20 + i),
                    SketchEntity::Line {
                        start: id(10 + i),
                        end: id(10 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

/// The names of every face and edge of `built`.
fn all_names(built: &BuiltModel) -> Vec<TopoName> {
    built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
        .map(|sub| {
            built
                .names
                .name_of(&sub)
                .cloned()
                .expect("every subshape is named")
        })
        .collect()
}

/// `sketch` extruded 10 from the region holding `probe`, with the edge
/// whose centroid is `edge_at` filleted, the fillet's pick and the names of the body.
fn filleted(
    sketch: Sketch,
    probe: Point2D,
    edge_at: [f64; 3],
    radius: f64,
) -> (PersistentData, TopoRef, Vec<TopoName>) {
    let mut pd = PersistentData::default();
    let region = build_profile(id(SKETCH), &sketch)
        .region_containing(probe)
        .expect("a region holds the probe")
        .clone();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(SKETCH),
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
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
            taper: 0.0,
        }),
    );
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let c = NameRegistry::fingerprint(e).centroid;
            c.iter().zip(&edge_at).all(|(a, b)| (a - b).abs() < 1e-9)
        })
        .expect("the body has the edge");
    let pick = built.names.reference(&edge, &built.shape).unwrap();
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet {
            radius,
            target: FilletTarget::Edges(vec![pick.clone()]),
        }),
    );
    (pd, pick, all_names(&built))
}

/// The rectangle's box with the corner edge at (50, -30) filleted.
fn filleted_box() -> (PersistentData, TopoRef, Vec<TopoName>) {
    filleted(rect(), Point2D::new(25.0, -15.0), [50.0, -30.0, 5.0], 3.0)
}

fn edit(pd: &mut PersistentData, changes: Vec<SketchChange>) {
    for change in changes {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    }
}

/// Adds line `base + 2` from point `base` at `a` to point `base + 1` at `b`.
fn add_line(pd: &mut PersistentData, base: u128, a: (f64, f64), b: (f64, f64)) {
    edit(
        pd,
        vec![
            SketchChange::AddPoint {
                id: id(base),
                point: point(a.0, a.1),
            },
            SketchChange::AddPoint {
                id: id(base + 1),
                point: point(b.0, b.1),
            },
            SketchChange::AddEntity {
                id: id(base + 2),
                entity: SketchEntity::Line {
                    start: id(base),
                    end: id(base + 1),
                },
            },
        ],
    );
}

/// The fillet builds, and every name of the body, the fillet's pick
/// included, still resolves to one subshape before the fillet.
fn assert_names_kept(pd: &PersistentData, pick: &TopoRef, names: &[TopoName]) {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mut unfilleted = pd.clone();
    unfilleted.apply(ModelingTransaction::Delete(Delete {
        id: id(FILLET),
        name: String::new(),
    }));
    let unfilleted = unfilleted.build();
    for name in names.iter().chain([&pick.name]) {
        assert_eq!(unfilleted.names.resolve(name).len(), 1, "{name:?}");
    }
}

#[test]
fn a_line_across_keeps_the_names() {
    let (mut pd, pick, names) = filleted_box();
    add_line(&mut pd, 40, (0.0, -20.0), (50.0, -20.0));
    assert_names_kept(&pd, &pick, &names);
}

#[test]
fn a_cut_off_corner_keeps_the_names() {
    let (mut pd, pick, names) = filleted_box();
    add_line(&mut pd, 40, (38.0, -30.0), (50.0, -18.0));
    assert_names_kept(&pd, &pick, &names);
}

#[test]
fn a_trimmed_crossing_line_keeps_the_names() {
    let (mut pd, pick, names) = filleted_box();
    add_line(&mut pd, 40, (35.0, -10.0), (60.0, -10.0));
    let built = pd.build();
    let (_, sketch) = built
        .sketches
        .iter()
        .find(|(s, _)| *s == id(SKETCH))
        .expect("the sketch is walked");
    let mut fresh = 100;
    let changes = trim_changes(sketch, id(42), Point2D::new(56.0, -10.0), || {
        fresh += 1;
        id(fresh)
    })
    .expect("the overhang is trimmable");
    edit(&mut pd, changes);
    assert_names_kept(&pd, &pick, &names);
}

/// `sketch` with line 82 across it at y -20.
fn with_line_across(mut sketch: Sketch) -> Sketch {
    sketch
        .points
        .extend([(id(80), point(0.0, -20.0)), (id(81), point(50.0, -20.0))]);
    sketch.entities.push((
        id(82),
        SketchEntity::Line {
            start: id(80),
            end: id(81),
        },
    ));
    sketch
}

#[test]
fn a_line_ending_inside_a_split_keeps_the_names() {
    // The bottom region's right side starts at the line across, a T line with a smaller id cuts it again.
    let sketch = with_line_across(rect());
    let (mut pd, pick, names) =
        filleted(sketch, Point2D::new(25.0, -25.0), [50.0, -30.0, 5.0], 3.0);
    add_line(&mut pd, 30, (40.0, -25.0), (50.0, -25.0));
    assert_names_kept(&pd, &pick, &names);
}

#[test]
fn a_line_ending_inside_a_split_keeps_the_names_counterclockwise() {
    // The top region's loop runs along its right side 21 and starts inside it, at the T line's fragment.
    let sketch = with_line_across(rect_sketch(
        SketchPlane::World(Plane::XY),
        10,
        (0.0, -30.0),
        (50.0, 0.0),
    ));
    let (mut pd, pick, names) = filleted(sketch, Point2D::new(25.0, -5.0), [50.0, 0.0, 5.0], 3.0);
    add_line(&mut pd, 30, (40.0, -10.0), (50.0, -10.0));
    assert_names_kept(&pd, &pick, &names);
}

#[test]
fn a_line_ending_on_a_circle_keeps_the_names() {
    let circle = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(id(10), point(0.0, 0.0))],
        entities: vec![(
            id(20),
            SketchEntity::Circle {
                center: id(10),
                radius: 10.0,
            },
        )],
        ..Sketch::default()
    };
    let (mut pd, pick, names) = filleted(circle, Point2D::new(0.0, 0.0), [0.0, 0.0, 10.0], 1.0);
    add_line(&mut pd, 40, (2.0, 0.0), (10.0, 0.0));
    assert_names_kept(&pd, &pick, &names);
}
