//! The lines a threaded hole draws on its wall and around its openings.

use model_mesh::rich_mesh::{rich_mesh, RichMesh};
use modeling_module::body::BodyId;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Drill, Hole, HoleTip};
use modeling_module::operation::hole_size::{HoleFit, HoleSize};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::scale::{Scale, ScaleCenter};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::split::{Split, SplitTool};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, Create, ModelingTransaction, PersistentData, Step,
};
use modeling_module::placement::Placement;
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;
use occara::shape::Shape;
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
        joins_touching: true,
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
    let id = |i: usize| Uuid::from_u128(100 + i as u128);
    let corners = [(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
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
    };
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: THICKNESS },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
    pd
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
    lines_between(mesh, center, 0.0, 2.1)
}

/// The lines around the openings of the hole at `center`, 5 mm wide.
fn arcs<'a>(mesh: &'a RichMesh, center: &Point2D) -> Vec<&'a Vec<glam::Vec3>> {
    lines_between(mesh, center, 2.5, 2.5)
}

/// The lines from `near` to `far` off the axis of the hole at `center`.
fn lines_between<'a>(
    mesh: &'a RichMesh,
    center: &Point2D,
    near: f64,
    far: f64,
) -> Vec<&'a Vec<glam::Vec3>> {
    let holds = |p: &glam::Vec3| (near - 1e-3..far + 1e-3).contains(&from_axis(p, center));
    let lines = mesh.thread_lines.iter();
    lines.filter(|line| line.iter().all(holds)).collect()
}

/// `mesh` shows the thread of an M5 hole through the plate at `center`, drawn `size` times as large.
#[track_caller]
fn assert_thread(mesh: &RichMesh, center: (f64, f64), size: f64) {
    let center = Point2D::new(center.0, center.1);
    let turns = turns(&lines_between(mesh, &center, 0.0, 2.1 * size), &center);
    assert!((turns - THICKNESS / 0.8).abs() < 1e-2, "{turns} turns");
    let around: f32 = lines_between(mesh, &center, 2.5 * size, 2.5 * size)
        .iter()
        .flat_map(|line| line.windows(2))
        .map(|ends| ends[0].distance(ends[1]))
        .sum();
    let around = f64::from(around) / size;
    let drawn = 2.0 * 2.5 * 1.5 * std::f64::consts::PI;
    assert!(
        (around - drawn).abs() < 0.05,
        "{around} mm around, not {drawn}"
    );
}

/// Adds a Scale of every body to `size` times its size about the origin.
fn scale(pd: &mut PersistentData, step: u128, size: f64) {
    let bodies = pd.build().bodies.iter().map(|b| b.id.clone()).collect();
    scale_bodies(pd, step, bodies, size);
}

fn scale_bodies(pd: &mut PersistentData, step: u128, bodies: Vec<BodyId>, size: f64) {
    let scale = Scale {
        bodies,
        center: ScaleCenter::Origin,
        factor: size,
    };
    add(pd, step, ModelingOperation::Scale(scale));
}

/// The plate beside its copy mirrored at the YZ plane, a body of its own.
fn mirrored_plate() -> PersistentData {
    let mut pd = plate(m5(true), middle());
    let bodies = pd.build().bodies.iter().map(|b| b.id.clone()).collect();
    add(
        &mut pd,
        4,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Bodies {
                bodies,
                new_body: true,
            },
            plane: SketchPlane::World(Plane::YZ),
        }),
    );
    pd
}

/// The plate moved so that the hole stands on the origin.
fn moved_plate() -> PersistentData {
    let mut pd = plate(m5(true), middle());
    let body = pd.build().bodies.first().map(|b| b.id.clone());
    add(
        &mut pd,
        4,
        ModelingOperation::Move(MoveBody {
            body,
            pivot: [0.0; 3],
            placement: Placement {
                translation: [-10.0, -10.0, 0.0],
                rotation_deg: [0.0; 3],
            },
        }),
    );
    pd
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
fn a_scaled_hole_shows_its_thread_as_large_as_its_wall() {
    for size in [2.0, 0.5, 25.4] {
        let mut pd = plate(m5(true), middle());
        scale(&mut pd, 4, size);
        assert_thread(&meshed(&pd.build()), (10.0 * size, 10.0 * size), size);
    }
}

#[test]
fn two_scales_in_a_row_both_count() {
    let mut pd = plate(m5(true), middle());
    scale(&mut pd, 4, 3.0);
    scale(&mut pd, 5, 0.5);
    assert_thread(&meshed(&pd.build()), (15.0, 15.0), 1.5);
}

#[test]
fn a_moved_hole_shows_its_thread() {
    assert_thread(&meshed(&moved_plate().build()), (0.0, 0.0), 1.0);
}

#[test]
fn the_mirrored_copy_of_a_body_shows_the_thread_at_every_size() {
    let mut pd = mirrored_plate();
    let mesh = meshed(&pd.build());
    assert_thread(&mesh, (10.0, 10.0), 1.0);
    assert_thread(&mesh, (-10.0, 10.0), 1.0);
    scale(&mut pd, 5, 2.0);
    let mesh = meshed(&pd.build());
    assert_thread(&mesh, (20.0, 20.0), 2.0);
    assert_thread(&mesh, (-20.0, 20.0), 2.0);
}

#[test]
fn a_scaled_copy_and_its_original_each_show_the_thread_at_their_own_size() {
    let mut pd = mirrored_plate();
    let copy = pd.build().bodies[1].id.clone();
    scale_bodies(&mut pd, 5, vec![copy], 2.0);
    let mesh = meshed(&pd.build());
    assert_thread(&mesh, (10.0, 10.0), 1.0);
    assert_thread(&mesh, (-20.0, 20.0), 2.0);
}

#[test]
fn both_halves_of_a_split_hole_show_the_thread_at_every_size() {
    let mut pd = moved_plate();
    let bodies = pd.build().bodies.iter().map(|b| b.id.clone()).collect();
    add(
        &mut pd,
        5,
        ModelingOperation::Split(Split {
            bodies,
            tool: Some(SplitTool::World(Plane::YZ)),
        }),
    );
    let built = pd.build();
    assert_eq!(built.bodies.len(), 2);
    assert_thread(&meshed(&built), (0.0, 0.0), 1.0);
    scale(&mut pd, 6, 2.0);
    assert_thread(&meshed(&pd.build()), (0.0, 0.0), 2.0);
}

#[test]
fn the_wall_a_shell_leaves_around_a_hole_shows_no_thread_of_its_own() {
    let mut pd = plate(m5(true), middle());
    let built = pd.build();
    let top = built.shape.faces().find(|face| {
        let bounds = Shape::from_face(face).bounding_box();
        bounds.is_some_and(|(low, _)| low[2] > THICKNESS - 0.1)
    });
    let top = Shape::from_face(&top.expect("the plate has a top"));
    let faces = vec![(built.names)
        .reference(&top, &built.shape)
        .expect("the top is named")];
    let shell = Shell {
        faces,
        thickness: -1.0,
    };
    add(&mut pd, 4, ModelingOperation::Shell(shell));
    let mesh = meshed(&pd.build());
    assert!(!helix(&mesh, &middle()).is_empty());
    for p in mesh.thread_lines.iter().flatten() {
        let off = from_axis(p, &middle());
        assert!(off < 2.5 + 1e-3, "a line {off} mm off the axis");
    }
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
                    joins_touching: true,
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
