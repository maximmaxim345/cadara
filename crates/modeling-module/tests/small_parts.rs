//! End-to-end regressions over small real-world parts. Each model builds
//! clean, has a mass checked against the analytic value, and keeps a picked
//! downstream reference alive across an upstream sketch edit.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    compute_regions, Plane, PlaneFrame, Point2D, ResolvedFrame, Sketch, SketchChange, SketchEntity,
    SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::RegionRef;
use modeling_module::topo::name::{NameTag, RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::{FRAC_PI_4, PI, TAU};
use uuid::Uuid;

mod common;
use common::add;

fn rect_sketch(plane: SketchPlane, id_base: u128, corners: [(f64, f64); 4]) -> Sketch {
    Sketch {
        plane,
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(id_base + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(id_base + 10 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(id_base + i),
                        end: Uuid::from_u128(id_base + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
    }
}

fn extrude(sketch: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent,
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
    })
}

/// Reference to the first live face of `step` whose tag matches.
fn face_ref(built: &BuiltModel, step: u128, matches_tag: impl Fn(&NameTag) -> bool) -> TopoRef {
    built
        .shape
        .faces()
        .find_map(|f| {
            let sub = Shape::from_face(&f);
            let name = built.names.name_of(&sub)?;
            (name.step == Uuid::from_u128(step) && matches_tag(&name.tag)).then(|| TopoRef {
                name: name.clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&sub),
                adjacency: vec![],
            })
        })
        .expect("the model has a face with the wanted tag")
}

/// Reference to the first live edge of `step` whose tag matches.
fn edge_ref(built: &BuiltModel, step: u128, matches_tag: impl Fn(&NameTag) -> bool) -> TopoRef {
    built
        .shape
        .edges()
        .find_map(|e| {
            let sub = Shape::from_edge(&e);
            let name = built.names.name_of(&sub)?;
            (name.step == Uuid::from_u128(step) && matches_tag(&name.tag)).then(|| TopoRef {
                name: name.clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&sub),
                adjacency: vec![],
            })
        })
        .expect("the model has an edge with the wanted tag")
}

fn move_point(pd: &mut PersistentData, sketch: u128, point: u128, x: f64, y: f64) {
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(sketch),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(point),
            pos: Point2D::new(x, y),
        }),
    });
}

fn assert_mass(built: &BuiltModel, expected: f64, tolerance: f64) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(
        (built.shape.volume() - expected).abs() < tolerance,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

/// 3 x 2 x 0.2 plate, one counterbored hole patterned into a 2 x 2 grid,
/// chamfered top rim.
fn mounting_plate() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        100,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            10,
            [(0.0, 0.0), (3.0, 0.0), (3.0, 2.0), (0.0, 2.0)],
        )),
    );
    add(
        &mut pd,
        200,
        extrude(100, ExtrudeExtent::Blind { depth: 0.2 }, ExtrudeMode::Add),
    );
    add(
        &mut pd,
        300,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.5, 0.5)],
            kind: HoleKind::Counterbore {
                diameter: 0.2,
                bore_diameter: 0.3,
                bore_depth: 0.05,
            },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
        }),
    );
    add(
        &mut pd,
        400,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(300)]),
            direction: Axis::world(WorldAxis::X),
            count: 2,
            spacing: 2.0,
        }),
    );
    add(
        &mut pd,
        500,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(300), Uuid::from_u128(400)]),
            direction: Axis::world(WorldAxis::Y),
            count: 2,
            spacing: 1.0,
        }),
    );
    let built = pd.build();
    let rim_edges: Vec<TopoRef> = (0..4u128)
        .map(|i| {
            edge_ref(&built, 200, |t| {
                matches!(
                    t,
                    NameTag::ExtrudeCapEdge {
                        side: modeling_module::topo::name::CapSide::End,
                        boundary,
                    } if boundary.entity == Uuid::from_u128(20 + i)
                )
            })
        })
        .collect();
    add(
        &mut pd,
        600,
        ModelingOperation::Chamfer(Chamfer {
            distance: 0.05,
            target: ChamferTarget::Edges(rim_edges),
        }),
    );
    pd
}

#[test]
fn mounting_plate_mass_and_hole_ref_survive_resize() {
    let mut pd = mounting_plate();
    let built = pd.build();
    let hole = PI * 0.1 * 0.1 * 0.2 + PI * (0.15 * 0.15 - 0.1 * 0.1) * 0.05;
    let chamfer = 0.5 * 0.05 * 0.05 * 10.0;
    let expected = 4.0f64.mul_add(-hole, 3.0 * 2.0 * 0.2) - chamfer;
    assert_mass(&built, expected, 1e-3);

    let wall = face_ref(&built, 300, |t| matches!(t, NameTag::HoleWall { .. }));
    move_point(&mut pd, 100, 11, 3.5, 0.0);
    move_point(&mut pd, 100, 12, 3.5, 2.0);
    let resized = pd.build();
    assert!(resized.errors.is_empty(), "{:?}", resized.errors);
    assert_eq!(resized.names.resolve(&wall.name).len(), 1);
}

/// Base plate, a wall sketched on its top face, a circular cutout through
/// the wall, one filleted and one chamfered wall top edge.
fn l_bracket() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        100,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            10,
            [(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (0.0, 1.0)],
        )),
    );
    add(
        &mut pd,
        200,
        extrude(100, ExtrudeExtent::Blind { depth: 0.2 }, ExtrudeMode::Add),
    );
    let built = pd.build();
    let top_face = face_ref(&built, 200, |t| {
        matches!(
            t,
            NameTag::ExtrudeCap {
                side: modeling_module::topo::name::CapSide::End,
                ..
            }
        )
    });
    add(
        &mut pd,
        300,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::Face {
                reference: Box::new(top_face),
                frame_hint: PlaneFrame::new([0.0, 0.0, 0.2], [1.0, 0.0, 0.0]),
            },
            40,
            [(0.0, 0.0), (0.2, 0.0), (0.2, 1.0), (0.0, 1.0)],
        )),
    );
    add(
        &mut pd,
        400,
        extrude(300, ExtrudeExtent::Blind { depth: 1.0 }, ExtrudeMode::Add),
    );
    // Circular cutout through the wall, sketched on the YZ plane.
    let mut cut = Sketch {
        plane: SketchPlane::World(Plane::YZ),
        points: vec![(
            Uuid::from_u128(70),
            SketchPoint {
                pos: Point2D::new(0.5, 0.7),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(80),
            SketchEntity::Circle {
                center: Uuid::from_u128(70),
                radius: 0.15,
            },
        )],
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
    };
    cut.construction.clear();
    add(&mut pd, 500, ModelingOperation::Sketch(cut));
    add(
        &mut pd,
        600,
        extrude(500, ExtrudeExtent::ThroughAll, ExtrudeMode::Subtract),
    );
    let built = pd.build();
    let fillet_edge = edge_ref(&built, 400, |t| {
        matches!(
            t,
            NameTag::ExtrudeCapEdge {
                side: modeling_module::topo::name::CapSide::End,
                boundary,
            } if boundary.entity == Uuid::from_u128(53)
        )
    });
    let chamfer_edge = edge_ref(&built, 400, |t| {
        matches!(
            t,
            NameTag::ExtrudeCapEdge {
                side: modeling_module::topo::name::CapSide::End,
                boundary,
            } if boundary.entity == Uuid::from_u128(51)
        )
    });
    add(
        &mut pd,
        700,
        ModelingOperation::Fillet(Fillet {
            radius: 0.05,
            target: FilletTarget::Edges(vec![fillet_edge]),
        }),
    );
    add(
        &mut pd,
        800,
        ModelingOperation::Chamfer(Chamfer {
            distance: 0.05,
            target: ChamferTarget::Edges(vec![chamfer_edge]),
        }),
    );
    pd
}

#[test]
fn l_bracket_mass_and_cutout_ref_survive_resize() {
    let mut pd = l_bracket();
    let built = pd.build();
    let cutout = PI * 0.15 * 0.15 * 0.2;
    let fillet = (1.0 - FRAC_PI_4) * 0.05 * 0.05;
    let chamfer = 0.5 * 0.05 * 0.05;
    let expected = 2.0f64.mul_add(0.2, 0.2) - cutout - fillet - chamfer;
    assert_mass(&built, expected, 1e-3);

    let cut_wall = face_ref(
        &built,
        600,
        |t| matches!(t, NameTag::ExtrudeSide { boundary } if boundary.entity == Uuid::from_u128(80)),
    );
    // Stretch the base along x; the wall and its cutout stay put.
    move_point(&mut pd, 100, 11, 2.5, 0.0);
    move_point(&mut pd, 100, 12, 2.5, 1.0);
    let resized = pd.build();
    assert!(resized.errors.is_empty(), "{:?}", resized.errors);
    assert_eq!(resized.names.resolve(&cut_wall.name).len(), 1);
}

/// Cylinder revolved from a rectangle on the shaft axis, one ring groove,
/// one chamfered end rim.
fn revolved_shaft() -> PersistentData {
    let axis = |id_base: u128| {
        vec![
            (
                Uuid::from_u128(id_base),
                SketchPoint {
                    pos: Point2D::new(0.0, 0.0),
                    fixed: false,
                },
            ),
            (
                Uuid::from_u128(id_base + 1),
                SketchPoint {
                    pos: Point2D::new(0.0, 2.0),
                    fixed: false,
                },
            ),
        ]
    };
    let mut profile = rect_sketch(
        SketchPlane::World(Plane::XZ),
        10,
        [(0.0, 0.0), (0.2, 0.0), (0.2, 2.0), (0.0, 2.0)],
    );
    profile.points.extend(axis(30));
    profile.entities.push((
        Uuid::from_u128(35),
        SketchEntity::Line {
            start: Uuid::from_u128(30),
            end: Uuid::from_u128(31),
        },
    ));
    profile.construction.push(Uuid::from_u128(35));
    let mut groove = rect_sketch(
        SketchPlane::World(Plane::XZ),
        40,
        [(0.15, 0.9), (0.3, 0.9), (0.3, 1.0), (0.15, 1.0)],
    );
    groove.points.extend(axis(60));
    groove.entities.push((
        Uuid::from_u128(65),
        SketchEntity::Line {
            start: Uuid::from_u128(60),
            end: Uuid::from_u128(61),
        },
    ));
    groove.construction.push(Uuid::from_u128(65));

    let mut pd = PersistentData::default();
    add(&mut pd, 100, ModelingOperation::Sketch(profile));
    add(
        &mut pd,
        200,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(100),
            axis: Some(Axis {
                reference: AxisRef::SketchLine {
                    sketch: Uuid::from_u128(100),
                    entity: Uuid::from_u128(35),
                },
                flip: false,
            }),
            angle: TAU,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    add(&mut pd, 300, ModelingOperation::Sketch(groove));
    add(
        &mut pd,
        400,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(300),
            axis: Some(Axis {
                reference: AxisRef::SketchLine {
                    sketch: Uuid::from_u128(300),
                    entity: Uuid::from_u128(65),
                },
                flip: false,
            }),
            angle: TAU,
            mode: ExtrudeMode::Subtract,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    let built = pd.build();
    let rim = edge_ref(&built, 200, |t| {
        matches!(t, NameTag::ExtrudeSpineEdge { incident, .. }
        if incident.iter().all(|k| {
            k.entity == Uuid::from_u128(20) || k.entity == Uuid::from_u128(21)
        }))
    });
    add(
        &mut pd,
        500,
        ModelingOperation::Chamfer(Chamfer {
            distance: 0.02,
            target: ChamferTarget::Edges(vec![rim]),
        }),
    );
    pd
}

#[test]
fn revolved_shaft_mass_and_groove_ref_survive_profile_edit() {
    let mut pd = revolved_shaft();
    let built = pd.build();
    let cylinder = PI * 0.2 * 0.2 * 2.0;
    let groove = PI * (0.2f64.mul_add(0.2, -(0.15 * 0.15))) * 0.1;
    // Pappus: the chamfer cross-section triangle swept around the axis.
    let chamfer = TAU * (0.2 - 0.02 / 3.0) * (0.5 * 0.02 * 0.02);
    let expected = cylinder - groove - chamfer;
    assert_mass(&built, expected, 1e-5);

    let groove_wall = face_ref(&built, 400, |t| matches!(t, NameTag::ExtrudeSide { .. }));
    // Lengthen the shaft; the groove stays put.
    move_point(&mut pd, 100, 12, 0.2, 2.5);
    move_point(&mut pd, 100, 13, 0.0, 2.5);
    let resized = pd.build();
    assert!(resized.errors.is_empty(), "{:?}", resized.errors);
    assert_eq!(resized.names.resolve(&groove_wall.name).len(), 1);
}

/// Unit box, top face removed by a shell, outer vertical edges rounded.
fn shelled_box() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        100,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            10,
            [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
        )),
    );
    add(
        &mut pd,
        200,
        extrude(100, ExtrudeExtent::Blind { depth: 1.0 }, ExtrudeMode::Add),
    );
    let built = pd.build();
    let top = face_ref(&built, 200, |t| {
        matches!(
            t,
            NameTag::ExtrudeCap {
                side: modeling_module::topo::name::CapSide::End,
                ..
            }
        )
    });
    add(
        &mut pd,
        300,
        ModelingOperation::Shell(Shell {
            thickness: -0.1,
            faces: vec![top],
        }),
    );
    let built = pd.build();
    let verticals: Vec<TopoRef> = built
        .shape
        .edges()
        .filter_map(|e| {
            let sub = Shape::from_edge(&e);
            let name = built.names.name_of(&sub)?;
            matches!(name.tag, NameTag::ExtrudeSpineEdge { .. }).then(|| TopoRef {
                name: name.clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&sub),
                adjacency: vec![],
            })
        })
        .collect();
    assert_eq!(verticals.len(), 4, "the shelled box keeps its outer spines");
    add(
        &mut pd,
        400,
        ModelingOperation::Fillet(Fillet {
            radius: 0.05,
            target: FilletTarget::Edges(verticals),
        }),
    );
    pd
}

#[test]
fn shelled_box_mass_and_inner_ref_survive_resize() {
    let mut pd = shelled_box();
    let built = pd.build();
    let hollowed = 0.8f64.mul_add(-(0.8 * 0.9), 1.0);
    let fillets = 4.0 * (1.0 - FRAC_PI_4) * 0.05 * 0.05;
    let expected = hollowed - fillets;
    assert_mass(&built, expected, 1e-4);

    let inner = face_ref(&built, 300, |t| matches!(t, NameTag::ShellInnerFace));
    move_point(&mut pd, 100, 11, 1.2, 0.0);
    move_point(&mut pd, 100, 12, 1.2, 1.0);
    let resized = pd.build();
    assert!(resized.errors.is_empty(), "{:?}", resized.errors);
    assert_eq!(resized.names.resolve(&inner.name).len(), 1);
}

/// Region reference for the region of `sketch` containing `probe`.
fn region_ref_at(sketch_step: u128, sketch: &Sketch, probe: Point2D) -> RegionRef {
    let regions = compute_regions(
        Uuid::from_u128(sketch_step),
        sketch,
        &ResolvedFrame::world(Plane::XY),
    )
    .unwrap();
    let profile = modeling_module::profile::build_profile(Uuid::from_u128(sketch_step), sketch);
    let region = profile
        .region_containing(probe)
        .expect("a region contains the probe");
    let hit = regions
        .iter()
        .find(|r| r.key == region.key)
        .expect("computed regions cover the profile");
    RegionRef {
        key: hit.key.clone(),
        probe,
        boundary: hit.key.boundary.clone(),
        pattern: None,
        accepted: Vec::new(),
    }
}

/// 2 x 2 x 0.2 plate with the lens of two overlapping circles cut out.
fn lens_cut_plate() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        100,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            10,
            [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)],
        )),
    );
    add(
        &mut pd,
        200,
        extrude(100, ExtrudeExtent::Blind { depth: 0.2 }, ExtrudeMode::Add),
    );
    let lens = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![
            (
                Uuid::from_u128(40),
                SketchPoint {
                    pos: Point2D::new(0.85, 1.0),
                    fixed: false,
                },
            ),
            (
                Uuid::from_u128(41),
                SketchPoint {
                    pos: Point2D::new(1.45, 1.0),
                    fixed: false,
                },
            ),
        ],
        entities: vec![
            (
                Uuid::from_u128(50),
                SketchEntity::Circle {
                    center: Uuid::from_u128(40),
                    radius: 0.5,
                },
            ),
            (
                Uuid::from_u128(51),
                SketchEntity::Circle {
                    center: Uuid::from_u128(41),
                    radius: 0.5,
                },
            ),
        ],
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
    };
    let lens_region = region_ref_at(300, &lens, Point2D::new(1.15, 1.0));
    add(&mut pd, 300, ModelingOperation::Sketch(lens));
    add(
        &mut pd,
        400,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(300),
            extent: ExtrudeExtent::ThroughAll,
            picked_mode: Some(ExtrudeMode::Subtract),
            owns_faces: false,
            regions: RegionSelection::Regions(vec![lens_region]),
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
        }),
    );
    pd
}

#[test]
fn lens_cut_mass_and_wall_ref_survive_resize() {
    let mut pd = lens_cut_plate();
    let built = pd.build();
    // Lens area of two r = 0.5 circles with centers 0.6 apart.
    let (r, d) = (0.5f64, 0.6f64);
    let lens_area =
        2.0 * r * r * (d / (2.0 * r)).acos() - (d / 2.0) * (4.0f64.mul_add(r * r, -(d * d))).sqrt();
    let expected = 2.0f64.mul_add(2.0 * 0.2, -(lens_area * 0.2));
    assert_mass(&built, expected, 1e-6);

    let lens_wall = face_ref(&built, 400, |t| matches!(t, NameTag::ExtrudeSide { .. }));
    move_point(&mut pd, 100, 11, 2.4, 0.0);
    move_point(&mut pd, 100, 12, 2.4, 2.0);
    let resized = pd.build();
    assert!(resized.errors.is_empty(), "{:?}", resized.errors);
    assert_eq!(resized.names.resolve(&lens_wall.name).len(), 1);
}
