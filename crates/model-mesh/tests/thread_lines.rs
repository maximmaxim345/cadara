//! The lines a threaded hole draws on its wall and around its openings.

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::build::{SourceError, Sources};
use model_mesh::rich_mesh::{rich_mesh, RichMesh};
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Drill, Hole, HoleTip};
use modeling_module::operation::hole_size::{HoleFit, HoleSize};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, Create, ModelingTransaction, PersistentData, Step,
};
use modeling_module::placement::Placement;
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use modeling_module::ModelingModule;
use module::DataSection;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project};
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
        Reader::read(&writer.message(&index).unwrap()).unwrap();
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

/// Gives the model of each data it lists.
struct Table(Vec<(DataId, Arc<BuiltModel>)>);

impl Sources for Table {
    fn built(
        &self,
        data: DataId,
        _overrides: &ParameterOverrides,
    ) -> Result<Arc<BuiltModel>, SourceError> {
        let found = self.0.iter().find(|(listed, _)| *listed == data);
        found
            .map(|(_, built)| Arc::clone(built))
            .ok_or(SourceError::Missing)
    }
}

/// An assembly placing `source` at each of `translations`.
fn placing(source: &Arc<BuiltModel>, translations: &[[f64; 3]]) -> Arc<BuiltModel> {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let view = Project::new().create_view(&reg).unwrap();
    let data = view.create_data::<ModelingModule>(&mut ChangeBuilder::from(&view));
    let mut assembly = Assembly::default();
    for (id, translation) in (1..).zip(translations) {
        assembly.apply(AssemblyTransaction::AddInstance(Instance {
            id: Uuid::from_u128(id),
            source: data,
            target: InstanceTarget::Whole,
            name: String::new(),
            number: 1,
            placement: Placement {
                translation: *translation,
                rotation_deg: [0.0; 3],
            },
            grounded: true,
            expressions: Default::default(),
            overrides: Default::default(),
            origin: None,
        }));
    }
    let sources = Table(vec![(data, Arc::clone(source))]);
    Arc::clone(&assembly.build(None, &sources).model)
}

#[test]
fn a_nested_assembly_draws_the_lines_of_its_threaded_holes() {
    let plate = Arc::new(plate(m5(true), middle()).build());
    let lines = meshed(&plate).thread_lines.len();
    assert!(lines > 0);
    let inner = placing(&plate, &[[0.0; 3], [0.0, 50.0, 0.0]]);

    let nested = meshed(&placing(&inner, &[[100.0, 0.0, 0.0]]));

    let flat = meshed(&placing(&plate, &[[100.0, 0.0, 0.0], [100.0, 50.0, 0.0]]));
    assert_eq!(nested.thread_lines.len(), 2 * lines);
    assert_eq!(nested.thread_lines, flat.thread_lines);
}
