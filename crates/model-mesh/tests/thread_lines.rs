//! What a thread leaves in the mesh: the lines a marked hole draws and the faces and edges a click takes together.

use model_mesh::rich_mesh::{rich_mesh, PickableFace, RichMesh};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Drill, Hole, HoleKind, HoleTip};
use modeling_module::operation::hole_size::{HoleFit, HoleSize};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::thread_step::{ThreadKind, ThreadLength, ThreadSize, ThreadStep};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, Create, ModelingTransaction, PersistentData, Step,
};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;
use occara::shape::{Face, Shape};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

const HOLE: u128 = 3;
/// The thickness of the plate, ten turns of an M5 thread.
const THICKNESS: f64 = 8.0;

fn add(pd: &mut PersistentData, step: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(step),
        before: None,
        name: format!("Step {step}"),
        operation,
        part_number: None,
        folder: None,
    }));
}

/// A 40 x 20 x 8 mm plate on XY with `hole` drilled up through it at `center`.
fn plate(hole: Hole, center: Point2D) -> PersistentData {
    let mut pd = blank();
    add(&mut pd, HOLE, through(hole, center));
    pd
}

/// `hole` drilled up through all at `center`.
fn through(hole: Hole, center: Point2D) -> ModelingOperation {
    ModelingOperation::Hole(Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: vec![center],
        extent: ExtrudeExtent::ThroughAll,
        drill: Some(Drill {
            tip: HoleTip::Flat,
            flipped: true,
            oriented: true,
        }),
        ..hole
    })
}

/// The plate without a hole.
fn blank() -> PersistentData {
    let mut pd = PersistentData::default();
    let ground = SketchPlane::World(Plane::XY);
    let outline = rectangle(ground, (0.0, 0.0), (40.0, 20.0));
    extrude(&mut pd, 2, outline, THICKNESS, ExtrudeMode::Add);
    pd
}

fn rectangle(plane: SketchPlane, min: (f64, f64), max: (f64, f64)) -> Sketch {
    let id = |i: usize| Uuid::from_u128(100 + i as u128);
    let corners = [min, (max.0, min.1), max, (min.0, max.1)];
    Sketch {
        plane,
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    id(i),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4)
            .map(|i| {
                (
                    Uuid::from_u128(200 + i as u128),
                    SketchEntity::Line {
                        start: id(i),
                        end: id((i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

/// Extrudes `sketch` as `step`, the sketch being the step before it.
fn extrude(pd: &mut PersistentData, step: u128, sketch: Sketch, depth: f64, mode: ExtrudeMode) {
    add(pd, step - 1, ModelingOperation::Sketch(sketch));
    add(
        pd,
        step,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(step - 1),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(mode),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
}

fn m5(threaded: bool) -> Hole {
    let mut hole = Hole::default();
    hole.pick_size(Some(HoleSize::metric("M5", HoleFit::TapDrill)));
    hole.set_threaded(threaded);
    hole
}

fn middle() -> Point2D {
    Point2D::new(10.0, 10.0)
}

fn meshed(built: &BuiltModel) -> RichMesh {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    rich_mesh(built)
}

/// How far `p` lies from the axis of a hole at `center`.
fn from_axis(p: &glam::Vec3, center: &Point2D) -> f64 {
    (f64::from(p.x) - center.x).hypot(f64::from(p.y) - center.y)
}

/// The lines on the wall of the hole at `center`, 4.2 mm wide.
fn helix<'a>(mesh: &'a RichMesh, center: &Point2D) -> Vec<&'a Vec<glam::Vec3>> {
    mesh.thread_lines
        .iter()
        .filter(|line| line.iter().all(|p| from_axis(p, center) < 2.1 + 1e-3))
        .collect()
}

/// The lines around the openings of the hole at `center`, 5 mm wide.
fn arcs<'a>(mesh: &'a RichMesh, center: &Point2D) -> Vec<&'a Vec<glam::Vec3>> {
    mesh.thread_lines
        .iter()
        .filter(|line| {
            line.iter()
                .all(|p| (from_axis(p, center) - 2.5).abs() < 1e-3)
        })
        .collect()
}

/// How long `lines` are around the z axis through `center`, in turns, counterclockwise as they rise.
fn turns(lines: &[&Vec<glam::Vec3>], center: &Point2D) -> f64 {
    lines
        .iter()
        .flat_map(|line| line.windows(2))
        .map(|ends| {
            let (low, high) = if ends[0].z <= ends[1].z {
                (ends[0], ends[1])
            } else {
                (ends[1], ends[0])
            };
            let angle =
                |p: glam::Vec3| (f64::from(p.y) - center.y).atan2(f64::from(p.x) - center.x);
            let turn = (angle(high) - angle(low)) / std::f64::consts::TAU;
            turn - turn.round()
        })
        .sum()
}

#[test]
fn a_thread_winds_right_handed_once_per_pitch_along_the_wall() {
    let mesh = meshed(&plate(m5(true), middle()).build());
    let turns = turns(&helix(&mesh, &middle()), &middle());
    assert!((turns - THICKNESS / 0.8).abs() < 1e-2, "{turns} turns");
}

#[test]
fn a_thread_shows_three_quarters_of_a_circle_around_both_openings() {
    let mesh = meshed(&plate(m5(true), middle()).build());
    let arcs = arcs(&mesh, &middle());
    let heights: Vec<f32> = arcs.iter().map(|arc| arc[0].z).collect();
    assert_eq!(heights.len(), 2, "{heights:?}");
    assert!(heights.contains(&0.0) && heights.contains(&(THICKNESS as f32)));
    for arc in arcs {
        let length: f32 = arc.windows(2).map(|p| p[0].distance(p[1])).sum();
        assert!((length - 2.5 * 1.5 * std::f32::consts::PI).abs() < 0.01);
    }
}

#[test]
fn a_hole_without_a_thread_draws_no_lines_of_one() {
    let mesh = meshed(&plate(m5(false), middle()).build());
    assert!(mesh.thread_lines.is_empty());
}

/// The plate with a real M5 thread in its marked hole, step 4.
fn cut_thread() -> PersistentData {
    let mut pd = plate(m5(true), middle());
    thread_lowest_wall(&mut pd, 4);
    pd
}

/// Cuts an M5 thread into the lowest piece of the hole's wall.
fn thread_lowest_wall(pd: &mut PersistentData, step: u128) {
    let mut thread = ThreadStep {
        // This little play keeps the wall as wide as it was drilled.
        play: 0.0,
        ..ThreadStep::default()
    };
    thread.pick_size(Some(ThreadSize::metric("M5")));
    put_on_lowest_wall(pd, step, thread);
}

/// Puts `thread` on the lowest piece of the hole's wall.
fn put_on_lowest_wall(pd: &mut PersistentData, step: u128, thread: ThreadStep) {
    let built = pd.build();
    let walls = built
        .shape
        .faces()
        .filter(|f| f.cylinder_radius().is_some());
    let height = |face: &Face| face.cylinder_span().map_or(0.0, |s| s.start[2] + s.end[2]);
    let wall = walls.min_by(|a, b| height(a).total_cmp(&height(b)));
    let wall = Shape::from_face(&wall.expect("the hole has a wall"));
    let wall = built.names.reference(&wall, &built.shape);
    let thread = ThreadStep {
        faces: vec![wall.expect("the wall has a name")],
        ..thread
    };
    add(pd, step, ModelingOperation::Thread(thread));
}

#[test]
fn a_thread_on_one_piece_of_a_wall_leaves_the_snap_of_the_other() {
    let mut pd = plate(m5(true), middle());
    // A hollow around the middle of the hole parts its wall in two.
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: 3.5,
    };
    let hollow = rectangle(plane, (5.0, 5.0), (15.0, 15.0));
    extrude(&mut pd, 6, hollow, 0.5, ExtrudeMode::Subtract);
    thread_lowest_wall(&mut pd, 7);
    let mesh = meshed(&pd.build());
    let walls = mesh.faces.iter().filter(|face| face.cylinder.is_some());
    let heights: Vec<f32> = walls
        .filter_map(|face| face.snap)
        .map(|snap| snap.at.z)
        .collect();
    let upper = heights.iter().filter(|z| (**z - 6.0).abs() < 1e-4).count();
    assert_eq!(upper, 1, "{heights:?}");
    assert!(heights.len() > 2 && heights.iter().all(|z| *z < 3.5 || (*z - 6.0).abs() < 1e-4));
}

#[test]
fn a_wall_with_a_real_thread_draws_no_lines_of_one() {
    assert!(meshed(&cut_thread().build()).thread_lines.is_empty());
}

#[test]
fn a_real_thread_draws_no_line_between_its_turns_nor_do_its_copies() {
    let mut pd = cut_thread();
    let drawn = |pd: &PersistentData| {
        let built = pd.build();
        let mesh = meshed(&built);
        assert!(mesh.thread_lines.is_empty(), "the copy draws the mark");
        // The plate has 12 edges of its own.
        let drawn = mesh.edges.len() + mesh.unnamed_edges.len() - 12;
        (drawn, built.shape.edges().count() - 12)
    };
    let (one, edges) = drawn(&pd);
    // Each of the ten turns meets the next in some edges.
    assert!(one + 20 < edges, "{one} of {edges} edges");
    let sources = [HOLE, 4].map(Uuid::from_u128).to_vec();
    let row = Pattern::Linear {
        source: PatternSource::Features(sources),
        direction: Axis::world(WorldAxis::X),
        count: 2,
        spacing: 15.0,
    };
    add(&mut pd, 5, ModelingOperation::Pattern(row));
    let (two, _) = drawn(&pd);
    assert_eq!(two, 2 * one);
}

/// The faces of each thread by the one standing for it, which is among them.
fn threads(mesh: &RichMesh) -> BTreeMap<usize, Vec<usize>> {
    let mut threads: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (index, face) in mesh.faces.iter().enumerate() {
        if let Some(of) = face.thread {
            threads.entry(of.stands).or_default().push(index);
        }
    }
    threads
}

#[test]
fn the_faces_and_edges_of_a_thread_belong_to_one_strip_of_its_wall() {
    let mesh = meshed(&cut_thread().build());
    let threads = threads(&mesh);
    assert_eq!(threads.len(), 1);
    let (strip, members) = threads.first_key_value().unwrap();
    assert!(mesh.faces[*strip].cylinder.is_some() && members.contains(strip));
    let made = |face: &PickableFace| face.name.step == Uuid::from_u128(4);
    assert!(mesh.faces.iter().all(|f| !made(f) || f.thread.is_some()));
    // Only the six sides of the plate are left.
    assert_eq!(mesh.faces.len() - members.len(), 6);
    let inside = |p: &glam::Vec3| p.z > 0.01 && p.z < 7.99 && from_axis(p, &middle()) < 3.0;
    for edge in &mesh.edges {
        let own = edge.polyline.iter().any(inside);
        let stands = edge.thread.map(|of| of.stands);
        assert_eq!(stands, own.then_some(*strip), "{:?}", edge.name);
    }
}

#[test]
fn each_copy_of_a_thread_has_its_own_strip() {
    let mut pd = cut_thread();
    let row = Pattern::Linear {
        source: PatternSource::Features([HOLE, 4].map(Uuid::from_u128).to_vec()),
        direction: Axis::world(WorldAxis::X),
        count: 2,
        spacing: 15.0,
    };
    add(&mut pd, 5, ModelingOperation::Pattern(row));
    let mesh = meshed(&pd.build());
    let threads: Vec<Vec<usize>> = threads(&mesh).into_values().collect();
    assert_eq!(threads.len(), 2);
    assert_eq!(threads[0].len(), threads[1].len());
}

#[test]
fn a_shorter_thread_leaves_the_rest_of_its_wall_alone() {
    let mut pd = plate(m5(true), middle());
    let mut thread = ThreadStep {
        length: ThreadLength::Distance { length: 4.0 },
        ..ThreadStep::default()
    };
    thread.pick_size(Some(ThreadSize::metric("M5")));
    put_on_lowest_wall(&mut pd, 4, thread);
    let mesh = meshed(&pd.build());
    let walls = mesh.faces.iter().filter(|face| face.cylinder.is_some());
    let bare =
        walls.filter(|face| face.thread.is_none() && face.name.step == Uuid::from_u128(HOLE));
    assert_eq!(bare.count(), 1);
    assert_eq!(threads(&mesh).len(), 1);
}

#[test]
fn the_ridge_of_a_jar_lid_belongs_to_its_wall() {
    let mut pd = blank();
    let wide = Hole {
        kind: HoleKind::Simple { diameter: 16.0 },
        ..Hole::default()
    };
    add(&mut pd, HOLE, through(wide, middle()));
    let lid = ThreadStep {
        kind: ThreadKind::JarLid,
        pitch: 3.0,
        ..ThreadStep::default()
    };
    put_on_lowest_wall(&mut pd, 4, lid);
    let mesh = meshed(&pd.build());
    assert_eq!(threads(&mesh).len(), 1);
    let ridge = |face: &&PickableFace| face.name.step == Uuid::from_u128(4);
    assert!(mesh.faces.iter().filter(ridge).count() > 2);
    assert!(mesh.faces.iter().filter(ridge).all(|f| f.thread.is_some()));
}

#[test]
fn a_marked_wall_is_no_thread_of_its_own() {
    assert!(threads(&meshed(&plate(m5(true), middle()).build())).is_empty());
}

#[test]
fn the_lines_of_a_thread_count_as_no_missing_name() {
    let mesh = meshed(&plate(m5(true), middle()).build());
    assert_eq!(mesh.unnamed, 0);
}

#[test]
fn a_thread_near_an_edge_draws_nothing_beside_the_part() {
    let center = Point2D::new(10.0, 2.3);
    let mesh = meshed(&plate(m5(true), center).build());
    assert!(!arcs(&mesh, &center).is_empty());
    for p in mesh.thread_lines.iter().flatten() {
        assert!(p.y > -0.01, "{p} lies beside the part");
    }
}

#[test]
fn the_copies_of_a_pattern_show_the_thread_too() {
    let mut pd = plate(m5(true), middle());
    add(
        &mut pd,
        4,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            direction: Axis::world(WorldAxis::X),
            count: 2,
            spacing: 15.0,
        }),
    );
    let mesh = meshed(&pd.build());
    let copy = Point2D::new(25.0, 10.0);
    let turns = turns(&helix(&mesh, &copy), &copy);
    assert!((turns - THICKNESS / 0.8).abs() < 1e-2, "{turns} turns");
}

#[test]
fn a_thread_leaves_the_shape_as_it_is() {
    let volume = |threaded| plate(m5(threaded), middle()).build().shape.volume();
    assert_eq!(volume(true).to_bits(), volume(false).to_bits());
}

#[test]
fn a_model_sent_to_the_app_keeps_its_thread() {
    let model = Arc::new(plate(m5(true), middle()).build());
    let mut writer = Writer::new();
    let index = writer.model(&model);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.finish(&index).unwrap()).unwrap();
    let read = reader.model(index).unwrap();
    assert_eq!(
        meshed(read).thread_lines.len(),
        meshed(&model).thread_lines.len()
    );
}

#[test]
fn the_preview_of_a_threaded_hole_shows_its_helix() {
    let previewed = |threaded| {
        let session = SessionData {
            draft: Some(Draft {
                item: Step {
                    id: Uuid::from_u128(HOLE),
                    name: String::new(),
                    operation: through(m5(threaded), middle()),
                    part_number: None,
                    expressions: vec![],
                    suppressed: false,
                    piece_marks: vec![],
                },
                origin: DraftOrigin::New(None),
                preview: true,
                history: vec![],
                redo: vec![],
            }),
            ..SessionData::default()
        };
        let mesh = meshed(&blank().build_session(&session));
        mesh.preview.expect("the hole previews").removed.edges.len()
    };
    // A helix crosses the wall's triangles at least once around in each of its ten turns.
    assert!(previewed(true) > previewed(false) + 100);
}
