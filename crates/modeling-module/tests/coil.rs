// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::coil::{Coil, CoilChange, CoilSection, CoilSize};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::revolve::Revolve;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::placement::Placement;
use modeling_module::step_error::{CoilError, ProfileError, ProfileFeature, WalkError};
use modeling_module::topo::name::{NameTag, TopoName};
use module::DataSection;
use nalgebra::{Point3, Vector3};
use occara::shape::{PointState, Shape};
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch, saved_before_joining};

const COIL: u128 = 300;
const FILLET: u128 = 400;
const NEW_PART: &str = "Doesn't touch the body, so this becomes a separate part.";

fn spring(section: CoilSection, size: CoilSize) -> Coil {
    Coil {
        axis: Some(Axis::world(WorldAxis::Z)),
        diameter: 20.0,
        revolutions: 3.0,
        size,
        section,
        section_size: 2.0,
        mode: ExtrudeMode::NewBody,
        profile: None,
    }
}

fn built_coil(coil: Coil) -> (PersistentData, BuiltModel) {
    let mut pd = PersistentData::default();
    add(&mut pd, COIL, ModelingOperation::Coil(coil));
    let built = pd.build();
    (pd, built)
}

fn coil_errors(coil: Coil) -> Vec<WalkError> {
    built_coil(coil)
        .1
        .errors
        .into_iter()
        .map(|e| e.error)
        .collect()
}

#[test]
fn a_spring_is_one_body() {
    let (_, built) = built_coil(spring(CoilSection::Circle, CoilSize::Pitch { pitch: 5.0 }));
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 1);
}

#[test]
fn a_long_thin_coil_shows_and_exports_with_few_triangles_close_to_its_surface() {
    let (diameter, pitch) = (1000.0, 5.0);
    let coil = Coil {
        diameter,
        revolutions: 5.0,
        ..spring(CoilSection::Circle, CoilSize::Pitch { pitch })
    };
    let shown = built_coil(coil).1.shape;
    let deflection = modeling_module::VIEW_DEFLECTION;
    let exported = shown.deep_copy().expect("it copies");
    shown.triangulate_bounded(deflection).expect("it meshes");
    let planned = exported.triangulate_exact(deflection, 1e6);
    let planned = planned.expect("it meshes").expect("it has few points").all;
    for shape in [shown, exported] {
        let mesh = shape.mesh_mapped(deflection).expect("it meshes");
        let count = mesh.indices().len() / 3;
        assert!((50_000..300_000).contains(&count), "{count}");
        assert!(
            (planned / count as f64 - 1.0).abs() < 0.1,
            "{planned}, {count}"
        );
        for corners in mesh.indices().as_chunks::<3>().0 {
            let [x, y, z] = [0, 1, 2]
                .map(|k| corners.iter().map(|&i| mesh.vertices()[i][k]).sum::<f64>() / 3.0);
            // How far the middle lies from the nearest turn of the helix in the plane through the axis.
            let turned = y.atan2(x) / (2.0 * PI);
            let along = (z / pitch - turned) - (z / pitch - turned).round();
            let away = (x.hypot(y) - diameter / 2.0).hypot(along * pitch);
            let end = away < 0.99 && (x.abs() < 1e-3 || y.abs() < 1e-3);
            assert!(
                end || (away - 1.0).abs() < 1.1 * deflection,
                "{away} at {x} {y} {z}"
            );
        }
    }
}

#[test]
fn a_cut_through_all_of_a_large_coil_makes_few_triangles() {
    let mut pd = PersistentData::default();
    let coil = Coil {
        diameter: 300.0,
        revolutions: 5.0,
        ..spring(CoilSection::Circle, CoilSize::Pitch { pitch: 5.0 })
    };
    add(&mut pd, COIL, ModelingOperation::Coil(coil));
    let whole = pd.build().shape.volume();
    let plane = SketchPlane::World(Plane::XY);
    let across = rect_sketch(plane, 700, (146.0, -4.0), (154.0, 4.0));
    add(&mut pd, 500, ModelingOperation::Sketch(across));
    let cut = Extrude {
        extent: ExtrudeExtent::ThroughAll,
        picked_mode: Some(ExtrudeMode::Subtract),
        sketch_id: Uuid::from_u128(500),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    add(&mut pd, 501, ModelingOperation::Extrude(cut));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.volume() < whole - 1.0);
    let made = built
        .shape
        .faces()
        .map(|f| f.triangle_count())
        .sum::<usize>();
    assert!(made < 300_000, "{made}");
}

#[test]
fn a_coil_given_by_height_is_the_coil_given_by_its_pitch() {
    let by_pitch = built_coil(spring(CoilSection::Square, CoilSize::Pitch { pitch: 5.0 })).1;
    let by_height = built_coil(spring(
        CoilSection::Square,
        CoilSize::Height { height: 15.0 },
    ))
    .1;
    let bounds = |built: &BuiltModel| built.shape.bounding_box().unwrap();
    let ((a_min, a_max), (b_min, b_max)) = (bounds(&by_pitch), bounds(&by_height));
    for (a, b) in a_min.iter().chain(&a_max).zip(b_min.iter().chain(&b_max)) {
        assert!((a - b).abs() < 1e-6);
    }
    assert!((by_pitch.shape.volume() - by_height.shape.volume()).abs() < 1e-6);
}

#[test]
fn every_coil_face_is_named_by_its_section_side_and_turn() {
    let (_, built) = built_coil(spring(CoilSection::Square, CoilSize::Pitch { pitch: 5.0 }));
    let mut sides: Vec<(u8, u32)> = built
        .shape
        .faces()
        .filter_map(
            |face| match built.names.name_of(&Shape::from_face(&face))?.tag {
                NameTag::CoilSide { side, turn } => Some((side, turn)),
                _ => None,
            },
        )
        .collect();
    sides.sort_unstable();
    let expected: Vec<(u8, u32)> = (0..4)
        .flat_map(|side| (0..3).map(move |turn| (side, turn)))
        .collect();
    assert_eq!(sides, expected);
    let caps = built
        .shape
        .faces()
        .filter(|face| {
            built
                .names
                .name_of(&Shape::from_face(face))
                .is_some_and(|name| matches!(name.tag, NameTag::CoilCap { .. }))
        })
        .count();
    assert_eq!(caps, 2);
}

#[test]
fn a_circle_coil_names_its_one_side_zero_on_every_turn() {
    let (_, built) = built_coil(spring(CoilSection::Circle, CoilSize::Pitch { pitch: 5.0 }));
    let mut sides: Vec<(u8, u32)> = built
        .shape
        .faces()
        .filter_map(
            |face| match built.names.name_of(&Shape::from_face(&face))?.tag {
                NameTag::CoilSide { side, turn } => Some((side, turn)),
                _ => None,
            },
        )
        .collect();
    sides.sort_unstable();
    assert_eq!(sides, vec![(0, 0), (0, 1), (0, 2)]);
}

#[test]
fn a_square_section_keeps_its_outer_side_facing_away_from_the_axis() {
    let (_, built) = built_coil(spring(CoilSection::Square, CoilSize::Pitch { pitch: 5.0 }));
    let outer = built
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .find(|face| {
            built
                .names
                .name_of(face)
                .is_some_and(|name| name.tag == NameTag::CoilSide { side: 0, turn: 1 })
        })
        .expect("the outer side has a face on turn 1");
    let (min, max) = outer.bounding_box().unwrap();
    let reach = min[..2]
        .iter()
        .chain(&max[..2])
        .fold(0.0f64, |m, v| m.max(v.abs()));
    assert!((reach - 11.0).abs() < 1e-3, "{reach}");
}

#[test]
fn a_fillet_on_a_square_coil_edge_survives_a_pitch_edit() {
    let (mut pd, built) = built_coil(spring(CoilSection::Square, CoilSize::Pitch { pitch: 5.0 }));
    let side = |side, turn| TopoName {
        step: Uuid::from_u128(COIL),
        kind: modeling_module::topo::name::SubshapeKind::Face,
        tag: NameTag::CoilSide { side, turn },
        parents: vec![],
    };
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            built.names.name_of(e).is_some_and(|name| {
                name.parents.contains(&side(0, 1)) && name.parents.contains(&side(3, 1))
            })
        })
        .expect("the outer and the end side meet at an edge on turn 1");
    let reference = built.names.reference(&edge, &built.shape).unwrap();
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet::new(0.3, FilletTarget::Edges(vec![reference]))),
    );
    let filleted = pd.build();
    assert!(filleted.errors.is_empty(), "{:?}", filleted.errors);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(COIL),
        change: ModelingChange::Coil(CoilChange::SetSize(CoilSize::Pitch { pitch: 7.0 })),
    });
    let edited = pd.build();
    assert!(edited.errors.is_empty(), "{:?}", edited.errors);
    assert!(edited.warnings.is_empty(), "{:?}", edited.warnings);
    assert!(edited.shape.volume() < edited_volume_without_fillet(&pd));
}

/// The volume of the model with the fillet step suppressed.
fn edited_volume_without_fillet(pd: &PersistentData) -> f64 {
    let mut without = pd.clone();
    without.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(FILLET),
        suppressed: true,
    });
    without.build().shape.volume()
}

#[test]
fn a_coil_about_a_cylindrical_face_starts_at_the_face_end() {
    let mut pd = PersistentData::default();
    // A shaft of radius 5 from z 3 to 13, revolved about Z from a rectangle on XZ.
    add(
        &mut pd,
        100,
        ModelingOperation::Sketch(rect_sketch(
            modeling_module::operation::sketch::SketchPlane::World(
                modeling_module::operation::sketch::Plane::XZ,
            ),
            1000,
            (0.0, 3.0),
            (5.0, 13.0),
        )),
    );
    add(
        &mut pd,
        200,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(100),
            axis: Some(Axis::world(WorldAxis::Z)),
            regions: RegionSelection::All,
            ..Revolve::default()
        }),
    );
    let shaft = pd.build();
    let wall = shaft
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .find(|face| {
            face.as_face()
                .is_some_and(|f| f.surface().as_plane().is_none())
        })
        .expect("the shaft has a round wall");
    let reference = shaft.names.reference(&wall, &shaft.shape).unwrap();
    add(
        &mut pd,
        COIL,
        ModelingOperation::Coil(Coil {
            axis: Some(Axis::picked(AxisRef::Face(Box::new(reference)))),
            diameter: 10.0,
            revolutions: 2.0,
            size: CoilSize::Pitch { pitch: 4.0 },
            section: CoilSection::Circle,
            section_size: 1.0,
            mode: ExtrudeMode::Subtract,
            profile: None,
        }),
    );
    let cut = pd.build();
    assert!(cut.errors.is_empty(), "{:?}", cut.errors);
    let removed = shaft.shape.volume() - cut.shape.volume();
    assert!(removed > 0.0);
    // Starting at the face's end, z 3, the last section's cap sits two pitches higher.
    let end = cut
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .find(|face| {
            cut.names.name_of(face).is_some_and(|name| {
                name.tag
                    == NameTag::CoilCap {
                        side: modeling_module::topo::name::CapSide::End,
                    }
            })
        })
        .expect("the groove ends in its cap");
    let center = end.as_face().and_then(|f| f.centroid()).unwrap();
    assert!((center.z() - 11.0).abs() < 0.2, "{}", center.z());
}

/// A circle of `radius` around the origin of XY.
fn circle_sketch(radius: f64) -> Sketch {
    Sketch {
        points: vec![(
            Uuid::from_u128(1),
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(2),
            SketchEntity::Circle {
                center: Uuid::from_u128(1),
                radius,
            },
        )],
        ..rect_sketch(SketchPlane::World(Plane::XY), 1, (0.0, 0.0), (1.0, 1.0))
    }
}

fn extrude(
    pd: &mut PersistentData,
    id: u128,
    sketch: Sketch,
    extent: ExtrudeExtent,
    mode: ExtrudeMode,
) {
    add(pd, id - 100, ModelingOperation::Sketch(sketch));
    add(
        pd,
        id,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(id - 100),
            extent,
            picked_mode: Some(mode),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
}

/// A shaft of `radius` extruded `depth` up from a circle around the origin of XY.
fn shaft(radius: f64, depth: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    extrude(
        &mut pd,
        200,
        circle_sketch(radius),
        ExtrudeExtent::Blind { depth },
        ExtrudeMode::Add,
    );
    pd
}

/// A tube 30 mm long, 10 mm across with a bore 6 mm across.
fn tube() -> PersistentData {
    let mut pd = shaft(5.0, 30.0);
    extrude(
        &mut pd,
        220,
        circle_sketch(3.0),
        ExtrudeExtent::ThroughAll,
        ExtrudeMode::Subtract,
    );
    pd
}

/// Turns the body of `pd` by `rotation_deg` about the origin.
fn turn_body(pd: &mut PersistentData, rotation_deg: [f64; 3]) {
    let body = pd.build().bodies[0].id.clone();
    add(
        pd,
        250,
        ModelingOperation::Move(MoveBody {
            body: Some(body),
            pivot: [0.0; 3],
            placement: Placement {
                translation: [0.0; 3],
                rotation_deg,
            },
            align: None,
        }),
    );
}

/// The axis of the round wall of the model in `pd`.
fn wall_axis(pd: &PersistentData) -> Axis {
    let built = pd.build();
    let wall = built
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .find(|face| {
            face.as_face()
                .is_some_and(|f| f.surface().as_plane().is_none())
        })
        .expect("the shaft has a round wall");
    Axis::picked(AxisRef::Face(Box::new(
        built.names.reference(&wall, &built.shape).unwrap(),
    )))
}

/// A coil about `axis` of `diameter` and `section_size` over 5 turns, a pitch of a quarter of the diameter.
fn coil_about(axis: Axis, diameter: f64, section_size: f64, mode: ExtrudeMode) -> Coil {
    Coil {
        axis: Some(axis),
        diameter,
        revolutions: 5.0,
        size: CoilSize::Pitch {
            pitch: diameter / 4.0,
        },
        section: CoilSection::Circle,
        section_size,
        mode,
        profile: None,
    }
}

/// How much the coil changed the volume of `pd`, as a share of the coil's own volume, checking it leaves one valid body.
fn share_of_tube(mut pd: PersistentData, coil: Coil) -> f64 {
    let before = pd.build().shape.volume();
    let tube = PI * (coil.section_size / 2.0).powi(2) * PI * coil.diameter * coil.revolutions;
    add(&mut pd, COIL, ModelingOperation::Coil(coil));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!(built.shape.is_valid());
    assert_eq!(built.shape.solids().len(), 1);
    (built.shape.volume() - before).abs() / tube
}

#[test]
fn a_coil_wrapping_a_shaft_on_its_surface_cuts_a_groove() {
    let mut coil = spring(CoilSection::Circle, CoilSize::Pitch { pitch: 5.0 });
    coil.mode = ExtrudeMode::Subtract;
    // The section's center runs on the shaft's surface, so about half of the coil lies inside.
    let removed = share_of_tube(shaft(10.0, 40.0), coil);
    assert!((0.4..0.6).contains(&removed), "{removed}");
}

#[test]
fn a_coil_wrapped_on_a_6_mm_shaft_from_its_wall_cuts_and_adds_half_its_tube() {
    for mode in [ExtrudeMode::Subtract, ExtrudeMode::Add] {
        let pd = shaft(3.0, 30.0);
        let coil = coil_about(wall_axis(&pd), 6.0, 0.6, mode);
        let changed = share_of_tube(pd, coil);
        assert!((0.4..0.6).contains(&changed), "{mode:?}: {changed}");
    }
}

#[test]
fn a_coil_wrapped_on_a_tilted_shaft_from_its_wall_cuts_half_its_tube() {
    let mut pd = shaft(10.0, 40.0);
    turn_body(&mut pd, [0.0, 30.0, 0.0]);
    let coil = coil_about(wall_axis(&pd), 20.0, 2.0, ExtrudeMode::Subtract);
    let removed = share_of_tube(pd, coil);
    assert!((0.4..0.6).contains(&removed), "{removed}");
}

#[test]
fn a_coil_touching_a_shaft_wall_from_inside_cuts_its_whole_tube() {
    let pd = shaft(3.0, 30.0);
    let coil = coil_about(wall_axis(&pd), 5.4, 0.6, ExtrudeMode::Subtract);
    let removed = share_of_tube(pd, coil);
    assert!(removed > 0.9, "{removed}");
}

#[test]
fn a_coil_half_inside_a_bore_wall_cuts_and_adds_half_its_tube() {
    for mode in [ExtrudeMode::Subtract, ExtrudeMode::Add] {
        let coil = coil_about(Axis::world(WorldAxis::Z), 6.0, 0.6, mode);
        let changed = share_of_tube(tube(), coil);
        assert!((0.4..0.6).contains(&changed), "{mode:?}: {changed}");
    }
}

#[test]
fn an_add_coil_inside_a_shaft_joins_it_by_the_start_it_sticks_out() {
    let pd = shaft(3.0, 30.0);
    let coil = Coil {
        size: CoilSize::Pitch { pitch: 1.5 },
        ..coil_about(Axis::world(WorldAxis::Z), 5.0, 0.6, ExtrudeMode::Add)
    };
    // Only the half of the first section below the shaft's end lies outside it.
    let added = share_of_tube(pd, coil);
    assert!(added < 0.05, "{added}");
}

#[test]
fn a_spring_clear_of_a_shaft_stays_a_separate_part() {
    let mut pd = shaft(3.0, 30.0);
    add(
        &mut pd,
        COIL,
        ModelingOperation::Coil(coil_about(
            Axis::world(WorldAxis::Z),
            8.0,
            0.6,
            ExtrudeMode::Add,
        )),
    );
    let built = pd.build();
    let notes: Vec<&str> = built.notes.iter().map(|n| n.message.as_str()).collect();
    assert_eq!(notes, [NEW_PART]);
    assert_eq!(built.shape.solids().len(), 2);
}

#[test]
fn a_coil_about_an_edge_of_a_box_extruded_downward_starts_on_the_box() {
    let mut pd = PersistentData::default();
    extrude(
        &mut pd,
        200,
        rect_sketch(
            SketchPlane::World(Plane::XY),
            10,
            (-10.0, -10.0),
            (10.0, 10.0),
        ),
        ExtrudeExtent::Blind { depth: -20.0 },
        ExtrudeMode::Add,
    );
    let built = pd.build();
    let upright: Vec<Shape> = built
        .shape
        .edges()
        .map(|edge| Shape::from_edge(&edge))
        .filter(|edge| {
            let (a, b) = edge.as_edge().and_then(|e| e.endpoints()).unwrap();
            (a.point().z() - b.point().z()).abs() > 10.0
        })
        .collect();
    assert_eq!(upright.len(), 4);
    for edge in upright {
        let axis = Axis::picked(AxisRef::Edge(Box::new(
            built.names.reference(&edge, &built.shape).unwrap(),
        )));
        let coil = Coil {
            revolutions: 3.0,
            size: CoilSize::Pitch { pitch: 2.0 },
            ..coil_about(axis, 4.0, 0.5, ExtrudeMode::Subtract)
        };
        // A quarter of a coil about a corner edge lies inside the box.
        let removed = share_of_tube(pd.clone(), coil);
        assert!((0.2..0.3).contains(&removed), "{removed}");
    }
}

#[test]
fn a_circle_coil_keeps_its_seam_on_the_outside() {
    let (_, built) = built_coil(spring(CoilSection::Circle, CoilSize::Pitch { pitch: 5.0 }));
    // A shaft of the coil's diameter cuts the section through its points along the axis, away from the seam.
    for vertex in built.shape.vertices() {
        let p = vertex.point();
        let radius = p.x().hypot(p.y());
        assert!((radius - 11.0).abs() < 1e-6, "{radius}");
    }
}

#[test]
fn every_sample_of_a_coil_lies_inside_it() {
    for section in [CoilSection::Circle, CoilSection::Square] {
        let coil = spring(section, CoilSize::Pitch { pitch: 5.0 });
        let samples = coil.samples(Point3::origin(), Vector3::z(), Vector3::x(), 384);
        assert!(!samples.is_empty(), "{section:?} has no samples");
        let points: Vec<[f64; 3]> = samples.iter().map(|(p, _)| [p.x, p.y, p.z]).collect();
        let (_, built) = built_coil(coil);
        let states = built.shape.classify_points(&points, 1e-7).unwrap();
        assert_eq!(states.len(), samples.len());
        assert!(
            states.iter().all(|state| *state == PointState::Inside),
            "{section:?}"
        );
    }
}

/// The tube with a bar 0.9 by 1 inside its bore as a body of its own, 0.057 clear of the bore's wall.
fn tube_and_bar() -> PersistentData {
    let mut pd = tube();
    extrude(
        &mut pd,
        240,
        rect_sketch(SketchPlane::World(Plane::XY), 10, (2.0, -0.5), (2.9, 0.5)),
        ExtrudeExtent::Blind { depth: 30.0 },
        ExtrudeMode::NewBody,
    );
    pd
}

#[test]
fn a_bore_coil_running_past_the_tube_end_never_claims_to_change_nothing() {
    for mode in [ExtrudeMode::Add, ExtrudeMode::Subtract] {
        let mut pd = tube();
        let before = pd.build().shape.volume();
        let coil = Coil {
            revolutions: 25.0,
            size: CoilSize::Pitch { pitch: 1.5 },
            ..coil_about(Axis::world(WorldAxis::Z), 6.0, 0.6, mode)
        };
        add(&mut pd, COIL, ModelingOperation::Coil(coil));
        let built = pd.build();
        let failed = built
            .errors
            .iter()
            .map(|e| &e.error)
            .eq([&WalkError::Profile(ProfileError::Boolean(
                ProfileFeature::Coil,
            ))]);
        assert!(
            failed || (built.shape.volume() - before).abs() > 1.0,
            "{mode:?}: {:?}",
            built.errors
        );
        assert!(built.warnings.is_empty(), "{mode:?}: {:?}", built.warnings);
    }
}

/// The share of a coil's round tube around Z, 2 mm thick and 20 mm across, that lies past a plane 9 mm from the axis.
fn share_past_9_mm() -> f64 {
    let (mut past, mut whole) = (0.0, 0.0);
    for ring in 0..200 {
        let from_middle = ((f64::from(ring) + 0.5) / 200.0).sqrt();
        for spoke in 0..200 {
            let around = (f64::from(spoke) + 0.5) / 200.0 * 2.0 * PI;
            let radius = from_middle.mul_add(around.cos(), 10.0);
            past += radius * (9.0 / radius).min(1.0).acos() / PI;
            whole += radius;
        }
    }
    past / whole
}

/// Cut across its wire, a coil has a volume the kernel's fixed points per face miss by a percent.
#[test]
fn a_coil_that_barely_sticks_out_of_a_block_joins_and_cuts_it() {
    let mut block = PersistentData::default();
    extrude(
        &mut block,
        200,
        rect_sketch(
            SketchPlane::World(Plane::XY),
            10,
            (-30.0, -9.0),
            (30.0, 30.0),
        ),
        ExtrudeExtent::Symmetric { depth: 60.0 },
        ExtrudeMode::Add,
    );
    let before = block.build().shape.volume();
    let past = share_past_9_mm();
    for (revolutions, mode, expected) in [
        (3.0, ExtrudeMode::Add, past),
        (1.0, ExtrudeMode::Add, past),
        (3.0, ExtrudeMode::Subtract, past - 1.0),
        (1.0, ExtrudeMode::Subtract, past - 1.0),
    ] {
        let mut pd = block.clone();
        let coil = Coil {
            revolutions,
            mode,
            ..spring(CoilSection::Circle, CoilSize::Pitch { pitch: 5.0 })
        };
        add(&mut pd, COIL, ModelingOperation::Coil(coil));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{mode:?}: {:?}", built.errors);
        assert!(built.warnings.is_empty(), "{mode:?}: {:?}", built.warnings);
        assert!(built.shape.is_valid());
        let tube = 2.0 * PI * PI * 10.0 * revolutions;
        let share = (built.shape.measures().unwrap().volume - before) / tube;
        assert!((share - expected).abs() < 1e-4, "{mode:?}: {share}");
    }
}

#[test]
fn a_coil_in_a_tube_wall_adds_only_its_start_below_the_tube() {
    let mut pd = tube();
    let before = pd.build().shape.volume();
    let coil = Coil {
        size: CoilSize::Pitch { pitch: 1.5 },
        ..coil_about(Axis::world(WorldAxis::Z), 8.0, 1.0, ExtrudeMode::Add)
    };
    add(&mut pd, COIL, ModelingOperation::Coil(coil));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    // Each point of the section's lower half turns until it reaches the tube's end.
    let below = 4.0 * 2.0 / 3.0 * 0.5f64.powi(3) / (1.5 / (2.0 * PI));
    let added = built.shape.measures().unwrap().volume - before;
    assert!((added - below).abs() < 1e-4, "{added}, not {below}");
}

#[test]
fn a_square_coil_cuts_the_share_inside_a_rod() {
    // The rod reaches past both ends, including the half section below the sketch.
    let mut pd = PersistentData::default();
    extrude(
        &mut pd,
        200,
        circle_sketch(3.0),
        ExtrudeExtent::Symmetric { depth: 30.0 },
        ExtrudeMode::Add,
    );
    let before = pd.build().shape.volume();
    let coil = square_coil(6.0, 1.5, 5.0, ExtrudeMode::Subtract);
    add(&mut pd, COIL, ModelingOperation::Coil(coil));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // Each radial strip sweeps a volume proportional to its radius.
    let (inner, rod, outer) = (2.7_f64, 3.0_f64, 3.3_f64);
    let expected = (rod.powi(2) - inner.powi(2)) / (outer.powi(2) - inner.powi(2));
    let whole = 0.6 * 0.6 * PI * 6.0 * 5.0;
    let removed = (before - built.shape.measures().unwrap().volume) / whole;
    assert!((removed - expected).abs() < 1e-4, "{removed} vs {expected}");
}

#[test]
fn a_square_spring_touching_a_rod_joins_it_as_one_valid_body() {
    let mut pd = shaft(3.0, 30.0);
    let coil = Coil {
        section: CoilSection::Square,
        size: CoilSize::Pitch { pitch: 1.5 },
        ..coil_about(Axis::world(WorldAxis::Z), 6.6, 0.6, ExtrudeMode::Add)
    };
    add(&mut pd, COIL, ModelingOperation::Coil(coil));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.shape.solids().len(), 1);
    assert!(built.shape.is_valid());
}

#[test]
fn a_coil_reaching_a_tube_and_a_bar_in_its_bore_changes_both() {
    for mode in [ExtrudeMode::Add, ExtrudeMode::Subtract] {
        let coil = coil_about(Axis::world(WorldAxis::Z), 6.0, 0.6, mode);
        let mut pd = tube_and_bar();
        let before = pd.build().shape.volume();
        let tube = PI * 0.3f64.powi(2) * PI * 6.0 * 5.0;
        add(&mut pd, COIL, ModelingOperation::Coil(coil));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{mode:?}: {:?}", built.errors);
        assert!(built.shape.is_valid());
        // Half the coil lies in the tube's wall and a little more in the bar.
        let changed = (built.shape.volume() - before).abs() / tube;
        assert!((0.4..0.6).contains(&changed), "{mode:?}: {changed}");
    }
}

#[test]
fn a_circle_coil_touching_a_cylinder_along_a_line_fails_cleanly_or_is_right() {
    // A spring around a rod adds all of itself and cuts nothing, and a coil inside a tube's wall touching its bore cuts all of itself.
    for (body, mode, share) in [
        (shaft(3.0, 30.0), ExtrudeMode::Add, 1.0),
        (shaft(3.0, 30.0), ExtrudeMode::Subtract, 0.0),
        (tube(), ExtrudeMode::Subtract, -1.0),
    ] {
        let mut pd = body;
        let before = pd.build().shape.volume();
        let coil = Coil {
            size: CoilSize::Pitch { pitch: 1.5 },
            ..coil_about(Axis::world(WorldAxis::Z), 6.6, 0.6, mode)
        };
        let tool = PI * 0.3_f64.powi(2) * PI * coil.diameter * coil.revolutions;
        add(&mut pd, COIL, ModelingOperation::Coil(coil));
        let built = pd.build();
        let errors: Vec<WalkError> = built.errors.into_iter().map(|e| e.error).collect();
        let failed = errors
            == [WalkError::Profile(ProfileError::Boolean(
                ProfileFeature::Coil,
            ))];
        let changed = built.shape.volume() - before;
        let right = errors.is_empty()
            && built.shape.is_valid()
            && (changed - share * tool).abs() < 0.01 * tool;
        assert!(failed || right, "{mode:?}: {changed} {errors:?}");
    }
}

#[test]
fn switching_size_by_drops_the_expression_of_the_number_no_longer_typed() {
    let (mut pd, _) = built_coil(spring(CoilSection::Circle, CoilSize::Pitch { pitch: 5.0 }));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "p", "7 mm",
    )));
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(COIL),
        input: Input::Number(Number::Pitch),
        expression: Some(Expression::new("p", Units::default())),
        settled: None,
    });
    let set_size = |pd: &mut PersistentData, size| {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(COIL),
            change: ModelingChange::Coil(CoilChange::SetSize(size)),
        });
    };
    set_size(&mut pd, CoilSize::Height { height: 35.0 });
    set_size(&mut pd, CoilSize::Pitch { pitch: 7.0 });
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "p", "9 mm",
    )));
    assert!(pd.steps()[0].expressions.is_empty());
    let top = pd.build().shape.bounding_box().unwrap().1[2];
    // Three turns of the typed pitch 7, and half the section above the last one.
    assert!((top - 22.0).abs() < 0.1, "{top}");
}

#[test]
fn a_section_reaching_the_axis_fails_naming_the_diameter() {
    let mut coil = spring(CoilSection::Circle, CoilSize::Pitch { pitch: 5.0 });
    coil.diameter = 2.0;
    assert_eq!(
        coil_errors(coil),
        vec![WalkError::Coil(CoilError::ReachesAxis)]
    );
}

#[test]
fn overlapping_turns_fail_naming_the_numbers_the_user_gave() {
    let by_pitch = spring(CoilSection::Square, CoilSize::Pitch { pitch: 2.0 });
    assert_eq!(
        coil_errors(by_pitch),
        vec![WalkError::Coil(CoilError::TurnsOverlap)]
    );
    let by_height = spring(CoilSection::Square, CoilSize::Height { height: 6.0 });
    assert_eq!(
        coil_errors(by_height),
        vec![WalkError::Coil(CoilError::TurnsOverlapByHeight)]
    );
}

/// A shaft 5 mm in radius up to `step` and 4 mm in radius from there to 30 mm.
fn stepped_shaft(step: f64) -> PersistentData {
    let mut pd = shaft(5.0, step);
    extrude(
        &mut pd,
        220,
        circle_sketch(4.0),
        ExtrudeExtent::Blind { depth: 30.0 },
        ExtrudeMode::Add,
    );
    pd
}

/// A box 6 mm square and 30 mm tall, and the axis of its upright edge at x = y = 3.
fn box_and_edge_axis() -> (PersistentData, Axis) {
    let mut pd = PersistentData::default();
    extrude(
        &mut pd,
        200,
        rect_sketch(SketchPlane::World(Plane::XY), 10, (-3.0, -3.0), (3.0, 3.0)),
        ExtrudeExtent::Blind { depth: 30.0 },
        ExtrudeMode::Add,
    );
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .map(|edge| Shape::from_edge(&edge))
        .find(|edge| {
            let (a, b) = edge.as_edge().and_then(|e| e.endpoints()).unwrap();
            [a, b].iter().all(|end| {
                (end.point().x() - 3.0).abs() < 1e-9 && (end.point().y() - 3.0).abs() < 1e-9
            })
        })
        .expect("the box has an upright edge at x = y = 3");
    let axis = Axis::picked(AxisRef::Edge(Box::new(
        built.names.reference(&edge, &built.shape).unwrap(),
    )));
    (pd, axis)
}

/// Two bars 30 mm tall touching along x = 0, the second a body of its own.
fn touching_bars() -> PersistentData {
    let mut pd = PersistentData::default();
    for (id, x0, mode) in [
        (200, -3.0, ExtrudeMode::Add),
        (210, 0.0, ExtrudeMode::NewBody),
    ] {
        extrude(
            &mut pd,
            id,
            rect_sketch(
                SketchPlane::World(Plane::XY),
                id - 190,
                (x0, -3.0),
                (x0 + 3.0, 3.0),
            ),
            ExtrudeExtent::Blind { depth: 30.0 },
            mode,
        );
    }
    pd
}

/// The touching bars joined into one solid by a bar across both, keeping the faces they touch by inside it.
fn joined_bars() -> PersistentData {
    let mut pd = touching_bars();
    extrude(
        &mut pd,
        220,
        rect_sketch(SketchPlane::World(Plane::XY), 30, (-1.0, -1.0), (1.0, 1.0)),
        ExtrudeExtent::Blind { depth: 40.0 },
        ExtrudeMode::Add,
    );
    pd
}

/// A plate whose top face is where a coil's section about the Z axis, 0.6 mm across, reaches lowest.
fn plate_under_coil() -> PersistentData {
    let mut pd = PersistentData::default();
    extrude(
        &mut pd,
        200,
        rect_sketch(
            SketchPlane::World(Plane::XZ),
            10,
            (-10.0, -5.0),
            (10.0, -0.3),
        ),
        ExtrudeExtent::Symmetric { depth: 30.0 },
        ExtrudeMode::Add,
    );
    pd
}

/// A square coil 0.6 mm across about the Z axis.
fn square_coil(diameter: f64, pitch: f64, revolutions: f64, mode: ExtrudeMode) -> Coil {
    Coil {
        section: CoilSection::Square,
        revolutions,
        size: CoilSize::Pitch { pitch },
        ..coil_about(Axis::world(WorldAxis::Z), diameter, 0.6, mode)
    }
}

#[test]
fn coils_the_plain_boolean_builds_right_keep_their_faces_names_volume_and_notes() {
    let (box_pd, edge_axis) = box_and_edge_axis();
    let box_coil = Coil {
        revolutions: 20.0,
        size: CoilSize::Pitch { pitch: 1.5 },
        ..coil_about(edge_axis, 2.0, 1.0, ExtrudeMode::Subtract)
    };
    // The face and edge counts, a hash of the names, the change of volume and the notes each case builds with.
    // Coils flush with the body are left out, since the plain booleans build them differently on each platform.
    let cases = [
        // A coil about a box edge, flush with nothing.
        (
            box_pd.clone(),
            box_coil,
            (26, 75, 0x8d93_cd83_bbdb_623c_u64, -24.661_935, vec![]),
        ),
        // A cut into a solid with faces inside it from an earlier step.
        (
            joined_bars(),
            square_coil(8.0, 1.5, 5.0, ExtrudeMode::Subtract),
            (77, 221, 0xd264_2d5c_2822_db1c, -3.694_428, vec![]),
        ),
        // A coil joining two bodies that touch each other.
        (
            touching_bars(),
            square_coil(8.0, 1.5, 5.0, ExtrudeMode::Add),
            (53, 245, 0xc6c5_bbe6_f40b_2f1b, 41.544_584, vec![]),
        ),
        // A spring resting on a plate, which touches it only along a line.
        (
            plate_under_coil(),
            square_coil(8.0, 2.0, 5.0, ExtrudeMode::Add),
            (28, 56, 0xef09_fba7_7982_3502, 45.239_012, vec![NEW_PART]),
        ),
        // A spring around the box, which touches it only along its four upright edges.
        (
            box_pd,
            square_coil(2.0 * 18f64.sqrt() + 0.6, 1.5, 5.0, ExtrudeMode::Add),
            (28, 56, 0xb96b_33a9_c415_c28b, 51.376_144, vec![NEW_PART]),
        ),
    ];
    for (i, (mut pd, coil, (faces, edges, names, change, notes))) in cases.into_iter().enumerate() {
        let before = pd.build().shape.volume();
        add(&mut pd, COIL, ModelingOperation::Coil(coil));
        let built = saved_before_joining(&pd).build();
        assert!(built.errors.is_empty(), "{i}: {:?}", built.errors);
        let mut all: Vec<String> = built
            .shape
            .faces()
            .map(|face| Shape::from_face(&face))
            .chain(built.shape.edges().map(|edge| Shape::from_edge(&edge)))
            .map(|sub| serde_json::to_string(&built.names.name_of(&sub)).unwrap())
            .collect();
        all.sort();
        // FNV-1a, which stays the same on every platform and Rust version.
        let hash = all
            .iter()
            .flat_map(|name| name.bytes().chain(*b"\n"))
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        assert!(built.warnings.is_empty(), "{i}: {:?}", built.warnings);
        let messages: Vec<&str> = built.notes.iter().map(|n| n.message.as_str()).collect();
        let changed = built.shape.volume() - before;
        assert_eq!(
            (
                built.shape.faces().count(),
                built.shape.edges().count(),
                hash,
                messages
            ),
            (faces, edges, names, notes),
            "{i}"
        );
        assert!((changed - change).abs() < 1e-5, "{i}: {changed}");
    }
}

#[test]
fn a_new_coil_joining_two_touching_bars_leaves_no_wall_between_them() {
    let mut pd = touching_bars();
    let before = pd.build().shape.volume();
    let coil = square_coil(8.0, 1.5, 5.0, ExtrudeMode::Add);
    add(&mut pd, COIL, ModelingOperation::Coil(coil));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.shape.solids().len(), 1);
    assert!(!built.shape.has_two_sided_face(2.5e-5));
    let changed = built.shape.volume() - before;
    assert!((changed - 41.544_584).abs() < 1e-5, "{changed}");
}

#[test]
fn a_square_coil_flush_with_a_short_collar_cuts_an_open_groove() {
    let mut pd = stepped_shaft(2.0);
    add(
        &mut pd,
        COIL,
        ModelingOperation::Coil(square_coil(9.4, 2.0, 16.0, ExtrudeMode::Subtract)),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(!built.shape.has_two_sided_face(2.5e-5));
}
