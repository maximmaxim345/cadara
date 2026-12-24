//! No two faces or edges a step creates share a name, so a reference to one
//! of them never resolves to the other.

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::offset_face::OffsetFace;
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::Sweep;
use modeling_module::operation::thicken::Thicken;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::topo::name::{GeometryKey, NameTag, RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use std::collections::HashMap;
use std::f64::consts::TAU;
use uuid::Uuid;

mod common;
use common::add;

const SKETCH: u128 = 1;
const FEATURE: u128 = 2;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn sketch(
    plane: SketchPlane,
    points: &[(u128, f64, f64)],
    entities: Vec<(u128, SketchEntity)>,
) -> Sketch {
    Sketch {
        plane,
        points: points
            .iter()
            .map(|&(n, x, y)| {
                (
                    id(n),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: entities.into_iter().map(|(n, e)| (id(n), e)).collect(),
        ..Sketch::default()
    }
}

/// Two concentric circles around (`x`, 0), the ring between them a region of its own.
fn ring(plane: SketchPlane, x: f64, outer: f64, inner: f64) -> Sketch {
    sketch(
        plane,
        &[(10, x, 0.0)],
        vec![
            (
                20,
                SketchEntity::Circle {
                    center: id(10),
                    radius: outer,
                },
            ),
            (
                21,
                SketchEntity::Circle {
                    center: id(10),
                    radius: inner,
                },
            ),
        ],
    )
}

/// A lens around (`x`, 0): two arcs between the same two points, so both
/// its corners lie between the same pair of curves.
fn lens(plane: SketchPlane, x: f64) -> Sketch {
    sketch(
        plane,
        &[
            (10, x, -1.0),
            (11, x, 1.0),
            (12, x - 0.5, 0.0),
            (13, x + 0.5, 0.0),
        ],
        vec![
            (
                20,
                SketchEntity::Arc {
                    center: id(12),
                    start: id(10),
                    end: id(11),
                },
            ),
            (
                21,
                SketchEntity::Arc {
                    center: id(13),
                    start: id(11),
                    end: id(10),
                },
            ),
        ],
    )
}

/// The region of `sketch` around `probe`.
fn region_at(sketch: &Sketch, x: f64, y: f64) -> RegionSelection {
    let region = build_profile(id(SKETCH), sketch)
        .region_containing(Point2D::new(x, y))
        .expect("a region holds the probe")
        .clone();
    RegionSelection::Regions(vec![RegionRef {
        boundary: region.key.boundary.clone(),
        key: region.key,
        probe: region.probe,
        pattern: None,
        accepted: Vec::new(),
    }])
}

fn extrude(sketch: u128, regions: RegionSelection) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent: ExtrudeExtent::Blind { depth: 3.0 },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// The faces and edges of `built` with the name each holds.
fn named(built: &BuiltModel) -> Vec<(Shape, modeling_module::topo::name::TopoName)> {
    built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
        .map(|sub| {
            let name = built
                .names
                .name_of(&sub)
                .expect("every subshape is named")
                .clone();
            (sub, name)
        })
        .collect()
}

fn assert_unique(built: &BuiltModel) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mut seen: HashMap<_, Vec<[f64; 3]>> = HashMap::new();
    for (sub, name) in named(built) {
        seen.entry(name)
            .or_default()
            .push(NameRegistry::fingerprint(&sub).centroid);
    }
    let shared: Vec<_> = seen.into_iter().filter(|(_, at)| at.len() > 1).collect();
    assert!(shared.is_empty(), "shared names: {shared:#?}");
}

/// An extrude of the ring between two concentric circles of radius `outer` and `inner`.
fn extruded_ring(outer: f64, inner: f64) -> BuiltModel {
    let ring = ring(SketchPlane::World(Plane::XY), 0.0, outer, inner);
    let regions = region_at(&ring, f64::midpoint(outer, inner), 0.0);
    built_with(ring, extrude(SKETCH, regions))
}

fn built_with(sketch: Sketch, operation: ModelingOperation) -> BuiltModel {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(&mut pd, FEATURE, operation);
    pd.build()
}

/// The circular cap edge at height `z` with radius `radius`.
fn rim(built: &BuiltModel, z: f64, radius: f64) -> Shape {
    built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let fp = NameRegistry::fingerprint(e);
            matches!(fp.geometry, GeometryKey::Circle { radius: r, .. } if (r - radius).abs() < 1e-6)
                && (fp.centroid[2] - z).abs() < 1e-6
        })
        .expect("the rim exists")
}

#[test]
fn a_ring_names_its_inner_and_outer_walls_apart() {
    let thin = extruded_ring(26.3, 25.5);
    assert_unique(&thin);
    for radius in [26.3, 25.5] {
        let reference = thin
            .names
            .reference(&rim(&thin, 0.0, radius), &thin.shape)
            .expect("the rim is named");
        let resolved = thin
            .names
            .resolve_single(&reference)
            .expect("the rim resolves");
        assert!(
            resolved.is_same(&rim(&thin, 0.0, radius)),
            "radius {radius}"
        );
    }
}

/// A reference stored when both rims of a ring held one name: the outer
/// rim's name with the fingerprint and neighbors of the rim it meant.
fn shared_reference(built: &BuiltModel, meant: &Shape) -> TopoRef {
    let name = built.names.name_of(meant).expect("the rim is named");
    assert!(matches!(name.tag, NameTag::Twin { .. }), "{name:?}");
    let shared = name.parents[0].clone();
    let adjacency = built
        .names
        .reference(meant, &built.shape)
        .expect("the rim is named")
        .adjacency
        .into_iter()
        .map(|n| {
            if matches!(n.tag, NameTag::Twin { .. }) {
                n.parents[0].clone()
            } else {
                n
            }
        })
        .collect();
    TopoRef {
        name: shared,
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(meant),
        adjacency,
    }
}

#[test]
fn a_reference_stored_under_the_shared_name_resolves_as_before() {
    let thick = extruded_ring(26.3, 20.0);
    let inner = rim(&thick, 0.0, 20.0);
    let resolved = thick
        .names
        .resolve_single(&shared_reference(&thick, &inner));
    assert!(resolved.is_some_and(|r| r.is_same(&inner)));

    // Too alike to tell apart by fingerprint, as before: it fails instead of taking the other rim.
    let thin = extruded_ring(26.3, 25.5);
    let inner = rim(&thin, 0.0, 25.5);
    assert!(thin
        .names
        .resolve_single(&shared_reference(&thin, &inner))
        .is_none());
}

#[test]
fn a_lens_names_its_two_corners_apart() {
    assert_unique(&built_with(
        lens(SketchPlane::World(Plane::XY), 0.0),
        extrude(SKETCH, RegionSelection::All),
    ));
}

#[test]
fn revolves_name_rings_and_lenses_apart() {
    let revolve = |angle, regions| {
        ModelingOperation::Revolve(Revolve {
            sketch_id: id(SKETCH),
            axis: Some(Axis::world(WorldAxis::Y)),
            angle,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions,
            extent: RevolveExtent::OneSide,
        })
    };
    let ring = ring(SketchPlane::World(Plane::XY), 5.0, 2.0, 1.0);
    for angle in [TAU, TAU / 4.0] {
        let regions = region_at(&ring, 6.5, 0.0);
        assert_unique(&built_with(ring.clone(), revolve(angle, regions)));
        assert_unique(&built_with(
            lens(SketchPlane::World(Plane::XY), 5.0),
            revolve(angle, RegionSelection::All),
        ));
    }
}

#[test]
fn sweeps_and_lofts_name_rings_and_lenses_apart() {
    let path = sketch(
        SketchPlane::World(Plane::XZ),
        &[(110, 0.0, 0.0), (111, 0.0, 10.0)],
        vec![(
            120,
            SketchEntity::Line {
                start: id(110),
                end: id(111),
            },
        )],
    );
    let ring = ring(SketchPlane::World(Plane::XY), 0.0, 2.0, 1.0);
    let ring_region = region_at(&ring, 1.5, 0.0);
    for (profile, regions) in [
        (ring, ring_region),
        (
            lens(SketchPlane::World(Plane::XY), 0.0),
            RegionSelection::All,
        ),
    ] {
        let mut pd = PersistentData::default();
        add(&mut pd, SKETCH, ModelingOperation::Sketch(profile));
        add(&mut pd, 3, ModelingOperation::Sketch(path.clone()));
        add(
            &mut pd,
            FEATURE,
            ModelingOperation::Sweep(Sweep {
                profile_sketch: id(SKETCH),
                regions,
                path_sketch: id(3),
                path: vec![id(120)],
                chain: true,
                mode: ExtrudeMode::Add,
                start_on_profile: true,
                ..Sweep::default()
            }),
        );
        assert_unique(&pd.build());
    }

    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(lens(SketchPlane::World(Plane::XY), 0.0)),
    );
    add(
        &mut pd,
        3,
        ModelingOperation::Sketch(lens(SketchPlane::World(Plane::XY).with_offset(4.0), 0.0)),
    );
    add(
        &mut pd,
        FEATURE,
        ModelingOperation::Loft(Loft {
            sections: vec![id(SKETCH), id(3)],
            mode: ExtrudeMode::Add,
            ..Loft::default()
        }),
    );
    assert_unique(&pd.build());

    let circle = sketch(
        SketchPlane::World(Plane::XY).with_offset(4.0),
        &[(150, 0.0, 0.0)],
        vec![(
            151,
            SketchEntity::Circle {
                center: id(150),
                radius: 3.0,
            },
        )],
    );
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(lens(SketchPlane::World(Plane::XY), 0.0)),
    );
    add(&mut pd, 3, ModelingOperation::Sketch(circle));
    add(
        &mut pd,
        FEATURE,
        ModelingOperation::Loft(Loft {
            sections: vec![id(SKETCH), id(3)],
            mode: ExtrudeMode::Add,
            ..Loft::default()
        }),
    );
    assert_unique(&pd.build());
}

#[test]
fn pattern_copies_of_twins_keep_apart() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(lens(SketchPlane::World(Plane::XY), 0.0)),
    );
    add(&mut pd, FEATURE, extrude(SKETCH, RegionSelection::All));
    add(
        &mut pd,
        3,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![id(FEATURE)]),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 5.0,
        }),
    );
    let built = pd.build();
    assert_eq!(built.shape.solids().len(), 3);
    assert_unique(&built);
}

/// The round faces of `built` with `radius`, from the lowest to the highest.
fn walls(built: &BuiltModel, radius: f64) -> Vec<TopoRef> {
    let around = built.names.neighbors(&built.shape);
    let mut walls: Vec<TopoRef> = built
        .shape
        .faces()
        .filter(|f| {
            f.cylinder_radius()
                .is_some_and(|r| (r - radius).abs() < 1e-6)
        })
        .map(|f| {
            around
                .reference(&Shape::from_face(&f))
                .expect("it is named")
        })
        .collect();
    walls.sort_by(|a, b| a.fingerprint.centroid[2].total_cmp(&b.fingerprint.centroid[2]));
    walls
}

/// A rod of radius 2 whose side a groove around its middle cuts in two pieces of one name.
fn grooved_rod() -> PersistentData {
    let circle = SketchEntity::Circle {
        center: id(10),
        radius: 2.0,
    };
    let rod = sketch(
        SketchPlane::World(Plane::XY),
        &[(10, 0.0, 0.0)],
        vec![(20, circle)],
    );
    let groove = ring(
        SketchPlane::World(Plane::XY).with_offset(1.2),
        0.0,
        2.5,
        1.5,
    );
    let regions = region_at(&groove, 2.0, 0.0);
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(rod));
    add(&mut pd, FEATURE, extrude(SKETCH, RegionSelection::All));
    add(&mut pd, 3, ModelingOperation::Sketch(groove));
    let ModelingOperation::Extrude(cut) = extrude(3, regions) else {
        unreachable!("it makes an extrude");
    };
    let cut = Extrude {
        extent: ExtrudeExtent::Blind { depth: 0.6 },
        picked_mode: Some(ExtrudeMode::Subtract),
        ..cut
    };
    add(&mut pd, 4, ModelingOperation::Extrude(cut));
    pd
}

fn thicken(faces: Vec<TopoRef>, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Thicken(Thicken {
        faces,
        thickness: 0.2,
        mode,
    })
}

/// Asserts that no face `step` made shares its name, nor an edge of one.
fn assert_unique_from(built: &BuiltModel, step: Uuid) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let all = named(built);
    let made = built.shape.faces().filter(|f| {
        let name = built.names.name_of(&Shape::from_face(f));
        name.is_some_and(|name| name.step == step)
    });
    let mut checked = 0;
    for face in made {
        for sub in std::iter::once(Shape::from_face(&face))
            .chain(face.edges().map(|e| Shape::from_edge(&e)))
        {
            let name = built.names.name_of(&sub).expect("it is named");
            let holders = all
                .iter()
                .filter(|(other, n)| n == name && !other.is_same(&sub));
            assert_eq!(holders.count(), 0, "shared name: {name:#?}");
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[test]
fn sleeves_on_the_two_pieces_of_a_face_keep_apart() {
    for mode in [ExtrudeMode::NewBody, ExtrudeMode::Add] {
        let mut pd = grooved_rod();
        let halves = walls(&pd.build(), 2.0);
        assert_eq!(halves.len(), 2);
        assert_eq!(halves[0].name, halves[1].name);
        add(&mut pd, 5, thicken(halves, mode));
        let built = pd.build();
        assert_unique_from(&built, id(5));
        let outer = walls(&built, 2.2);
        assert_eq!(outer.len(), 2);
        assert!(!built.picks_same(&outer[0], &outer[1]));
        for face in &outer {
            let resolved = built.names.resolve_single(face).expect("it resolves");
            let at = NameRegistry::fingerprint(resolved).centroid;
            assert_eq!(at, face.fingerprint.centroid);
        }

        let numbers = |built: &BuiltModel| -> Vec<_> {
            built
                .bodies
                .iter()
                .map(|b| (b.id.clone(), b.number))
                .collect()
        };
        let before = numbers(&built);
        let upper = OffsetFace {
            faces: vec![outer[1].clone()],
            offset: 0.1,
        };
        add(&mut pd, 6, ModelingOperation::OffsetFace(upper));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let moved = walls(&built, 2.3);
        assert_eq!(moved.len(), 1);
        assert!(moved[0].fingerprint.centroid[2] > 1.8);
        assert_eq!(numbers(&built), before, "{mode:?}");
    }
}

#[test]
fn pieces_of_a_face_in_one_sleeve_keep_apart() {
    let mut pd = grooved_rod();
    let rod = pd.build();
    let around = rod.names.neighbors(&rod.shape);
    let inside = |f: &occara::shape::Face| {
        let z = f.centroid().expect("a face has a center").z();
        z > 0.1 && z < 2.9
    };
    let faces: Vec<TopoRef> = rod
        .shape
        .faces()
        .filter(inside)
        .map(|f| {
            around
                .reference(&Shape::from_face(&f))
                .expect("it is named")
        })
        .collect();
    assert_eq!(faces.len(), 5);
    add(&mut pd, 5, thicken(faces, ExtrudeMode::NewBody));
    let built = pd.build();
    assert_eq!(built.shape.solids().len(), 2);
    assert_unique_from(&built, id(5));
}
