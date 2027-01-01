// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

//! Which holes of a part count as made like one of them.

mod common;
use common::{add, rect_sketch};
use modeling_module::holes::{like_holes, HoleError, HoleKey, LikeHoles};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Drill, Hole, HoleKind, HoleTip};
use modeling_module::operation::import::Import;
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::snap::{FaceNormal, SnapGeometry};
use modeling_module::topo::name::{NameTag, SubshapeKind, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use nalgebra::Point3;
use occara::shape::{Edge, Face, Shape};
use std::collections::HashSet;
use std::f64::consts::TAU;
use std::sync::Arc;
use uuid::Uuid;

const PLATE: u128 = 1000;
const HOLE: u128 = 3;
const PATTERN: u128 = 4;
/// The radius of the bolt circle and of its holes.
const CIRCLE: f64 = 20.0;
const RADIUS: f64 = 2.5;
const THICK: f64 = 5.0;
const SLOT: u128 = 5000;
const BRACKET: f64 = 45.0;

fn spot(index: u32) -> (f64, f64) {
    let angle = TAU * f64::from(index) / 8.0;
    (CIRCLE * angle.cos(), CIRCLE * angle.sin())
}

fn extrude(sketch: u128, mode: ExtrudeMode, extent: ExtrudeExtent) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent,
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// A plate of 60 x 60 x 5 mm around the origin, standing on the XY plane.
fn plate() -> PersistentData {
    let mut pd = PersistentData::default();
    let sketch = rect_sketch(
        SketchPlane::World(Plane::XY),
        PLATE,
        (-30.0, -30.0),
        (30.0, 30.0),
    );
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    let up = ExtrudeExtent::Blind { depth: THICK };
    add(&mut pd, 2, extrude(1, ExtrudeMode::Add, up));
    pd
}

fn drill(pd: &mut PersistentData, step: u128, centers: &[(f64, f64)], kind: HoleKind) {
    drill_with(pd, step, centers, kind, None);
}

fn drill_with(
    pd: &mut PersistentData,
    step: u128,
    centers: &[(f64, f64)],
    kind: HoleKind,
    drill: Option<Drill>,
) {
    add(
        pd,
        step,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: centers.iter().map(|(x, y)| Point2D::new(*x, *y)).collect(),
            kind,
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill,
            size: None,
            thread: None,
            concentric: None,
            along: None,
            cylinder: None,
        }),
    );
}

const SIMPLE: HoleKind = HoleKind::Simple {
    diameter: 2.0 * RADIUS,
};

/// One hole copied around the plate by a Pattern step.
fn by_pattern(count: u32) -> PersistentData {
    let mut pd = plate();
    drill(&mut pd, HOLE, &[spot(0)], SIMPLE);
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Circular {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            axis: Axis::world(WorldAxis::Z),
            count,
            angle: TAU,
        }),
    );
    pd
}

/// A cut along Y between the heights 5 and 40, open towards +X.
fn slot(pd: &mut PersistentData) {
    let sketch = rect_sketch(
        SketchPlane::World(Plane::XZ),
        SLOT,
        (-25.0, 5.0),
        (31.0, 40.0),
    );
    add(pd, SLOT, ModelingOperation::Sketch(sketch));
    let extent = ExtrudeExtent::Symmetric { depth: 80.0 };
    add(pd, SLOT + 1, extrude(SLOT, ExtrudeMode::Subtract, extent));
}

/// A bracket of 60 x 60 x 45 mm with a flange of 5 mm below and above and one hole after the
/// other through both.
fn bracket(cut: impl FnOnce(&mut PersistentData), slot_first: bool) -> PersistentData {
    let mut pd = PersistentData::default();
    let sketch = rect_sketch(
        SketchPlane::World(Plane::XY),
        PLATE,
        (-30.0, -30.0),
        (30.0, 30.0),
    );
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    let up = ExtrudeExtent::Blind { depth: BRACKET };
    add(&mut pd, 2, extrude(1, ExtrudeMode::Add, up));
    if slot_first {
        slot(&mut pd);
        cut(&mut pd);
    } else {
        cut(&mut pd);
        slot(&mut pd);
    }
    pd
}

/// One Hole step with eight centers.
fn by_centers() -> PersistentData {
    let mut pd = plate();
    let centers: Vec<_> = (0..8).map(spot).collect();
    drill(&mut pd, HOLE, &centers, SIMPLE);
    pd
}

fn circles(centers: &[(f64, f64)], radius: f64) -> Sketch {
    let ids = |i: usize| {
        (
            Uuid::from_u128(7000 + i as u128),
            Uuid::from_u128(8000 + i as u128),
        )
    };
    let points = centers.iter().enumerate().map(|(i, (x, y))| {
        let pos = Point2D::new(*x, *y);
        (ids(i).0, SketchPoint { pos, fixed: false })
    });
    let entities = (0..centers.len()).map(|i| {
        let (center, id) = ids(i);
        (id, SketchEntity::Circle { center, radius })
    });
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: points.collect(),
        entities: entities.collect(),
        ..Sketch::default()
    }
}

/// Circles of one sketch at `centers` cut by one Extrude.
fn cut_circles(pd: &mut PersistentData, centers: &[(f64, f64)]) {
    let sketch = circles(centers, RADIUS);
    add(pd, HOLE, ModelingOperation::Sketch(sketch));
    let through = ExtrudeExtent::ThroughAll;
    add(pd, PATTERN, extrude(HOLE, ExtrudeMode::Subtract, through));
}

/// Eight circles of one sketch cut by one Extrude.
fn by_circles() -> PersistentData {
    let mut pd = plate();
    cut_circles(&mut pd, &(0..8).map(spot).collect::<Vec<_>>());
    pd
}

struct Files(Arc<project::Attachment>);

impl modeling_module::inputs::ProjectInputs for Files {
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Some(Arc::clone(&self.0))
    }
}

/// `part` exported as STEP and imported into another part.
fn imported(part: &PersistentData) -> BuiltModel {
    let bytes = occara::step::write(&occara::step::Product {
        name: "Plate".into(),
        content: occara::step::Content::Part(built(part).shape.clone(), None),
    })
    .expect("the plate exports");
    let reg = project::ModuleRegistry::new();
    let mut project = project::Project::new();
    let mut cb = project::ChangeBuilder::from(&project);
    let attachment = cb.add_attachment(bytes);
    project.apply_changes(cb, &reg).expect("the file attaches");
    let view = project.create_view(&reg).expect("the project replays");
    let files = Files(Arc::clone(
        view.attachment(attachment).expect("the file is attached"),
    ));
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Import(Import {
            attachment,
            file_name: "plate.step".into(),
            placed_as_written: true,
            part: None,
            names: None,
            format: modeling_module::operation::import::FileFormat::Step,
        }),
    );
    let built = pd.build_with(&files);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

fn built(part: &PersistentData) -> BuiltModel {
    let built = part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

/// The wall around the hole at `at`, seen from above.
fn wall_at(model: &BuiltModel, at: (f64, f64)) -> Face {
    model
        .shape
        .faces()
        .find(|f| {
            f.cylinder_radius()
                .is_some_and(|r| (r - RADIUS).abs() < 1e-6)
                && f.revolution_axis().is_some_and(|a| {
                    let p = a.location();
                    (p.x() - at.0).hypot(p.y() - at.1) < 1e-6
                })
        })
        .expect("a hole lies there")
}

/// The circle at the top or bottom of `wall`.
fn rim(wall: &Face, z: f64) -> Shape {
    let rim = wall.edges().find(|e| {
        e.circle_axis()
            .is_some_and(|a| (a.location().z() - z).abs() < 1e-6)
    });
    Shape::from_edge(&rim.expect("the wall ends there"))
}

fn reference(model: &BuiltModel, sub: &Shape) -> TopoRef {
    model
        .names
        .reference(sub, &model.shape)
        .expect("the subshape is named")
}

fn like(model: &BuiltModel, at: &SnapGeometry) -> Result<LikeHoles, HoleError> {
    like_holes(model, at, FaceNormal::Outward)
}

/// Every snap a joint may sit on in the hole at `at`, on its top.
fn snaps(model: &BuiltModel, at: (f64, f64)) -> [SnapGeometry; 3] {
    let wall = wall_at(model, at);
    let face = reference(model, &Shape::from_face(&wall));
    let rim = reference(model, &rim(&wall, THICK));
    [
        SnapGeometry::CircleCenter(rim.clone()),
        SnapGeometry::CylinderEnd {
            face: Box::new(face.clone()),
            rim,
        },
        SnapGeometry::CylinderAxis(face),
    ]
}

/// Asserts that from any of the eight holes the other seven are found, each once and with its own name.
fn assert_finds_the_others(model: &BuiltModel) {
    for own in [0, 3] {
        for (index, snap) in snaps(model, spot(own)).iter().enumerate() {
            let holes = like(model, snap).expect("the snap lies in a hole");
            let z = if index == 2 { THICK / 2.0 } else { THICK };
            assert_eq!(holes.others.len(), 7, "{snap:?}: {holes:#?}");
            for other in (0..8).filter(|i| *i != own) {
                let (x, y) = spot(other);
                let expected = Point3::new(x, y, z);
                let found = holes
                    .others
                    .iter()
                    .filter(|h| (h.center - expected).norm() < 1e-6);
                assert_eq!(found.count(), 1, "hole {other}: {holes:#?}");
            }
            let names: HashSet<_> = holes
                .others
                .iter()
                .chain([&holes.own])
                .map(|h| h.key.clone())
                .collect();
            assert_eq!(names.len(), 8);
        }
    }
}

#[test]
fn holes_of_a_pattern_step_are_alike() {
    assert_finds_the_others(&built(&by_pattern(8)));
}

#[test]
fn holes_at_the_centers_of_one_hole_step_are_alike() {
    assert_finds_the_others(&built(&by_centers()));
}

#[test]
fn holes_cut_from_circles_of_one_sketch_are_alike() {
    assert_finds_the_others(&built(&by_circles()));
}

#[test]
fn holes_of_an_imported_body_are_alike() {
    assert_finds_the_others(&imported(&by_centers()));
}

#[test]
fn a_pattern_keeps_the_names_of_the_holes_it_still_makes() {
    let walls = |count| {
        let model = built(&by_pattern(count));
        let snap = snaps(&model, spot(0))[0].clone();
        let holes = like(&model, &snap).expect("the snap lies in a hole");
        holes.others.into_iter().map(|h| h.key).collect::<Vec<_>>()
    };
    let (six, eight, twelve) = (walls(6), walls(8), walls(12));
    assert_eq!((six.len(), eight.len(), twelve.len()), (5, 7, 11));
    assert_eq!(eight[..5], six);
    assert_eq!(twelve[..7], eight);
}

#[test]
fn holes_of_other_sizes_steps_and_sides_are_not_alike() {
    let mut pd = plate();
    drill(&mut pd, HOLE, &[spot(0), spot(1)], SIMPLE);
    // The same size by another step.
    drill(&mut pd, 5, &[spot(2)], SIMPLE);
    // Another size.
    let wide = HoleKind::Simple { diameter: 8.0 };
    drill(&mut pd, 6, &[(0.0, 0.0)], wide);
    let model = built(&pd);
    for snap in snaps(&model, spot(0)) {
        let holes = like(&model, &snap).expect("the snap lies in a hole");
        assert_eq!(holes.others.len(), 1, "{holes:#?}");
        let (x, y) = spot(1);
        let center = holes.others[0].center;
        assert!((center.x - x).hypot(center.y - y) < 1e-6);
    }
}

#[test]
fn circles_of_two_sizes_in_one_sketch_are_not_alike() {
    let mut pd = plate();
    let mut sketch = circles(&[spot(0), spot(1), spot(2)], RADIUS);
    let small = sketch
        .entities
        .iter_mut()
        .find(|(id, _)| *id == Uuid::from_u128(8001))
        .map(|(_, entity)| entity)
        .expect("the sketch holds three circles");
    if let SketchEntity::Circle { radius, .. } = small {
        *radius = 1.5;
    }
    add(&mut pd, HOLE, ModelingOperation::Sketch(sketch));
    let through = ExtrudeExtent::ThroughAll;
    add(
        &mut pd,
        PATTERN,
        extrude(HOLE, ExtrudeMode::Subtract, through),
    );
    let model = built(&pd);
    let snap = snaps(&model, spot(0))[0].clone();
    let holes = like(&model, &snap).expect("the snap lies in a hole");
    assert_eq!(holes.others.len(), 1, "{holes:#?}");
}

#[test]
fn a_counterbore_is_found_from_each_of_its_circles() {
    let mut pd = plate();
    let centers: Vec<_> = (0..8).map(spot).collect();
    let kind = HoleKind::Counterbore {
        diameter: 2.0 * RADIUS,
        bore_diameter: 8.0,
        bore_depth: 2.0,
    };
    drill(&mut pd, HOLE, &centers, kind);
    let model = built(&pd);
    let (x, y) = spot(0);
    let circles: Vec<Shape> = model
        .shape
        .edges()
        .filter(|e| {
            e.circle_axis().is_some_and(|a| {
                let p = a.location();
                (p.x() - x).hypot(p.y() - y) < 1e-6
            })
        })
        .map(|e| Shape::from_edge(&e))
        .collect();
    assert_eq!(circles.len(), 4, "two circles of each wall");
    for circle in circles {
        let snap = SnapGeometry::CircleCenter(reference(&model, &circle));
        let holes = like(&model, &snap).expect("the snap lies in a hole");
        assert_eq!(holes.others.len(), 7, "{holes:#?}");
        let z = holes.own.center.z;
        assert!(holes.others.iter().all(|h| (h.center.z - z).abs() < 1e-6));
    }
    // The floor the head of a screw sits on.
    let floor = model
        .shape
        .faces()
        .find(|f| {
            let at = f.outer_centroid();
            f.has_holes() && at.is_some_and(|p| (p.x() - x).hypot(p.y() - y) < 1e-6)
        })
        .expect("the counterbore has a floor");
    let snap = SnapGeometry::FaceCenter(reference(&model, &Shape::from_face(&floor)));
    let holes = like(&model, &snap).expect("the floor lies in a hole");
    assert_eq!(holes.others.len(), 7);
}

/// The circles around the hole at `at`, from the bottom up.
fn circles_at(model: &BuiltModel, at: (f64, f64)) -> Vec<Shape> {
    let height = |edge: &Edge| {
        let center = edge.circle_axis()?.location();
        let lies = (center.x() - at.0).hypot(center.y() - at.1) < 1e-6;
        lies.then(|| center.z())
    };
    let mut circles: Vec<(f64, Edge)> = (model.shape.edges())
        .filter_map(|edge| Some((height(&edge)?, edge)))
        .collect();
    circles.sort_by(|a, b| a.0.total_cmp(&b.0));
    circles.iter().map(|(_, e)| Shape::from_edge(e)).collect()
}

/// What is left out, hidden or joined in a hole is saved by its key.
#[test]
fn every_circle_of_a_hole_gives_it_one_key() {
    let counterbore = HoleKind::Counterbore {
        diameter: 2.0 * RADIUS,
        bore_diameter: 8.0,
        bore_depth: 2.0,
    };
    let countersink = HoleKind::Countersink {
        diameter: 2.0 * RADIUS,
        sink_diameter: 8.0,
        angle: TAU / 4.0,
    };
    let drilled = Drill {
        tip: HoleTip::Flat,
        flipped: true,
        oriented: true,
        both_ways: false,
    };
    for kind in [counterbore, countersink] {
        // Holes saved before `Drill` name fewer of their walls.
        for drill in [Some(drilled), None] {
            let mut pd = plate();
            let centers: Vec<_> = (0..8).map(spot).collect();
            drill_with(&mut pd, HOLE, &centers, kind, drill);
            let model = built(&pd);
            let keys_at = |at| -> HashSet<HoleKey> {
                let circles = circles_at(&model, at);
                assert!(circles.len() > 2);
                let keys = circles.iter().map(|circle| {
                    let snap = SnapGeometry::CircleCenter(reference(&model, circle));
                    let key = model.hole_at(&snap, FaceNormal::Outward);
                    key.expect("the snap lies in a hole").clone()
                });
                keys.collect()
            };
            let keys: Vec<_> = centers.iter().map(|at| keys_at(*at)).collect();
            assert!(keys.iter().all(|keys| keys.len() == 1), "{keys:#?}");
            assert_eq!(keys.iter().flatten().collect::<HashSet<_>>().len(), 8);
        }
    }
}

/// Walls named after two drilled ones, which share the first or the second with another hole.
#[test]
fn names_of_two_drilled_walls_tell_the_holes_apart() {
    let mut model = built(&by_centers());
    let points: Vec<Uuid> = (0..6).map(|i| Uuid::from_u128(900 + i)).collect();
    let step = Uuid::from_u128(HOLE);
    model.holes.points.insert(step, points.clone());
    let name = |tag, parents| TopoName {
        step,
        kind: SubshapeKind::Face,
        tag,
        parents,
    };
    let drilled = |center, section| name(NameTag::HoleWall { center, section }, Vec::new());
    // The last center has no point.
    let pairs = [
        (1, 2),
        (1, 3),
        (2, 3),
        (2, 1),
        (3, 3),
        (4, 7),
        (7, 4),
        (7, 5),
    ];
    let face = |i| Shape::from_face(&wall_at(&model, spot(i)));
    let faces: Vec<Shape> = (0..8).map(face).collect();
    let mut names = NameRegistry::default();
    for ((a, b), face) in pairs.into_iter().zip(&faces) {
        let parents = vec![drilled(a, 1), drilled(b, 0)];
        let between = name(NameTag::FaceAmong { index: 0 }, parents);
        names.insert(between, face.clone());
    }
    model.names = names.into();
    let keys: Vec<HoleKey> = faces
        .iter()
        .map(|face| {
            let snap = SnapGeometry::CylinderAxis(reference(&model, face));
            let key = model.hole_at(&snap, FaceNormal::Outward);
            key.expect("the snap lies in a hole").clone()
        })
        .collect();
    assert_eq!(keys.iter().collect::<HashSet<_>>().len(), 8, "{keys:#?}");
    let stripped: Vec<(Option<Uuid>, [u32; 2])> = keys
        .iter()
        .map(|key| {
            let center = |i: usize| match key.wall.parents[i].tag {
                NameTag::HoleWall { center, section: 0 } => center,
                ref tag => panic!("{tag:?} keeps its section"),
            };
            (key.point, [center(0), center(1)])
        })
        .collect();
    let at = |i: usize| Some(points[i]);
    assert_eq!(
        stripped,
        [
            (at(1), [0, 2]),
            (at(1), [0, 3]),
            (at(2), [0, 3]),
            (at(2), [0, 1]),
            (at(3), [0, 0]),
            (at(4), [0, 7]),
            (at(4), [7, 0]),
            (at(5), [7, 0]),
        ]
    );
}

#[test]
fn a_snap_beside_every_hole_leads_to_none() {
    let model = built(&by_centers());
    let top = model
        .shape
        .faces()
        .find(|f| {
            f.surface().as_plane().is_some()
                && f.outer_centroid()
                    .is_some_and(|p| (p.z() - THICK).abs() < 1e-6)
        })
        .expect("the plate has a top");
    let snap = SnapGeometry::FaceCenter(reference(&model, &Shape::from_face(&top)));
    assert_eq!(like(&model, &snap), Err(HoleError::NotInHole));
}

#[test]
fn a_pin_is_no_hole() {
    let mut pd = PersistentData::default();
    let sketch = circles(&[spot(0), spot(1)], RADIUS);
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    let up = ExtrudeExtent::Blind { depth: THICK };
    add(&mut pd, 2, extrude(1, ExtrudeMode::Add, up));
    let model = built(&pd);
    for snap in snaps(&model, spot(0)) {
        assert_eq!(like(&model, &snap), Err(HoleError::NotInHole));
    }
}

/// Asserts that from each end and the axis of the wall between `heights` of one of four holes the
/// other three are found, each once and between the same heights.
fn assert_finds_the_same_pieces(model: &BuiltModel, heights: [f64; 2]) {
    let (x, y) = spot(2);
    let middle = f64::midpoint(heights[0], heights[1]);
    let wall = |face: &Face| {
        face.cylinder_radius()
            .is_some_and(|r| (r - RADIUS).abs() < 1e-6)
            && face.revolution_axis().is_some_and(|axis| {
                let at = axis.location();
                (Point3::new(at.x(), at.y(), at.z()) - Point3::new(x, y, middle)).norm() < 1e-6
            })
    };
    let wall = model.shape.faces().find(wall).expect("the hole goes there");
    let axis = SnapGeometry::CylinderAxis(reference(model, &Shape::from_face(&wall)));
    let ends = heights.map(|z| SnapGeometry::CircleCenter(reference(model, &rim(&wall, z))));
    for (snap, z) in ends.iter().zip(heights).chain([(&axis, middle)]) {
        let holes = like(model, snap).expect("the snap lies in a hole");
        assert_eq!(holes.others.len(), 3, "at {z}: {holes:#?}");
        for other in [0, 4, 6] {
            let (x, y) = spot(other);
            let expected = Point3::new(x, y, z);
            let found = holes.others.iter();
            let found = found.filter(|h| (h.center - expected).norm() < 1e-6);
            assert_eq!(found.count(), 1, "hole {other} at {z}: {holes:#?}");
        }
    }
}

/// The pieces of holes through two flanges have one name or, imported, one each.
#[test]
fn holes_through_two_walls_count_once() {
    let centers = [0, 2, 4, 6].map(spot);
    for slot_first in [true, false] {
        for part in [
            bracket(|pd| drill(pd, HOLE, &centers, SIMPLE), slot_first),
            bracket(|pd| cut_circles(pd, &centers), slot_first),
        ] {
            for model in [built(&part), imported(&part)] {
                assert_finds_the_same_pieces(&model, [40.0, BRACKET]);
                assert_finds_the_same_pieces(&model, [0.0, THICK]);
            }
        }
    }
}

/// A build in another thread or a web worker searches the holes, and they come along.
#[test]
fn found_holes_are_sent_with_the_model() {
    let model = Arc::new(built(&by_centers()));
    let snap = snaps(&model, spot(3))[1].clone();
    for searched in [false, true] {
        if searched {
            model.find_holes(FaceNormal::Outward);
        }
        let mut writer = Writer::new();
        let index = writer.model(&model);
        let bytes = writer.message(&index).expect("the model is written");
        let (reader, index): (Reader, ModelIndex) = Reader::read(&bytes).expect("it reads back");
        let read = reader.model(index).expect("the message holds it");
        assert_eq!(like(read, &snap), like(&model, &snap));
    }
}

/// A corner of a pocket is no hole, though its wall bends around air.
#[test]
fn rounded_corners_of_a_pocket_are_no_holes() {
    let mut pd = plate();
    let pocket = rect_sketch(
        SketchPlane::World(Plane::XY),
        SLOT,
        (-15.0, -15.0),
        (15.0, 15.0),
    );
    add(&mut pd, SLOT, ModelingOperation::Sketch(pocket));
    let through = ExtrudeExtent::ThroughAll;
    add(
        &mut pd,
        SLOT + 1,
        extrude(SLOT, ExtrudeMode::Subtract, through),
    );
    let model = built(&pd);
    let corners = model.shape.edges().filter(|edge| {
        edge.endpoints().is_some_and(|(a, b)| {
            let (a, b) = (a.point(), b.point());
            (a.x().abs() - 15.0).abs() < 1e-6 && (a.x() - b.x()).hypot(a.y() - b.y()) < 1e-6
        })
    });
    let corners = corners.map(|edge| reference(&model, &Shape::from_edge(&edge)));
    let fillet = Fillet {
        radius: RADIUS,
        target: FilletTarget::Edges(corners.collect()),
        more_sets: vec![],
        end: None,
    };
    add(&mut pd, SLOT + 2, ModelingOperation::Fillet(fillet));
    let model = built(&pd);
    let wall = wall_at(&model, (12.5, 12.5));
    let axis = SnapGeometry::CylinderAxis(reference(&model, &Shape::from_face(&wall)));
    assert_eq!(like(&model, &axis), Err(HoleError::NotInHole));
}

/// What sits in a chamfered hole lies as high as in the others.
#[test]
fn a_chamfered_hole_keeps_the_height_of_the_others() {
    let mut pd = plate();
    drill(&mut pd, HOLE, &(0..8).map(spot).collect::<Vec<_>>(), SIMPLE);
    let model = built(&pd);
    let edge = reference(&model, &rim(&wall_at(&model, spot(3)), THICK));
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Chamfer(Chamfer {
            distance: 0.5,
            target: ChamferTarget::Edges(vec![edge]),
            uneven: None,
        }),
    );
    let model = built(&pd);
    let ends = snaps(&model, spot(0));
    for (snap, z) in ends.iter().zip([THICK, THICK, THICK / 2.0]) {
        let holes = like(&model, snap).expect("the snap lies in a hole");
        assert_eq!(holes.others.len(), 7, "{holes:#?}");
        let level = holes.others.iter().all(|h| (h.center.z - z).abs() < 1e-6);
        assert!(level, "{holes:#?}");
    }
}
