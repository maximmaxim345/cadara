use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::split::{Split, SplitTool};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::{SplitError, WalkError};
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
    ModelingOperation::Chamfer(Chamfer::new(distance, ChamferTarget::Edges(edges)))
}

fn fillet(edges: Vec<TopoRef>, radius: f64) -> ModelingOperation {
    ModelingOperation::Fillet(Fillet::new(radius, FilletTarget::Edges(edges)))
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

/// An L-shaped guard along the box's edge at y = -30, flat against the wall and the bottom past both ends of a fillet.
fn corner_guard() -> Sketch {
    let corners = [
        (-32.0, -2.0),
        (-20.0, -2.0),
        (-20.0, 0.0),
        (-30.0, 0.0),
        (-30.0, 12.0),
        (-32.0, 12.0),
    ];
    let id = |n: usize| Uuid::from_u128(500 + n as u128);
    let count = corners.len();
    let points = corners.iter().enumerate().map(|(i, (y, z))| {
        let pos = Point2D::new(*y, *z);
        (id(i), SketchPoint { pos, fixed: false })
    });
    let lines = (0..count).map(|i| {
        let (start, end) = (id(i), id((i + 1) % count));
        (id(10 + i), SketchEntity::Line { start, end })
    });
    Sketch {
        plane: SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::YZ)),
            distance: -20.0,
        },
        points: points.collect(),
        entities: lines.collect(),
        ..Sketch::default()
    }
}

/// The guard touches the fillet along both its ends, and the crossing near it was there before.
#[test]
fn a_guard_joins_a_box_that_already_crosses_itself() {
    let mut pd = open_box(0.4);
    let edges = bottom_edges(&pd);
    add(&mut pd, FEATURE, fillet(edges, 2.0));
    let before = pd.build();
    assert!(before.shape.self_intersects());
    add(&mut pd, 5, ModelingOperation::Sketch(corner_guard()));
    add(
        &mut pd,
        6,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(5),
            extent: ExtrudeExtent::Blind { depth: 40.0 },
            picked_mode: Some(ExtrudeMode::Add),
            ..Extrude::default()
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.warnings, before.warnings);
    assert_eq!(built.bodies.len(), 1);
    let volume = |model: &BuiltModel| model.shape.measures().expect("a measured body").volume;
    let added = volume(&built) - volume(&before);
    assert!((added - 48.0 * 40.0).abs() < 0.01, "{added}");
}

#[test]
fn a_split_through_a_box_that_crosses_itself_says_so() {
    for plane in [Plane::YZ, Plane::XZ] {
        let mut pd = open_box(0.4);
        let edges = bottom_edges(&pd);
        add(&mut pd, FEATURE, fillet(edges, 2.0));
        let before = pd.build();
        assert!(before.shape.self_intersects());
        let split = Split {
            bodies: vec![before.bodies[0].id.clone()],
            tool: Some(SplitTool::World(plane)),
        };
        add(&mut pd, 5, ModelingOperation::Split(split));
        let built = pd.build();
        assert_eq!(built.bodies.len(), 1);
        assert_eq!(built.errors.len(), 1);
        assert_eq!(
            built.errors[0].error,
            WalkError::Split(SplitError::CrossesItself)
        );
    }
}
