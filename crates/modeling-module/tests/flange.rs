// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::inputs::ProjectInputs;
use modeling_module::number::Number;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::contour_flange::ContourFlange;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::flange::{Flange, FlangeChange, FlangePosition, Relief};
use modeling_module::operation::import::Import;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{
    BuiltModel, HandleAnchor, ModelingTransaction, PersistentData,
};
use modeling_module::session_data::SessionData;
use modeling_module::step_error::{
    EdgeRefusal, FlangeError, Length, MeetRefusal, PickedEdge, WalkError,
};
use modeling_module::tool::StepTool;
use modeling_module::topo::name::{NameTag, TopoRef};
use module::DataSection;
use occara::shape::{PointState, Shape};
use occara::step::{Content, Product};
use std::f64::consts::{FRAC_PI_2, PI, SQRT_2};
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const PLATE: u128 = 10;
const FLANGE: u128 = 500;
/// The plate's size along X, Y and Z.
const SIZE: [f64; 3] = [100.0, 60.0, 2.0];

fn extrude(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        ..Extrude::default()
    })
}

/// A box from the XY plane up, of steps `base` and `base + 1`.
fn block(
    pd: &mut PersistentData,
    base: u128,
    min: (f64, f64),
    max: (f64, f64),
    depth: f64,
    mode: ExtrudeMode,
) {
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), base * 1000, min, max);
    add(pd, base, ModelingOperation::Sketch(sketch));
    add(pd, base + 1, extrude(base, depth, mode));
}

/// A plate of [`SIZE`] with a corner at the origin.
fn plate() -> PersistentData {
    plate_of(SIZE)
}

fn plate_of([x, y, z]: [f64; 3]) -> PersistentData {
    let mut pd = PersistentData::default();
    block(&mut pd, PLATE, (0.0, 0.0), (x, y), z, ExtrudeMode::Add);
    pd
}

fn edge_at(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let edges: Vec<_> = built
        .shape
        .edges()
        .filter(|e| {
            let c = e.sample(3).expect("the edge has points")[1].clone();
            (c.x() - at[0]).hypot(c.y() - at[1]).hypot(c.z() - at[2]) < 1e-3
        })
        .collect();
    let [edge] = edges.as_slice() else {
        panic!("{} edges at {at:?}", edges.len());
    };
    built
        .names
        .reference(&Shape::from_edge(edge), &built.shape)
        .expect("the edge has a name")
}

/// The middles of the plate's top edges: front, right, back and left.
const TOP: [[f64; 3]; 4] = [
    [50.0, 0.0, 2.0],
    [100.0, 30.0, 2.0],
    [50.0, 60.0, 2.0],
    [0.0, 30.0, 2.0],
];

fn flange(angle: f64) -> Flange {
    Flange {
        angle: angle.to_radians(),
        bend_radius: 3.0,
        length: 20.0,
        ..Flange::default()
    }
}

/// `pd` with `flange` on the edges whose middles are `at`.
fn with_flange(
    mut pd: PersistentData,
    id: u128,
    at: &[[f64; 3]],
    flange: Flange,
) -> PersistentData {
    let built = pd.build();
    let edges = at.iter().map(|at| edge_at(&built, *at)).collect();
    add(
        &mut pd,
        id,
        ModelingOperation::Flange(Flange { edges, ..flange }),
    );
    pd
}

#[track_caller]
fn sound(built: &BuiltModel) {
    assert!(built.errors.is_empty(), "{}", built.errors[0]);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(built.shape.solids().len(), 1);
    assert!(
        built.shape.is_valid() && built.shape.is_closed_solid() && !built.shape.self_intersects()
    );
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-6 * expected.abs().max(1.0),
        "{actual} is not {expected}"
    );
}

/// The area of the section of one flange on the plate.
fn section(flange: &Flange) -> f64 {
    let (t, r) = (SIZE[2], flange.bend_radius);
    let reach = (r + t) * (flange.angle / 2.0).tan().min(1.0);
    flange.angle * (r + t / 2.0) * t + (flange.length - reach) * t
}

fn behind(flange: &Flange) -> f64 {
    match flange.position {
        FlangePosition::Beyond => 0.0,
        FlangePosition::Flush => {
            (flange.bend_radius + SIZE[2]) * (flange.angle / 2.0).tan().min(1.0)
        }
    }
}

const PLATE_VOLUME: f64 = 12_000.0;

const POSITIONS: [FlangePosition; 2] = [FlangePosition::Beyond, FlangePosition::Flush];

#[track_caller]
fn first_error(built: &BuiltModel) -> &WalkError {
    assert_eq!(built.errors.len(), 1, "{:?}", built.errors);
    &built.errors[0].error
}

/// How the flange at the middles `at` of `pd` is refused.
#[track_caller]
fn refusal(pd: PersistentData, at: &[[f64; 3]], flange: Flange) -> FlangeError {
    let without = pd.build().shape.volume();
    let built = with_flange(pd, FLANGE + 1, at, flange).build();
    assert_close(built.shape.volume(), without);
    match first_error(&built) {
        WalkError::Flange(error) => *error,
        other => panic!("{other}"),
    }
}

const fn edge_refused(edge: usize, why: EdgeRefusal) -> FlangeError {
    FlangeError::Edge {
        edge: PickedEdge(Some(edge)),
        why,
    }
}

const fn pair_refused(why: MeetRefusal) -> FlangeError {
    FlangeError::Meet {
        edge: PickedEdge(Some(0)),
        other: PickedEdge(Some(1)),
        why,
    }
}

#[test]
fn a_flange_along_a_whole_edge_has_the_exact_volume_at_every_angle() {
    for position in POSITIONS {
        for angle in [2.0, 45.0, 90.0, 120.0, 170.0] {
            for at in TOP {
                let flange = Flange {
                    position,
                    ..flange(angle)
                };
                let along = if at[0] == 50.0 { 100.0 } else { 60.0 };
                let built = with_flange(plate(), FLANGE, &[at], flange.clone()).build();
                sound(&built);
                assert_close(
                    built.shape.volume(),
                    PLATE_VOLUME + along * (section(&flange) - behind(&flange) * 2.0),
                );
            }
        }
    }
}

#[test]
fn the_length_measures_the_outside_and_a_flush_flange_keeps_the_size_of_the_plate() {
    let outline = |position| {
        let flange = Flange {
            position,
            ..flange(90.0)
        };
        let built = with_flange(plate(), FLANGE, &[TOP[0]], flange).build();
        built.shape.bounding_box().expect("the part has a size")
    };
    let (min, max) = outline(FlangePosition::Beyond);
    assert!((min[1] + 5.0).abs() < 1e-3 && (max[2] - 20.0).abs() < 1e-3);
    let (min, max) = outline(FlangePosition::Flush);
    assert!(min[1].abs() < 1e-3 && (max[2] - 20.0).abs() < 1e-3);
}

#[test]
fn a_bottom_edge_bends_down() {
    let built = with_flange(plate(), FLANGE, &[[50.0, 0.0, 0.0]], flange(90.0)).build();
    sound(&built);
    let (min, max) = built.shape.bounding_box().expect("the part has a size");
    assert!((min[2] + 18.0).abs() < 1e-3 && (max[2] - 2.0).abs() < 1e-3);
}

#[test]
fn a_hole_by_the_rim_stays_open_beside_a_flange_and_is_named_when_a_flush_one_closes_it() {
    let mut pd = plate();
    let (min, max) = ((40.0, 1.0), (43.0, 4.0));
    block(&mut pd, 20, min, max, 2.0, ExtrudeMode::Subtract);
    for (position, hole) in POSITIONS.into_iter().zip([18.0, 0.0]) {
        let flange = Flange {
            position,
            ..flange(90.0)
        };
        let built = with_flange(pd.clone(), FLANGE, &[TOP[0]], flange.clone()).build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert_eq!(built.shape.solids().len(), 1);
        assert_close(
            built.shape.volume(),
            PLATE_VOLUME - hole + 100.0 * (section(&flange) - behind(&flange) * 2.0),
        );
        let closed = built.warnings.iter().any(|w| w.message.contains("a hole"));
        assert_eq!(closed, position == FlangePosition::Flush);
    }
}

#[test]
fn a_flange_set_in_gets_a_relief_at_each_end() {
    for relief in [Relief::Square, Relief::Round, Relief::None] {
        for position in POSITIONS {
            for angle in [45.0, 90.0, 120.0] {
                let flange = Flange {
                    position,
                    relief,
                    inset: [20.0, 30.0],
                    ..flange(angle)
                };
                if relief == Relief::None && position == FlangePosition::Flush {
                    let error = refusal(plate(), &[TOP[0]], flange);
                    assert_eq!(error, FlangeError::FlushWithoutRelief);
                    continue;
                }
                let built = with_flange(plate(), FLANGE, &[TOP[0]], flange.clone()).build();
                sound(&built);
                let tears = built.notes.iter().any(|n| n.message.contains("tears"));
                assert_eq!(tears, relief == Relief::None);
                let cut = match relief {
                    Relief::None => 0.0,
                    Relief::Square => 4.0,
                    Relief::Round => 2.0 + PI / 2.0,
                } + 2.0 * behind(&flange);
                assert_close(
                    built.shape.volume(),
                    PLATE_VOLUME + 50.0 * section(&flange)
                        - 2.0 * (2.0 * cut + 50.0 * behind(&flange)),
                );
            }
        }
    }
}

#[test]
fn an_inset_counts_from_the_end_the_sheet_lies_to_the_left_of() {
    let flange = Flange {
        inset: [20.0, 0.0],
        ..flange(90.0)
    };
    // Seen from above, the front edge runs to +X with the plate to its left.
    let built = with_flange(plate(), FLANGE, &[TOP[0]], flange).build();
    sound(&built);
    let tip = edge_at(&built, [60.0, -5.0, 20.0]);
    assert!(built.names.resolve_single(&tip).is_some());
}

#[test]
fn a_relief_has_its_own_size() {
    let flange = Flange {
        inset: [20.0, 30.0],
        relief_width: 1.0,
        relief_depth: 5.0,
        ..flange(90.0)
    };
    let built = with_flange(plate(), FLANGE, &[TOP[0]], flange.clone()).build();
    sound(&built);
    let volume = PLATE_VOLUME + 50.0 * section(&flange) - 2.0 * 2.0 * 5.0;
    assert_close(built.shape.volume(), volume);
    let shallow = Flange {
        relief: Relief::Round,
        relief_width: 4.0,
        relief_depth: 1.0,
        ..flange
    };
    assert_eq!(
        refusal(plate(), &[TOP[0]], shallow),
        FlangeError::ShallowRelief(Length::mm(2.0))
    );
}

/// The volume of the plate with a flange on every side, by hand.
fn tray(flange: &Flange) -> f64 {
    let (t, r, s) = (SIZE[2], flange.bend_radius, behind(flange));
    let reach = (r + t) * (flange.angle / 2.0).tan().min(1.0);
    let leg = flange.length - reach;
    let (sin, cos) = flange.angle.sin_cos();
    let past = r * sin - flange.gap / SQRT_2;
    let floor = (SIZE[0] - 2.0 * s) * (SIZE[1] - 2.0 * s) * t - 4.0 * t * t * t;
    let sides = [SIZE[0], SIZE[1]].map(|side| {
        let bend_line = side - 2.0 * s;
        let bent = 2.0f64.mul_add(-t.max(-past), bend_line);
        let bend = bent * flange.angle * (r + t / 2.0) * t;
        let flat = (bend_line + 2.0 * past + leg * cos) * leg * t;
        2.0 * (bend + flat)
    });
    floor + sides[0] + sides[1]
}

#[test]
fn flanges_on_all_sides_make_a_tray_with_the_gap_at_its_corners() {
    for position in POSITIONS {
        for angle in [45.0, 90.0, 120.0] {
            for gap in [0.5, 8.0] {
                let flange = Flange {
                    position,
                    gap,
                    ..flange(angle)
                };
                let built = with_flange(plate(), FLANGE, &TOP, flange.clone()).build();
                sound(&built);
                assert_close(built.shape.volume(), tray(&flange));
            }
        }
    }
}

#[test]
fn a_tiny_bend_far_from_the_origin_is_round() {
    for (bend_radius, far) in [(0.1, 1000.0), (0.5, 2000.0)] {
        for turned in [0.3, 0.6435, 1.1, 2.0_f64] {
            let (sin, cos) = turned.sin_cos();
            let at = |(x, y): (f64, f64)| (x * cos - y * sin + far, x * sin + y * cos - far);
            let pd = sheet(&[(0.0, 0.0), (60.0, 0.0), (60.0, 40.0), (0.0, 40.0)].map(at));
            let (x, y) = at((30.0, 0.0));
            for up in [0.0, 2.0] {
                let flange = Flange {
                    bend_radius,
                    ..flange(90.0)
                };
                let built = with_flange(pd.clone(), FLANGE, &[[x, y, up]], flange).build();
                sound(&built);
                let radii = built
                    .shape
                    .faces()
                    .filter_map(|face| face.cylinder_radius());
                let mut radii: Vec<f64> = radii.collect();
                radii.sort_by(f64::total_cmp);
                let [inside, outside] = radii.as_slice() else {
                    panic!("{radii:?} at {far}, turned by {turned}");
                };
                assert_close(*inside, bend_radius);
                assert_close(*outside, bend_radius + 2.0);
            }
        }
    }
}

#[test]
fn a_flange_continues_on_another_one() {
    let bent = with_flange(plate(), FLANGE, &[TOP[0]], flange(90.0));
    let own = 100.0 * section(&flange(90.0));
    // The tip has an inner and an outer edge, which bend to opposite sides.
    for y in [-3.0, -5.0] {
        let on_tip = with_flange(bent.clone(), 501, &[[50.0, y, 20.0]], flange(90.0)).build();
        sound(&on_tip);
        assert_close(on_tip.shape.volume(), PLATE_VOLUME + 2.0 * own);
    }
}

#[test]
fn a_flange_beside_an_earlier_one_asks_for_an_inset() {
    let bent = with_flange(plate(), FLANGE, &[TOP[0]], flange(90.0));
    assert_eq!(
        refusal(bent.clone(), &[TOP[1]], flange(90.0)),
        edge_refused(0, EdgeRefusal::RunsOn(Length::mm(2.0)))
    );
    let set_in = Flange {
        inset: [2.0, 0.0],
        ..flange(90.0)
    };
    sound(&with_flange(bent.clone(), 501, &[TOP[1]], set_in).build());
    // The side edge of a leg lies between the plate's bend and its own tip.
    let error = refusal(bent, &[[100.0, -3.0, 12.5]], flange(90.0));
    assert!(matches!(
        error,
        FlangeError::Edge {
            why: EdgeRefusal::RunsOn(_),
            ..
        }
    ));
}

#[test]
fn a_flange_bends_up_the_leg_of_a_contour_flange() {
    let id = Uuid::from_u128;
    let corners = [(0.0, 30.0), (0.0, 0.0), (50.0, 0.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: (100..)
            .zip(corners)
            .map(|(point, (x, y))| {
                let pos = Point2D::new(x, y);
                (id(point), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..2)
            .map(|i| {
                let (start, end) = (id(100 + i), id(101 + i));
                (id(200 + i), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    let sheet = ContourFlange {
        curve: CurveChain {
            sketch: id(1),
            curves: vec![id(200), id(201)],
        },
        width: 40.0,
        thickness: 2.0,
        bend_radius: 3.0,
        ..ContourFlange::default()
    };
    add(&mut pd, 2, ModelingOperation::ContourFlange(sheet));
    let before = pd.build();
    sound(&before);
    let tips: Vec<[f64; 3]> = before
        .shape
        .edges()
        .filter_map(|e| {
            let c = e.sample(3)?[1].clone();
            let at = [c.x(), c.y(), c.z()];
            ((at[0] - 50.0).abs() < 1e-6 && (at[1].abs() - 20.0).abs() < 1e-6).then_some(at)
        })
        .collect();
    assert_eq!(tips.len(), 2);
    for at in tips {
        let built = with_flange(pd.clone(), FLANGE, &[at], flange(90.0)).build();
        sound(&built);
        assert_close(
            built.shape.volume(),
            before.shape.volume() + 40.0 * section(&flange(90.0)),
        );
    }
}

struct Files(Arc<project::Attachment>);

impl ProjectInputs for Files {
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Some(Arc::clone(&self.0))
    }
}

#[test]
fn a_flange_bends_up_an_imported_sheet() {
    let bytes = occara::step::write(&Product {
        name: "Sheet".into(),
        content: Content::Part(plate().build().shape, None),
    })
    .expect("the plate can be written");
    let reg = project::ModuleRegistry::new();
    let mut project = project::Project::new();
    let mut cb = project::ChangeBuilder::from(&project);
    let attachment = cb.add_attachment(bytes);
    project.apply_changes(cb, &reg).expect("the file attaches");
    let view = project.create_view(&reg).expect("the project replays");
    let files = Files(Arc::clone(
        view.attachment(attachment).expect("the file is there"),
    ));
    let mut pd = PersistentData::default();
    let file_name = "sheet.step".into();
    add(
        &mut pd,
        1,
        ModelingOperation::Import(Import {
            attachment,
            file_name,
            placed_as_written: true,
            part: None,
            names: None,
            format: modeling_module::operation::import::FileFormat::Step,
        }),
    );
    let imported = pd.build_with(&files);
    let edges: Vec<_> = TOP.iter().map(|at| edge_at(&imported, *at)).collect();
    assert_eq!(imported.sheet_thickness(&edges[0]), Some(2.0));
    let flange = flange(90.0);
    add(
        &mut pd,
        FLANGE,
        ModelingOperation::Flange(Flange {
            edges,
            ..flange.clone()
        }),
    );
    let built = pd.build_with(&files);
    sound(&built);
    assert_close(built.shape.volume(), tray(&flange));
}

/// The plate with its corner at the origin rounded.
fn rounded_plate() -> PersistentData {
    let mut pd = plate();
    let corner = edge_at(&pd.build(), [0.0, 0.0, 1.0]);
    let fillet = Fillet {
        radius: 8.0,
        target: FilletTarget::Edges(vec![corner]),
        more_sets: Vec::new(),
        end: None,
    };
    add(&mut pd, 30, ModelingOperation::Fillet(fillet));
    pd
}

#[test]
fn beside_a_rounded_corner_a_flush_flange_has_to_be_set_in() {
    let front = [54.0, 0.0, 2.0];
    let at = |position, start| Flange {
        position,
        inset: [start, 0.0],
        ..flange(90.0)
    };
    for flange in [
        at(FlangePosition::Beyond, 0.0),
        // Its relief reaches into the rounded corner.
        at(FlangePosition::Beyond, 1.0),
        at(FlangePosition::Beyond, 3.0),
        at(FlangePosition::Flush, 3.0),
    ] {
        sound(&with_flange(rounded_plate(), FLANGE, &[front], flange).build());
    }
    assert_eq!(
        refusal(rounded_plate(), &[front], at(FlangePosition::Flush, 0.0)),
        edge_refused(0, EdgeRefusal::FlushCorner(Length::mm(2.0)))
    );
}

/// A sheet along lines through `corners`, 2 thick from the XY plane up.
fn sheet(corners: &[(f64, f64)]) -> PersistentData {
    let id = Uuid::from_u128;
    let n = corners.len() as u128;
    let sketch = Sketch {
        points: (100..)
            .zip(corners)
            .map(|(point, &(x, y))| {
                let pos = Point2D::new(x, y);
                (id(point), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..n)
            .map(|i| {
                let (start, end) = (id(100 + i), id(100 + (i + 1) % n));
                (id(200 + i), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, PLATE, ModelingOperation::Sketch(sketch));
    add(&mut pd, PLATE + 1, extrude(PLATE, 2.0, ExtrudeMode::Add));
    pd
}

#[test]
fn a_corner_that_is_not_square_takes_one_flange_per_step() {
    let slanted = || sheet(&[(0.0, 0.0), (100.0, 0.0), (140.0, 60.0), (0.0, 60.0)]);
    let (front, side) = ([50.0, 0.0, 2.0], [120.0, 30.0, 2.0]);
    let first = with_flange(slanted(), FLANGE, &[front], flange(90.0));
    sound(&first.build());
    sound(&with_flange(slanted(), FLANGE, &[side], flange(90.0)).build());
    assert_eq!(
        refusal(slanted(), &[front, side], flange(90.0)),
        pair_refused(MeetRefusal::SlantedCorner(Length::mm(3.1)))
    );
    let set_in = Flange {
        inset: [10.0, 10.0],
        ..flange(90.0)
    };
    sound(&with_flange(slanted(), FLANGE, &[front, side], set_in).build());
}

#[test]
fn the_inner_corner_of_an_l_takes_flanges_set_in_only() {
    let l = || {
        sheet(&[
            (0.0, 0.0),
            (100.0, 0.0),
            (100.0, 40.0),
            (40.0, 40.0),
            (40.0, 100.0),
            (0.0, 100.0),
        ])
    };
    let inner = [[70.0, 40.0, 2.0], [40.0, 70.0, 2.0]];
    assert!(matches!(
        refusal(l(), &inner, flange(90.0)),
        FlangeError::Edge {
            why: EdgeRefusal::RunsOn(_),
            ..
        }
    ));
    let set_in = Flange {
        inset: [10.0, 10.0],
        ..flange(90.0)
    };
    sound(&with_flange(l(), FLANGE, &inner, set_in).build());
}

#[test]
fn flanges_that_do_not_go_together_name_both_edges() {
    let bottom_front = [50.0, 0.0, 0.0];
    assert_eq!(
        refusal(plate(), &[TOP[0], bottom_front], flange(90.0)),
        pair_refused(MeetRefusal::SameRim)
    );
    let long = Flange {
        length: 50.0,
        ..flange(150.0)
    };
    assert_eq!(
        refusal(plate(), &[TOP[0], TOP[2]], long),
        pair_refused(MeetRefusal::Crossing)
    );
    // Up along one edge and down along the next one, they touch at the corner.
    assert_eq!(
        refusal(plate(), &[TOP[0], [100.0, 30.0, 0.0]], flange(90.0)),
        pair_refused(MeetRefusal::Crossing)
    );
    let flush = |start, end| Flange {
        position: FlangePosition::Flush,
        inset: [start, end],
        ..flange(90.0)
    };
    assert_eq!(
        refusal(plate(), &[TOP[0], TOP[1]], flush(1.0, 1.0)),
        pair_refused(MeetRefusal::SquareCorner(Length::mm(9.1)))
    );
    // Between two reliefs the corner of the plate would come off.
    assert_eq!(
        refusal(plate(), &[TOP[0], TOP[1]], flush(7.0, 7.0)),
        pair_refused(MeetRefusal::SquareCorner(Length::mm(9.1)))
    );
    sound(&with_flange(plate(), FLANGE, &[TOP[0], TOP[1]], flush(9.1, 9.1)).build());
    // Beyond the edge the two reliefs share the square at the corner.
    let beyond = Flange {
        position: FlangePosition::Beyond,
        ..flush(2.0, 2.0)
    };
    sound(&with_flange(plate(), FLANGE, &[TOP[0], TOP[1]], beyond).build());
}

#[test]
fn neighbors_that_meet_above_the_sheet_name_the_edge_between_them() {
    let steep = Flange {
        length: 45.0,
        ..flange(150.0)
    };
    // Each end of the 60 mm side runs in by 0.87 mm per mm.
    let error = refusal(plate(), &TOP, steep);
    assert_eq!(error, edge_refused(1, EdgeRefusal::Pointed));
}

#[test]
fn edges_that_are_no_rim_say_what_to_pick() {
    let refused = |pd, at| match refusal(pd, &[at], flange(90.0)) {
        FlangeError::Edge { why, .. } => why,
        other => panic!("{other}"),
    };
    assert_eq!(refused(plate(), [0.0, 0.0, 1.0]), EdgeRefusal::Across);
    for (thickness, top) in [(60.0, [50.0, 0.0, 60.0]), (30.0, [50.0, 0.0, 30.0])] {
        assert_eq!(
            refused(plate_of([100.0, 60.0, thickness]), top),
            EdgeRefusal::TooThick(Length::mm(thickness))
        );
    }
    let mut walled = plate();
    let (min, max) = ((40.0, 0.0), (60.0, 60.0));
    block(&mut walled, 20, min, max, 30.0, ExtrudeMode::Add);
    assert_eq!(
        refused(walled.clone(), [40.0, 30.0, 2.0]),
        EdgeRefusal::NoRim
    );
    assert!(matches!(
        refused(walled, [20.0, 0.0, 2.0]),
        EdgeRefusal::RunsOn(_)
    ));
    let mut softened = plate();
    let edge = edge_at(&softened.build(), [50.0, 0.0, 0.0]);
    let fillet = Fillet {
        radius: 0.5,
        target: FilletTarget::Edges(vec![edge]),
        more_sets: Vec::new(),
        end: None,
    };
    add(&mut softened, 30, ModelingOperation::Fillet(fillet));
    assert_eq!(refused(softened.clone(), TOP[0]), EdgeRefusal::BrokenRim);
    assert_eq!(refused(softened, [50.0, 0.0, 0.5]), EdgeRefusal::Rounded);
    let arc = rounded_plate()
        .build()
        .shape
        .edges()
        .find_map(|e| {
            let c = e.sample(3)?[1].clone();
            (!e.is_line() && (c.z() - 2.0).abs() < 1e-6).then(|| [c.x(), c.y(), c.z()])
        })
        .expect("the rounded corner has an arc");
    assert_eq!(refused(rounded_plate(), arc), EdgeRefusal::Curved);
}

#[test]
fn sizes_that_leave_nothing_to_bend_name_the_size_that_works() {
    let short = Flange {
        length: 4.0,
        ..flange(90.0)
    };
    let error = refusal(plate(), &[TOP[0]], short);
    let FlangeError::TooShort(least) = error else {
        panic!("{error}");
    };
    assert!(least.to_string().starts_with('5'), "{least}");
    let nothing_left = Flange {
        inset: [60.0, 40.0],
        ..flange(90.0)
    };
    assert_eq!(
        refusal(plate(), &[TOP[0]], nothing_left),
        edge_refused(0, EdgeRefusal::NoRoom)
    );
    let deep = Flange {
        position: FlangePosition::Flush,
        bend_radius: 60.0,
        length: 80.0,
        ..flange(90.0)
    };
    assert_eq!(
        refusal(plate(), &[TOP[0]], deep),
        edge_refused(0, EdgeRefusal::FlushTooDeep(Length::mm(62.0)))
    );
}

#[test]
fn a_flange_that_runs_into_the_part_warns() {
    let mut pd = plate();
    let (min, max) = ((20.0, 10.0), (80.0, 60.0));
    block(&mut pd, 20, min, max, 40.0, ExtrudeMode::Add);
    let long = Flange {
        length: 40.0,
        ..flange(150.0)
    };
    let built = with_flange(pd, FLANGE, &[TOP[0]], long).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.warnings.len(), 1);
    assert!(built.warnings[0].message.contains("runs into the part"));
}

/// Every edge of `built` with a reference to it.
fn held(built: &BuiltModel) -> Vec<TopoRef> {
    built
        .shape
        .edges()
        .map(|edge| {
            built
                .names
                .reference(&Shape::from_edge(&edge), &built.shape)
                .expect("each edge has a name")
        })
        .collect()
}

#[test]
fn every_edge_is_found_again_after_the_plate_or_the_flange_changes() {
    let edges: Vec<_> = {
        let built = plate().build();
        TOP.iter().map(|at| edge_at(&built, *at)).collect()
    };
    let tray = |mut pd: PersistentData, change: fn(&mut Flange)| {
        let mut flange = Flange {
            edges: edges.clone(),
            ..flange(90.0)
        };
        change(&mut flange);
        add(&mut pd, FLANGE, ModelingOperation::Flange(flange));
        pd.build()
    };
    let held = held(&tray(plate(), |_| {}));
    for built in [
        tray(plate_of([120.0, 60.0, 2.0]), |_| {}),
        tray(plate(), |f| f.angle = FRAC_PI_2 * 0.8),
        tray(plate(), |f| f.position = FlangePosition::Flush),
        tray(plate(), |f| f.length = 30.0),
        tray(plate(), |f| f.gap = 1.5),
    ] {
        sound(&built);
        for edge in &held {
            assert!(!built.names.found_by_fingerprint(edge), "{:?}", edge.name);
            assert!(
                built.names.resolve_single(edge).is_some(),
                "{:?}",
                edge.name
            );
        }
    }
}

#[test]
fn the_faces_of_a_relief_have_names_of_their_own() {
    let flange = Flange {
        inset: [20.0, 30.0],
        ..flange(90.0)
    };
    let built = with_flange(plate(), FLANGE, &[TOP[0]], flange).build();
    let walls = built
        .shape
        .faces()
        .filter_map(|face| built.names.name_of(&Shape::from_face(&face)))
        .filter(|name| matches!(name.tag, NameTag::FlangeRelief { .. }))
        .count();
    assert_eq!(walls, 6);
}

#[test]
fn a_lost_edge_leaves_the_flanges_at_the_others_and_warns() {
    let kept = edge_at(&plate().build(), TOP[0]);
    let mut other = plate();
    let (min, max) = ((200.0, 0.0), (240.0, 60.0));
    block(&mut other, 40, min, max, 2.0, ExtrudeMode::NewBody);
    let gone = edge_at(&other.build(), [220.0, 0.0, 2.0]);
    let built = |edges: Vec<TopoRef>| {
        let mut pd = plate();
        let flange = Flange {
            edges,
            ..flange(90.0)
        };
        add(&mut pd, FLANGE, ModelingOperation::Flange(flange));
        pd.build()
    };
    let one = built(vec![kept, gone.clone()]);
    assert!(one.errors.is_empty(), "{:?}", one.errors);
    assert_eq!(one.warnings.len(), 1);
    let volume = PLATE_VOLUME + 100.0 * section(&flange(90.0));
    assert_close(one.shape.volume(), volume);
    assert_eq!(
        *first_error(&built(vec![gone])),
        WalkError::Flange(FlangeError::MissingEdge)
    );
    let none = built(Vec::new());
    assert!(none.errors.is_empty(), "{:?}", none.errors);
}

/// The session of an open Flange dialog.
fn drafting(flange: Flange) -> SessionData {
    let (id, name) = (Uuid::from_u128(FLANGE), "Flange 1".to_string());
    let operation = ModelingOperation::Flange(flange);
    SessionData {
        draft: Some(StepTool::new_draft(id, name, operation, None, None)),
        ..SessionData::default()
    }
}

#[test]
fn a_previewed_flange_hands_out_its_length_and_angle() {
    let pd = plate();
    let edges = vec![edge_at(&pd.build(), TOP[0])];
    let built = pd.build_session(&drafting(Flange {
        edges: edges.clone(),
        ..flange(90.0)
    }));
    let preview = built.preview.expect("the draft shows a preview");
    let Some(HandleAnchor::Arrow { origin, direction }) = preview.handle else {
        panic!("the length has an arrow");
    };
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
    assert!(near(origin, [50.0, -4.0, 0.0]) && near(direction, [0.0, 0.0, 1.0]));
    let [(Number::BendAngle, HandleAnchor::Arc { origin, axis, .. })] =
        preview.number_handles.as_slice()
    else {
        panic!("the angle has an arc");
    };
    assert!(near(*origin, [50.0, 0.0, 5.0]) && near(*axis, [-1.0, 0.0, 0.0]));

    // A length that fails keeps the handle to drag it back.
    let failed = pd.build_session(&drafting(Flange {
        edges,
        length: 1.0,
        ..flange(90.0)
    }));
    let preview = failed.preview.expect("the failed draft keeps its preview");
    assert!(preview.handle.is_some());
}

#[test]
fn every_field_of_a_flange_changes_on_its_own() {
    let from = Flange::default();
    let to = Flange {
        edges: vec![edge_at(&plate().build(), TOP[0])],
        length: 31.0,
        angle: 1.0,
        bend_radius: 4.5,
        position: FlangePosition::Flush,
        inset: [1.0, 2.0],
        relief: Relief::Round,
        relief_width: 3.0,
        relief_depth: 4.0,
        gap: 0.75,
        twins: Vec::new(),
    };
    let changes = from.changes_to(&to);
    assert_eq!(changes.len(), 10);
    let mut changed = from;
    for change in changes {
        changed.apply_change(change);
    }
    assert_eq!(changed, to);
}

fn flush(bend_radius: f64) -> Flange {
    Flange {
        bend_radius,
        position: FlangePosition::Flush,
        ..flange(90.0)
    }
}

/// A slab below the plate from `min` to `max`, 20 thick.
fn on_block(min: (f64, f64), max: (f64, f64), mode: ExtrudeMode) -> PersistentData {
    let mut pd = plate();
    block(&mut pd, 20, min, max, -20.0, mode);
    pd
}

#[track_caller]
fn assert_bodies(built: &BuiltModel, volumes: &[f64]) {
    assert!(built.errors.is_empty(), "{}", built.errors[0]);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(built.bodies.len(), volumes.len());
    for (body, volume) in built.bodies.iter().zip(volumes) {
        assert_close(body.shape.volume(), *volume);
        assert!(body.shape.is_valid() && body.shape.is_closed_solid());
    }
}

#[test]
fn a_flange_leaves_the_body_below_its_sheet_alone() {
    let same = || on_block((0.0, 0.0), (100.0, 60.0), ExtrudeMode::NewBody);
    let one = |flange: &Flange| PLATE_VOLUME + 100.0 * (section(flange) - behind(flange) * 2.0);
    let set_in = Flange {
        inset: [20.0, 30.0],
        ..flush(2.0)
    };
    for flange in [flush(2.0), flange(90.0)] {
        let built = with_flange(same(), FLANGE, &[TOP[0]], flange.clone()).build();
        assert_bodies(&built, &[one(&flange), 120_000.0]);
        let built = with_flange(same(), FLANGE, &TOP, flange.clone()).build();
        assert_bodies(&built, &[tray(&flange), 120_000.0]);
    }
    let volume = PLATE_VOLUME + 50.0 * section(&set_in) - 2.0 * (50.0 * 4.0 + 2.0 * 2.0 * 6.0);
    let built = with_flange(same(), FLANGE, &[TOP[0]], set_in).build();
    assert_bodies(&built, &[volume, 120_000.0]);
    // The preview shows only what the sheet loses.
    let pd = same();
    let edges = vec![edge_at(&pd.build(), TOP[0])];
    let draft = drafting(Flange {
        edges,
        ..flush(2.0)
    });
    let preview = pd.build_session(&draft).preview.expect("a draft previews");
    let removed: f64 = preview.removed.iter().map(Shape::volume).sum();
    assert_close(removed, 100.0 * 4.0 * 2.0);
}

#[test]
fn a_flange_joins_its_own_sheet_only() {
    let one = PLATE_VOLUME + 100.0 * section(&flange(90.0));
    // Its bend rests on a wider block.
    let wide = on_block((-20.0, -20.0), (120.0, 80.0), ExtrudeMode::NewBody);
    let built = with_flange(wide.clone(), FLANGE, &[TOP[0]], flange(90.0)).build();
    assert_bodies(&built, &[one, 280_000.0]);
    let built = with_flange(wide, FLANGE, &TOP, flange(90.0)).build();
    assert_bodies(&built, &[tray(&flange(90.0)), 280_000.0]);
    // Its flat part stands against one block and in another one.
    for y in [-5.0, -4.0] {
        let mut pd = plate();
        let (min, max) = ((0.0, -30.0), (100.0, y));
        block(&mut pd, 20, min, max, 30.0, ExtrudeMode::NewBody);
        let volume = pd.build().bodies[1].shape.volume();
        let built = with_flange(pd, FLANGE, &[TOP[0]], flange(90.0)).build();
        assert_bodies(&built, &[one, volume]);
    }
}

#[test]
fn one_step_bends_the_sheets_of_two_bodies() {
    let mut pd = plate();
    let (min, max) = ((0.0, -70.0), (100.0, -10.0));
    block(&mut pd, 20, min, max, 2.0, ExtrudeMode::NewBody);
    for flange in [flange(90.0), flush(3.0)] {
        // Beyond the edge the two flanges touch back to back.
        let edges = [TOP[0], [50.0, -10.0, 2.0]];
        let built = with_flange(pd.clone(), FLANGE, &edges, flange.clone()).build();
        let volume = PLATE_VOLUME + 100.0 * (section(&flange) - behind(&flange) * 2.0);
        assert_bodies(&built, &[volume, volume]);
    }
}

#[test]
fn a_sheet_that_gets_thicker_within_a_cut_is_refused() {
    // A lid with its block as one body, which it overhangs in front.
    let lid = |over| on_block((0.0, over), (100.0, 60.0), ExtrudeMode::Add);
    assert_eq!(
        refusal(lid(3.0), &[TOP[0]], flush(2.0)),
        edge_refused(0, EdgeRefusal::ThickerBend(Length::mm(4.0)))
    );
    let lid_volume = |over: f64| PLATE_VOLUME + 100.0 * (60.0 - over) * 20.0;
    for (over, flange) in [
        (3.0, flush(1.0)),
        (3.0, flange(90.0)),
        (4.0, flush(2.0)),
        (0.5, flange(90.0)),
    ] {
        let built = with_flange(lid(over), FLANGE, &[TOP[0]], flange.clone()).build();
        assert!(built.errors.is_empty(), "{}", built.errors[0]);
        assert_eq!(built.shape.solids().len(), 1);
        assert_close(
            built.shape.volume(),
            lid_volume(over) + 100.0 * (section(&flange) - behind(&flange) * 2.0),
        );
    }
    let set_in = |depth| Flange {
        inset: [20.0, 30.0],
        relief_depth: depth,
        ..flange(90.0)
    };
    assert_eq!(
        refusal(lid(3.0), &[TOP[0]], set_in(3.5)),
        edge_refused(0, EdgeRefusal::ThickerRelief)
    );
    sound(&with_flange(lid(3.0), FLANGE, &[TOP[0]], set_in(2.0)).build());
    let round = on_block((1.0, 1.0), (99.0, 59.0), ExtrudeMode::Add);
    assert_eq!(
        refusal(round, &TOP, flange(90.0)),
        edge_refused(0, EdgeRefusal::ThickerCorner)
    );
    // What stands on top of the sheet counts as well.
    let mut boss = plate();
    let (min, max) = ((40.0, 3.0), (60.0, 20.0));
    block(&mut boss, 20, min, max, 30.0, ExtrudeMode::Add);
    assert_eq!(
        refusal(boss, &[TOP[0]], flush(2.0)),
        edge_refused(0, EdgeRefusal::ThickerBend(Length::mm(4.0)))
    );
}

#[test]
fn a_flush_flange_in_a_narrow_slot_leaves_its_other_side_alone() {
    let mut pd = plate();
    let (min, max) = ((0.0, 30.0), (60.0, 31.0));
    block(&mut pd, 20, min, max, 2.0, ExtrudeMode::Subtract);
    let set_in = Flange {
        inset: [10.0, 10.0],
        ..flush(2.0)
    };
    let volume =
        PLATE_VOLUME - 120.0 + 40.0 * section(&set_in) - 2.0 * (40.0 * 4.0 + 2.0 * 2.0 * 6.0);
    let built = with_flange(pd, FLANGE, &[[30.0, 30.0, 2.0]], set_in).build();
    sound(&built);
    assert_close(built.shape.volume(), volume);
}

/// The plate with a notch through the middle of its front rim, which splits its edges there.
fn notched() -> PersistentData {
    let mut pd = plate();
    let (min, max) = ((40.0, 0.0), (60.0, 10.0));
    block(&mut pd, 20, min, max, 2.0, ExtrudeMode::Subtract);
    pd
}

/// The middles of the two pieces.
const PIECES: [[f64; 3]; 2] = [[20.0, 0.0, 2.0], [80.0, 0.0, 2.0]];

#[test]
fn flanges_on_the_pieces_of_a_split_edge_keep_names_of_their_own() {
    let pieces = PIECES.map(|at| edge_at(&notched().build(), at));
    assert_eq!(pieces[0].name, pieces[1].name);
    let mut pd = notched();
    let first = Flange {
        edges: pieces.to_vec(),
        ..flange(90.0)
    };
    add(&mut pd, FLANGE, ModelingOperation::Flange(first));
    let edited = |pd: &PersistentData, change| {
        let mut pd = pd.clone();
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(FLANGE),
            change: ModelingChange::Flange(change),
        });
        pd
    };
    // The faces of a flange by the piece they stand on.
    let faces = |built: &BuiltModel, x: f64| -> Vec<TopoRef> {
        let faces = built.shape.faces().map(|face| Shape::from_face(&face));
        faces
            .filter_map(|face| built.names.reference(&face, &built.shape))
            .filter(|face| face.name.step == Uuid::from_u128(FLANGE))
            .filter(|face| (face.fingerprint.centroid[0] - x).abs() <= 20.0 + 1e-6)
            .collect()
    };
    let built = pd.build();
    sound(&built);
    let held = [faces(&built, 20.0), faces(&built, 80.0)];
    // Bend, flat part and tip. The ends of both lie in sides of the plate, which keep their names.
    assert!(held.iter().all(|faces| faces.len() == 5), "{held:?}");
    let held_in = |pd: &PersistentData, sides: [bool; 2]| {
        let built = pd.build();
        sound(&built);
        for ((held, there), x) in held.iter().zip(sides).zip([20.0, 80.0]) {
            for face in held {
                let live = built.names.resolve_single(face);
                assert_eq!(live.is_some(), there, "{:?}", face.name);
                if let Some(live) = live {
                    let found = built.names.reference(live, &built.shape).expect("a name");
                    assert_eq!(found.name, face.name);
                    assert!((found.fingerprint.centroid[0] - x).abs() <= 20.0 + 1e-6);
                }
            }
        }
    };
    let [a, b] = pieces;
    let set = |edges: &[&TopoRef]| {
        FlangeChange::SetEdges(edges.iter().map(|edge| (*edge).clone()).collect())
    };
    let side = edge_at(&notched().build(), TOP[1]);
    held_in(&edited(&pd, FlangeChange::SetLength(40.0)), [true, true]);
    held_in(&edited(&pd, set(&[&b, &a])), [true, true]);
    held_in(&edited(&pd, set(&[&a, &b])), [true, true]);
    let set_in = edited(&pd, FlangeChange::SetInset([5.0, 5.0]));
    held_in(&edited(&set_in, set(&[&side, &b, &a])), [true, true]);
    let second = edited(&pd, set(&[&b]));
    held_in(&second, [false, true]);
    held_in(&edited(&second, set(&[&b, &a])), [true, true]);
    held_in(
        &edited(&second, FlangeChange::SetLength(40.0)),
        [false, true],
    );
    let first = edited(&pd, set(&[&a]));
    held_in(&first, [true, false]);
    held_in(&edited(&first, set(&[&b, &a])), [true, true]);
}

#[test]
fn a_face_picked_with_both_pieces_of_a_split_edge_numbers_them() {
    let built = notched().build();
    let top = built
        .shape
        .faces()
        .find(|face| face.centroid().is_some_and(|c| (c.z() - 2.0).abs() < 1e-6))
        .expect("the plate has a top");
    let edges: Vec<TopoRef> = top
        .edges()
        .map(|edge| {
            built
                .names
                .reference(&Shape::from_edge(&edge), &built.shape)
                .expect("each edge has a name")
        })
        .collect();
    assert_eq!(edges.len(), 8);
    let numbered = |edges: &[TopoRef]| {
        let mut pd = notched();
        let flange = Flange {
            edges: edges.to_vec(),
            ..flange(90.0)
        };
        add(&mut pd, FLANGE, ModelingOperation::Flange(flange));
        let ModelingOperation::Flange(flange) = &pd.steps()[4].operation else {
            panic!("the last step is the flange");
        };
        flange.clone()
    };
    let flange = numbered(&edges);
    let split = &edge_at(&built, PIECES[0]).name;
    let numbers: Vec<u32> = edges
        .iter()
        .zip(flange.numbers())
        .filter_map(|(edge, number)| (edge.name == *split).then_some(number))
        .collect();
    assert_eq!(numbers, [0, 1]);
    let others = edges.iter().zip(flange.numbers());
    assert!(others.clone().all(|(e, n)| e.name == *split || n == 0));
    assert_eq!(flange.twins.len(), 1);
    // Without two edges of one name nothing is stored.
    let one: Vec<TopoRef> = edges.iter().filter(|e| e.name != *split).cloned().collect();
    assert!(numbered(&one).twins.is_empty());
}

/// A sheet 2 thick, 100 wide at Y 0, with straight sides of `straight` and a half circle at its far side.
fn half_round(straight: f64) -> PersistentData {
    let id = Uuid::from_u128;
    let mut corners = vec![(0.0, straight), (0.0, 0.0), (100.0, 0.0), (100.0, straight)];
    if straight <= 0.0 {
        corners = vec![(0.0, 0.0), (100.0, 0.0)];
    }
    let n = corners.len() as u128;
    corners.push((50.0, straight));
    let mut entities: Vec<_> = (0..n - 1)
        .map(|i| {
            let (start, end) = (id(100 + i), id(101 + i));
            (id(200 + i), SketchEntity::Line { start, end })
        })
        .collect();
    entities.push((
        id(300),
        SketchEntity::Arc {
            center: id(100 + n),
            start: id(99 + n),
            end: id(100),
        },
    ));
    let sketch = Sketch {
        points: (100..)
            .zip(corners)
            .map(|(point, (x, y))| {
                let pos = Point2D::new(x, y);
                (id(point), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities,
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, PLATE, ModelingOperation::Sketch(sketch));
    add(&mut pd, PLATE + 1, extrude(PLATE, 2.0, ExtrudeMode::Add));
    pd
}

#[test]
fn a_sheet_with_a_round_far_side_takes_a_flange() {
    for straight in [0.0, 5.0, 20.0] {
        let pd = half_round(straight);
        let own = (PI * 1250.0 + 100.0 * straight) * 2.0;
        assert_close(pd.build().shape.volume(), own);
        let edge = [50.0, 0.0, 2.0];
        let beyond = with_flange(pd.clone(), FLANGE, &[edge], flange(90.0)).build();
        sound(&beyond);
        assert_close(
            beyond.shape.volume(),
            100.0f64.mul_add(section(&flange(90.0)), own),
        );
        if straight > 4.0 {
            let built = with_flange(pd.clone(), FLANGE, &[edge], flush(2.0)).build();
            sound(&built);
            assert_close(
                built.shape.volume(),
                100.0f64.mul_add(section(&flush(2.0)) - 8.0, own),
            );
        }
        // Too deep for the straight sides, or for the sheet as a whole.
        let deep = |bend_radius| Flange {
            length: 90.0,
            ..flush(bend_radius)
        };
        if straight < 10.0 {
            assert!(matches!(
                refusal(pd.clone(), &[edge], deep(15.0)),
                FlangeError::Edge {
                    why: EdgeRefusal::FlushCorner(_) | EdgeRefusal::RunsOn(_),
                    ..
                }
            ));
        }
        assert_eq!(
            refusal(pd, &[edge], deep(50.0 + straight)),
            edge_refused(0, EdgeRefusal::FlushTooDeep(Length::mm(52.0 + straight)))
        );
    }
}

#[test]
fn a_flush_flange_on_a_tab_stays_inside_it() {
    // A tab 20 wide that stands `out` of the plate's front.
    let tab = |out: f64| {
        let mut pd = plate();
        let (min, max) = ((40.0, -out), (60.0, 0.0));
        block(&mut pd, 20, min, max, 2.0, ExtrudeMode::Add);
        pd
    };
    let end = |out: f64| [50.0, -out, 2.0];
    // The bend takes 4 mm.
    for out in [2.0, 3.9] {
        assert_eq!(
            refusal(tab(out), &[end(out)], flush(2.0)),
            edge_refused(0, EdgeRefusal::RunsOn(Length::mm(2.0)))
        );
        let set_in = Flange {
            inset: [2.0, 2.0],
            ..flush(2.0)
        };
        let built = with_flange(tab(out), FLANGE, &[end(out)], set_in.clone()).build();
        sound(&built);
        let cut = 2.0f64.mul_add(2.0 * 6.0, 16.0 * 4.0) * 2.0;
        assert_close(
            built.shape.volume(),
            16.0f64.mul_add(section(&set_in), PLATE_VOLUME + 40.0 * out - cut),
        );
    }
    for (out, flange) in [
        (2.0, flange(90.0)),
        (4.0, flush(2.0)),
        (4.5, flush(2.0)),
        (30.0, flush(2.0)),
    ] {
        let built = with_flange(tab(out), FLANGE, &[end(out)], flange.clone()).build();
        sound(&built);
        assert_close(
            built.shape.volume(),
            PLATE_VOLUME + 40.0 * out + 20.0 * (section(&flange) - behind(&flange) * 2.0),
        );
    }
}

/// A sheet with the corner at the origin `degrees` wide, one side along X, square corners at the other ends
/// of the two sides there, and the middles of the two.
fn corner(degrees: f64) -> (PersistentData, [[f64; 3]; 2]) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let far = (100.0, 100.0 * (degrees / 2.0).to_radians().tan());
    let corners = [(0.0, 0.0), (100.0, 0.0), far, (100.0 * cos, 100.0 * sin)];
    let middles = [[50.0 * cos, 50.0 * sin, 2.0], [50.0, 0.0, 2.0]];
    (sheet(&corners), middles)
}

/// The points right behind the bends of flanges set in by `insets` at the corner of [`corner`] that lie
/// outside of `built`.
fn without_sheet(built: &BuiltModel, degrees: f64, insets: [f64; 2], back: f64) -> usize {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let points: Vec<[f64; 3]> = (0..100)
        .flat_map(|i| {
            let at = f64::from(i).mul_add(0.05, 0.01);
            let (a, b) = (insets[0] + at, insets[1] + at);
            let deep = back + 5e-3;
            [
                [deep.mul_add(sin, a * cos), a.mul_add(sin, -deep * cos), 1.0],
                [b, deep, 1.0],
            ]
        })
        .collect();
    let states = built.shape.classify_points(&points, 1e-7).expect("points");
    states.iter().filter(|s| **s == PointState::Outside).count()
}

/// The inset the refusal of the flange names, `None` when it builds.
#[track_caller]
fn named_inset(built: &BuiltModel) -> Option<f64> {
    let error = &built.errors.first()?.error;
    let WalkError::Flange(error) = error else {
        panic!("{error}");
    };
    let (FlangeError::Meet {
        why:
            MeetRefusal::Corner(least)
            | MeetRefusal::SquareCorner(least)
            | MeetRefusal::SlantedCorner(least),
        ..
    }
    | FlangeError::Edge {
        why:
            EdgeRefusal::CutCorner(least)
            | EdgeRefusal::FlushCorner(least)
            | EdgeRefusal::Narrows(least)
            | EdgeRefusal::RunsOn(least),
        ..
    }) = error
    else {
        panic!("{error}");
    };
    let least = least.to_string();
    Some(least.trim_end_matches(" mm").parse().expect("a length"))
}

/// Sets two flanges in at corners of many angles, and by the inset the error names where they don't fit.
#[track_caller]
fn assert_corners_hold(position: FlangePosition) {
    for degrees in [30.0, 45.0, 90.0, 110.0, 150.0] {
        for insets in [[1.0, 1.0], [2.0, 2.0], [3.0, 2.0], [2.0, 9.0], [5.0, 5.0]] {
            let (pd, middles) = corner(degrees);
            // The second side ends at the corner, the first one starts there.
            let set = |insets: [f64; 2]| Flange {
                position,
                inset: [insets[1], insets[0]],
                ..flush(2.0)
            };
            let back = behind(&set(insets));
            let build = |insets| with_flange(pd.clone(), FLANGE, &middles, set(insets)).build();
            let built = build(insets);
            let Some(least) = named_inset(&built) else {
                sound(&built);
                let gaps = without_sheet(&built, degrees, insets, back);
                assert_eq!(gaps, 0, "{degrees} {position:?} {insets:?}");
                continue;
            };
            let built = build([least, least]);
            sound(&built);
            assert_eq!(without_sheet(&built, degrees, [least; 2], back), 0);
        }
    }
}

#[test]
fn no_bend_beyond_the_edge_is_left_without_sheet_at_a_corner() {
    assert_corners_hold(FlangePosition::Beyond);
}

#[test]
fn no_flush_bend_is_left_without_sheet_at_a_corner() {
    assert_corners_hold(FlangePosition::Flush);
}

#[test]
fn a_sharp_corner_beside_one_flange_names_the_inset_that_works() {
    let (pd, [_, front]) = corner(45.0);
    let build = |flange: &Flange, start: f64| {
        let inset = [start, 0.0];
        let flange = Flange {
            inset,
            ..flange.clone()
        };
        with_flange(pd.clone(), FLANGE, &[front], flange).build()
    };
    let refused = |flange: &Flange, start: f64| first_error(&build(flange, start)).clone();
    let edge = |why| WalkError::Flange(edge_refused(0, why));
    let beyond = Flange {
        position: FlangePosition::Beyond,
        ..flush(2.0)
    };
    // The relief is 2 by 2 and the flush bend takes 4.
    let cut = edge(EdgeRefusal::CutCorner(Length::mm(4.1)));
    assert_eq!(refused(&beyond, 3.0), cut);
    for start in [0.0, 1.0, 2.0, 4.1, 6.0] {
        sound(&build(&beyond, start));
    }
    let run_out = edge(EdgeRefusal::FlushCorner(Length::mm(8.1)));
    for start in [0.0, 1.0, 2.0, 5.0, 7.9] {
        assert_eq!(refused(&flush(2.0), start), run_out);
    }
    sound(&build(&flush(2.0), 8.1));
}

#[test]
fn a_flange_beside_a_bend_at_a_sharp_corner_keeps_its_relief_off_it() {
    let (pd, [side, front]) = corner(45.0);
    let bent = with_flange(pd, FLANGE, &[side], flange(90.0));
    let set_in = |start| Flange {
        inset: [start, 0.0],
        ..flange(90.0)
    };
    // The relief is 2 by 2, and the bend runs off at 45 degrees.
    assert_eq!(
        refusal(bent.clone(), &[front], set_in(2.0)),
        edge_refused(0, EdgeRefusal::RunsOn(Length::mm(4.0)))
    );
    for start in [0.0, 4.0] {
        let built = with_flange(bent.clone(), FLANGE + 1, &[front], set_in(start)).build();
        sound(&built);
        assert_eq!(without_sheet(&built, 45.0, [0.0, start], 0.0), 0);
    }
}

#[test]
fn flanges_that_take_the_sheet_between_them_say_what_helps() {
    let strip = |width| plate_of([100.0, width, 2.0]);
    let long = |width| [[50.0, 0.0, 2.0], [50.0, width, 2.0]];
    let all = |width| {
        let [front, back] = long(width);
        [
            front,
            [100.0, width / 2.0, 2.0],
            back,
            [0.0, width / 2.0, 2.0],
        ]
    };
    assert_eq!(
        refusal(strip(8.0), &long(8.0), flush(2.0)),
        pair_refused(MeetRefusal::NarrowFlush)
    );
    assert_eq!(
        refusal(strip(12.0), &all(12.0), flush(2.0)),
        edge_refused(1, EdgeRefusal::NoRoomFlush)
    );
    // Both ways out they name work.
    for flange in [flush(1.0), flange(90.0)] {
        sound(&with_flange(strip(8.0), FLANGE, &long(8.0), flange.clone()).build());
        sound(&with_flange(strip(12.0), FLANGE, &all(12.0), flange).build());
    }
    // One bends up and one down.
    let turned = [[50.0, 0.0, 2.0], [50.0, 8.0, 0.0]];
    assert_eq!(
        refusal(strip(8.0), &turned, flush(2.0)),
        pair_refused(MeetRefusal::NarrowFlush)
    );
    let reliefs = |depth| Flange {
        inset: [10.0, 10.0],
        relief_depth: depth,
        ..flange(90.0)
    };
    assert_eq!(
        refusal(strip(8.0), &long(8.0), reliefs(4.0)),
        pair_refused(MeetRefusal::NarrowReliefs)
    );
    sound(&with_flange(strip(8.0), FLANGE, &long(8.0), reliefs(3.0)).build());
    let gap = Flange {
        gap: 20.0,
        ..flange(90.0)
    };
    assert_eq!(
        refusal(strip(12.0), &all(12.0), gap),
        edge_refused(1, EdgeRefusal::TooNarrow)
    );
}

#[test]
fn the_handles_sit_at_the_middle_of_a_flange_set_in_at_one_end() {
    let pd = plate();
    let edges = vec![edge_at(&pd.build(), TOP[0])];
    let built = pd.build_session(&drafting(Flange {
        edges,
        inset: [60.0, 0.0],
        ..flange(90.0)
    }));
    let preview = built.preview.expect("the draft shows a preview");
    let Some(HandleAnchor::Arrow { origin, .. }) = preview.handle else {
        panic!("the length has an arrow");
    };
    let [(Number::BendAngle, HandleAnchor::Arc { origin: center, .. })] =
        preview.number_handles.as_slice()
    else {
        panic!("the angle has an arc");
    };
    assert_close(origin[0], 80.0);
    assert_close(center[0], 80.0);
}

/// The plate with its corner at the origin rounded by `size`, or chamfered, and the middles of its two edges
/// there.
fn cut_corner(size: f64, round: bool) -> (PersistentData, [[f64; 3]; 2]) {
    let mut pd = plate();
    let edges = vec![edge_at(&pd.build(), [0.0, 0.0, 1.0])];
    let operation = if round {
        ModelingOperation::Fillet(Fillet {
            radius: size,
            target: FilletTarget::Edges(edges),
            more_sets: Vec::new(),
            end: None,
        })
    } else {
        ModelingOperation::Chamfer(Chamfer {
            target: ChamferTarget::Edges(edges),
            distance: size,
            uneven: None,
        })
    };
    add(&mut pd, 30, operation);
    let front = [f64::midpoint(100.0, size), 0.0, 2.0];
    (pd, [front, [0.0, f64::midpoint(60.0, size), 2.0]])
}

/// A sheet whose left side runs straight back for `straight` and then in by `slope` for each mm back, and the
/// middle of its front edge.
fn narrowing(straight: f64, slope: f64) -> (PersistentData, [f64; 3]) {
    let back = 20.0;
    let far = slope * (back - straight);
    let corners = [
        (0.0, 0.0),
        (100.0, 0.0),
        (100.0, back),
        (far, back),
        (0.0, straight),
    ];
    (sheet(&corners), [50.0, 0.0, 2.0])
}

/// Builds `flange` at the edges `at` with each of `insets`, and where it is refused with the inset the error
/// names, until one builds. Returns how many were refused.
#[track_caller]
fn assert_named_insets_build(
    pd: &PersistentData,
    at: &[[f64; 3]],
    flange: &Flange,
    insets: &[f64],
) -> usize {
    let mut refused = 0;
    for &inset in insets {
        let build = |inset| {
            let flange = Flange {
                inset: [inset; 2],
                ..flange.clone()
            };
            with_flange(pd.clone(), FLANGE, at, flange).build()
        };
        let Some(named) = named_inset(&build(inset)) else {
            continue;
        };
        refused += 1;
        let built = build(named);
        assert!(
            built.errors.is_empty(),
            "{flange:?} at {inset}, then at {named}: {}",
            built.errors[0]
        );
        sound(&built);
    }
    refused
}

/// Flanges in both positions with reliefs of two shapes and some sizes.
fn shapes() -> Vec<Flange> {
    let mut all = Vec::new();
    for position in POSITIONS {
        for relief in [Relief::Square, Relief::Round] {
            for [relief_width, relief_depth] in [[2.0, 2.0], [3.0, 1.5]] {
                all.push(Flange {
                    position,
                    relief,
                    relief_width,
                    relief_depth,
                    ..flush(2.0)
                });
            }
        }
    }
    all
}

#[test]
fn an_inset_named_at_a_rounded_corner_builds() {
    let mut refused = 0;
    for size in [1.0, 5.0] {
        let (pd, at) = cut_corner(size, true);
        for flange in shapes() {
            refused += assert_named_insets_build(&pd, &at, &flange, &[0.0, 1.0, 2.5]);
            refused += assert_named_insets_build(&pd, &at[..1], &flange, &[0.0, 1.0]);
        }
    }
    assert!(refused > 15, "{refused}");
}

#[test]
fn an_inset_named_at_a_chamfered_corner_builds() {
    let mut refused = 0;
    for size in [1.0, 5.0] {
        let (pd, at) = cut_corner(size, false);
        for flange in shapes() {
            refused += assert_named_insets_build(&pd, &at, &flange, &[0.0, 1.0, 2.5]);
            refused += assert_named_insets_build(&pd, &at[..1], &flange, &[0.0, 1.0]);
        }
    }
    assert!(refused > 15, "{refused}");
}

#[test]
fn an_inset_named_at_a_sharp_corner_builds() {
    let mut refused = 0;
    for degrees in [30.0, 60.0, 120.0] {
        let (pd, at) = corner(degrees);
        for flange in shapes() {
            refused += assert_named_insets_build(&pd, &at, &flange, &[0.0, 3.0]);
            refused += assert_named_insets_build(&pd, &at[1..], &flange, &[0.0, 3.0]);
        }
    }
    assert!(refused > 15, "{refused}");
}

#[test]
fn an_inset_named_where_the_sheet_gets_narrower_builds() {
    let mut refused = 0;
    for (straight, slope) in [(2.0, 2.0), (3.0, 0.5), (5.0, 1.0)] {
        let (pd, at) = narrowing(straight, slope);
        for flange in shapes() {
            refused += assert_named_insets_build(&pd, &[at], &flange, &[0.0, 2.0, 5.0]);
        }
    }
    assert!(refused > 15, "{refused}");
    let (pd, at) = narrowing(2.0, 2.0);
    let set_in = |start| Flange {
        inset: [start, 0.0],
        ..flush(2.0)
    };
    // The bend starts 4 back where the side is 4 in, and the relief ends 6 back where it is 8 in.
    for start in [0.0, 2.0] {
        assert_eq!(
            refusal(pd.clone(), &[at], set_in(start)),
            edge_refused(0, EdgeRefusal::Narrows(Length::mm(11.0)))
        );
    }
    sound(&with_flange(pd, FLANGE, &[at], set_in(11.0)).build());
    // It may start right where the side is.
    let (pd, at) = narrowing(3.0, 0.5);
    sound(&with_flange(pd, FLANGE, &[at], set_in(0.5)).build());
}

#[test]
fn reliefs_that_meet_without_cutting_anything_off_are_taken() {
    let set_in = Flange {
        inset: [1.0, 1.0],
        ..flange(90.0)
    };
    // In a notch 1 wide.
    let mut pd = plate();
    block(
        &mut pd,
        20,
        (49.5, 0.0),
        (50.5, 10.0),
        2.0,
        ExtrudeMode::Subtract,
    );
    let pieces = [[24.75, 0.0, 2.0], [75.25, 0.0, 2.0]];
    let built = with_flange(pd, FLANGE, &pieces, set_in.clone()).build();
    sound(&built);
    let own = PLATE_VOLUME - 20.0 - 4.0 * 4.0;
    assert_close(built.shape.volume(), 95.0f64.mul_add(section(&set_in), own));
    // At a corner chamfered by 1, where both are the same square.
    let (pd, at) = cut_corner(1.0, false);
    let built = with_flange(pd, FLANGE, &at, set_in).build();
    sound(&built);
}

#[test]
fn a_rounded_corner_between_two_flanges_names_the_inset_for_both() {
    let (pd, at) = cut_corner(5.0, true);
    let set_in = |inset: f64| Flange {
        inset: [inset; 2],
        ..flush(2.0)
    };
    let least = Length::mm(3.1);
    assert_eq!(
        refusal(pd.clone(), &at, set_in(0.0)),
        edge_refused(0, EdgeRefusal::FlushCorner(least))
    );
    assert_eq!(
        refusal(pd.clone(), &at, set_in(2.0)),
        pair_refused(MeetRefusal::Corner(least))
    );
    sound(&with_flange(pd, FLANGE, &at, set_in(3.1)).build());
}

/// The area a relief 2 wide and 2 deep takes when it ends `inset` from its bend.
fn relief_area(relief: Relief, inset: f64) -> f64 {
    if relief == Relief::Square {
        return 2.0 * inset;
    }
    // Below a depth of 1 the part of a half disc of radius 1 left of `inset`.
    let x = inset - 1.0;
    let part = f64::midpoint(x * (1.0 - x * x).sqrt(), x.asin()) + PI / 4.0;
    inset + part
}

#[test]
fn a_relief_stays_on_its_own_side_of_a_slit() {
    let mut pd = plate();
    block(
        &mut pd,
        20,
        (49.5, 0.0),
        (50.0, 30.0),
        2.0,
        ExtrudeMode::Subtract,
    );
    for relief in [Relief::Square, Relief::Round] {
        for inset in [0.3, 1.0, 1.7, 2.0] {
            let flange = Flange {
                relief,
                inset: [inset, 0.0],
                ..flange(90.0)
            };
            let built =
                with_flange(pd.clone(), FLANGE, &[[75.0, 0.0, 2.0]], flange.clone()).build();
            sound(&built);
            assert_close(
                built.shape.volume(),
                (50.0 - inset).mul_add(section(&flange), PLATE_VOLUME - 30.0)
                    - 2.0 * relief_area(relief, inset),
            );
        }
    }
}

#[test]
fn the_reliefs_on_a_tab_leave_the_plate_beside_it_whole() {
    let mut pd = plate();
    block(
        &mut pd,
        20,
        (40.0, -4.5),
        (60.0, 0.0),
        2.0,
        ExtrudeMode::Add,
    );
    let set_in = Flange {
        inset: [1.0, 1.0],
        ..flush(2.0)
    };
    let built = with_flange(pd, FLANGE, &[[50.0, -4.5, 2.0]], set_in.clone()).build();
    sound(&built);
    let cut = 2.0f64.mul_add(6.0, 18.0 * 4.0) * 2.0;
    assert_close(
        built.shape.volume(),
        18.0f64.mul_add(section(&set_in), PLATE_VOLUME + 180.0 - cut),
    );
}

#[test]
fn reliefs_that_free_a_piece_of_the_sheet_are_named() {
    let mut pd = plate();
    block(
        &mut pd,
        20,
        (10.0, 3.0),
        (90.0, 5.0),
        2.0,
        ExtrudeMode::Subtract,
    );
    let reliefs = |relief_depth| Flange {
        inset: [20.0, 20.0],
        relief_depth,
        ..flange(90.0)
    };
    assert_eq!(
        refusal(pd.clone(), &[TOP[0]], reliefs(3.0)),
        edge_refused(0, EdgeRefusal::CutOff)
    );
    sound(&with_flange(pd, FLANGE, &[TOP[0]], reliefs(2.5)).build());
}

#[test]
fn a_half_circle_right_beside_a_flush_bend_is_a_relief() {
    let set_in = Flange {
        inset: [20.0, 30.0],
        relief: Relief::Round,
        relief_width: 3.0,
        relief_depth: 1.5,
        ..flush(2.0)
    };
    let built = with_flange(plate(), FLANGE, &[TOP[0]], set_in.clone()).build();
    sound(&built);
    let cut = 50.0f64.mul_add(4.0, 2.0 * 12.0 + PI * 1.5 * 1.5) * 2.0;
    let volume = 50.0f64.mul_add(section(&set_in), PLATE_VOLUME - cut);
    assert_close(built.shape.volume(), volume);
}

#[test]
fn a_round_relief_is_judged_by_its_round_end() {
    let (pd, [_, front]) = corner(45.0);
    let set_in = |relief, start| Flange {
        relief,
        inset: [start, 0.0],
        ..flange(90.0)
    };
    // 0.3 of the corner still holds.
    let built = with_flange(pd.clone(), FLANGE, &[front], set_in(Relief::Round, 3.9)).build();
    sound(&built);
    assert_eq!(
        refusal(pd.clone(), &[front], set_in(Relief::Square, 3.9)),
        edge_refused(0, EdgeRefusal::CutCorner(Length::mm(4.1)))
    );
    // Touching the side with its round end it cuts the corner off.
    assert_eq!(
        refusal(pd, &[front], set_in(Relief::Round, 3.0)),
        edge_refused(0, EdgeRefusal::CutCorner(Length::mm(4.1)))
    );
}
