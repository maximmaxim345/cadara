// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::Sweep;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::step_error::{PathError, ProfileError, WalkError};
use modeling_module::topo::name::{CapSide, NameTag, RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::FRAC_PI_2;
use uuid::Uuid;

mod common;
use common::add;

const PROFILE: u128 = 100;
const PATH: u128 = 200;
const SWEEP: u128 = 300;
const PATH_ENTITY: u128 = 50;

/// 0.2 x 0.2 square centered on the origin of the XY plane.
fn profile_sketch() -> Sketch {
    let corners = [(-0.1, -0.1), (0.1, -0.1), (0.1, 0.1), (-0.1, 0.1)];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(10 + i as u128),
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
                    Uuid::from_u128(20 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(10 + i),
                        end: Uuid::from_u128(10 + (i + 1) % 4),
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
        settles: false,
        real_size: false,
        from_circles: vec![],
    }
}

/// Open path on the XZ plane holding the single path entity.
fn path_sketch(points: Vec<(u128, (f64, f64))>, entity: SketchEntity) -> Sketch {
    Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: points
            .into_iter()
            .map(|(id, (x, y))| {
                (
                    Uuid::from_u128(id),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: vec![(Uuid::from_u128(PATH_ENTITY), entity)],
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    }
}

/// Straight path from the origin two units along world Z.
fn line_path() -> Sketch {
    path_sketch(
        vec![(40, (0.0, 0.0)), (41, (0.0, 2.0))],
        SketchEntity::Line {
            start: Uuid::from_u128(40),
            end: Uuid::from_u128(41),
        },
    )
}

fn sweep_step() -> ModelingOperation {
    ModelingOperation::Sweep(Sweep {
        profile_sketch: Uuid::from_u128(PROFILE),
        regions: RegionSelection::All,
        path_sketch: Uuid::from_u128(PATH),
        path: vec![Uuid::from_u128(PATH_ENTITY)],
        chain: true,
        mode: ExtrudeMode::Add,
        start_on_profile: true,
        ..Sweep::default()
    })
}

fn swept_prism() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(profile_sketch()),
    );
    add(&mut pd, PATH, ModelingOperation::Sketch(line_path()));
    add(&mut pd, SWEEP, sweep_step());
    pd
}

#[test]
fn sweep_along_line_builds_prism() {
    let pd = swept_prism();
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = 0.2 * 0.2 * 2.0;
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    // Side faces combine the profile fragment with the path fragment.
    let sides: Vec<NameTag> = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .filter(|n| n.step == Uuid::from_u128(SWEEP))
        .filter_map(|n| match n.tag {
            NameTag::SweepSide { path, .. } if path.entity == Uuid::from_u128(PATH_ENTITY) => {
                Some(n.tag)
            }
            _ => None,
        })
        .collect();
    assert_eq!(sides.len(), 4, "{sides:?}");
}

#[test]
fn sweep_along_arc_matches_pappus_volume() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(profile_sketch()),
    );
    // Quarter arc of radius 1 starting at the origin, centered at (1, 0).
    add(
        &mut pd,
        PATH,
        ModelingOperation::Sketch(path_sketch(
            vec![(40, (1.0, 0.0)), (41, (0.0, 0.0)), (42, (1.0, -1.0))],
            SketchEntity::Arc {
                center: Uuid::from_u128(40),
                start: Uuid::from_u128(41),
                end: Uuid::from_u128(42),
            },
        )),
    );
    add(&mut pd, SWEEP, sweep_step());
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // Pappus: profile area times the path length of its centroid.
    let expected = 0.2 * 0.2 * FRAC_PI_2;
    assert!(
        (built.shape.volume() - expected).abs() < 1e-4,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

/// A disc of `radius` centered on the origin of the XY plane.
fn disc_profile(radius: f64) -> Sketch {
    Sketch {
        points: vec![(
            Uuid::from_u128(10),
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(20),
            SketchEntity::Circle {
                center: Uuid::from_u128(10),
                radius,
            },
        )],
        ..profile_sketch()
    }
}

fn sweep_errors(profile: Sketch, path: Sketch) -> Vec<WalkError> {
    let mut pd = PersistentData::default();
    add(&mut pd, PROFILE, ModelingOperation::Sketch(profile));
    add(&mut pd, PATH, ModelingOperation::Sketch(path));
    add(&mut pd, SWEEP, sweep_step());
    pd.build()
        .errors
        .into_iter()
        .filter(|e| e.step == Uuid::from_u128(SWEEP))
        .map(|e| e.error)
        .collect()
}

#[test]
fn sweep_bending_tighter_than_the_profile_reports_self_intersection() {
    // Quarter arc of radius 0.4 starting at the origin, under a disc of radius 0.5.
    let path = path_sketch(
        vec![(40, (0.4, 0.0)), (41, (0.0, 0.0)), (42, (0.4, -0.4))],
        SketchEntity::Arc {
            center: Uuid::from_u128(40),
            start: Uuid::from_u128(41),
            end: Uuid::from_u128(42),
        },
    );
    assert_eq!(
        sweep_errors(disc_profile(0.5), path),
        vec![WalkError::Profile(ProfileError::SweepSelfIntersects)]
    );
}

#[test]
fn sweep_along_a_path_in_the_profile_plane_says_where_the_profile_belongs() {
    let path = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..path_sketch(
            vec![(40, (0.0, 0.0))],
            SketchEntity::Circle {
                center: Uuid::from_u128(40),
                radius: 0.3,
            },
        )
    };
    assert_eq!(
        sweep_errors(disc_profile(0.5), path),
        vec![WalkError::Profile(ProfileError::SweepFlat)]
    );
}

#[test]
fn sweep_along_a_path_that_stops_at_a_corner_says_so() {
    // A line up from the origin, then at a corner a line along the profile's plane.
    let mut path = path_sketch(
        vec![(40, (0.0, 0.0)), (41, (0.0, 2.0)), (42, (2.0, 2.0))],
        SketchEntity::Line {
            start: Uuid::from_u128(40),
            end: Uuid::from_u128(41),
        },
    );
    path.entities.push((
        Uuid::from_u128(51),
        SketchEntity::Line {
            start: Uuid::from_u128(41),
            end: Uuid::from_u128(42),
        },
    ));
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(disc_profile(0.5)),
    );
    add(&mut pd, PATH, ModelingOperation::Sketch(path));
    add(
        &mut pd,
        SWEEP,
        ModelingOperation::Sweep(Sweep {
            path: vec![Uuid::from_u128(51)],
            ..match sweep_step() {
                ModelingOperation::Sweep(sweep) => sweep,
                _ => unreachable!("sweep_step makes a sweep"),
            }
        }),
    );
    let errors: Vec<WalkError> = pd.build().errors.into_iter().map(|e| e.error).collect();
    assert_eq!(
        errors,
        vec![WalkError::Profile(ProfileError::SweepPathCorner)]
    );
}

/// A line up from the origin, a quarter arc of radius 15 turning right and
/// a line on, all tangent, then a line up from its end at a corner.
fn bent_path() -> Sketch {
    let line = |start: u128, end: u128| SketchEntity::Line {
        start: Uuid::from_u128(start),
        end: Uuid::from_u128(end),
    };
    Sketch {
        entities: vec![
            (Uuid::from_u128(50), line(40, 41)),
            (
                Uuid::from_u128(51),
                SketchEntity::Arc {
                    center: Uuid::from_u128(42),
                    start: Uuid::from_u128(43),
                    end: Uuid::from_u128(41),
                },
            ),
            (Uuid::from_u128(52), line(43, 44)),
            (Uuid::from_u128(53), line(44, 45)),
        ],
        ..path_sketch(
            vec![
                (40, (0.0, 0.0)),
                (41, (0.0, 30.0)),
                (42, (15.0, 30.0)),
                (43, (15.0, 45.0)),
                (44, (30.0, 45.0)),
                (45, (30.0, 60.0)),
            ],
            line(40, 41),
        )
    }
}

#[test]
fn tangent_chain_runs_end_to_end_until_a_corner() {
    let path = bent_path();
    let ids = |ids: &[u128]| {
        ids.iter()
            .map(|id| Uuid::from_u128(*id))
            .collect::<Vec<_>>()
    };
    assert_eq!(path.tangent_chain(Uuid::from_u128(51)), ids(&[52, 51, 50]));
    assert_eq!(path.tangent_chain(Uuid::from_u128(53)), ids(&[53]));
}

#[test]
fn joined_path_keeps_a_stored_chain_in_its_direction() {
    let path = bent_path();
    let ids = |ids: &[u128]| {
        ids.iter()
            .map(|id| Uuid::from_u128(*id))
            .collect::<Vec<_>>()
    };
    for chain in [ids(&[52, 51, 50]), ids(&[50, 51, 52])] {
        assert_eq!(path.joined_path(&chain), Ok(chain));
    }
}

/// A closed loop of the lines and counterclockwise arcs `curves` names by their point ids.
fn loop_sketch(points: Vec<(u128, (f64, f64))>, curves: &[(u128, &[u128])]) -> Sketch {
    let id = |id: &u128| Uuid::from_u128(*id);
    Sketch {
        entities: curves
            .iter()
            .map(|(entity, ends)| {
                let curve = match ends {
                    [start, end] => SketchEntity::Line {
                        start: id(start),
                        end: id(end),
                    },
                    [center, start, end] => SketchEntity::Arc {
                        center: id(center),
                        start: id(start),
                        end: id(end),
                    },
                    _ => unreachable!("a curve names two or three points"),
                };
                (id(entity), curve)
            })
            .collect(),
        ..path_sketch(
            points,
            SketchEntity::Circle {
                center: Uuid::from_u128(40),
                radius: 1.0,
            },
        )
    }
}

#[test]
fn joined_path_closes_a_tangent_loop_and_refuses_a_corner_where_it_closes() {
    let ids = |ids: &[u128]| {
        ids.iter()
            .map(|id| Uuid::from_u128(*id))
            .collect::<Vec<_>>()
    };
    let slot = loop_sketch(
        vec![
            (40, (-2.0, 0.0)),
            (41, (2.0, 0.0)),
            (42, (2.0, 10.0)),
            (43, (-2.0, 10.0)),
            (44, (0.0, 0.0)),
            (45, (0.0, 10.0)),
        ],
        &[
            (50, &[41, 42]),
            (51, &[45, 42, 43]),
            (52, &[43, 40]),
            (53, &[44, 40, 41]),
        ],
    );
    assert_eq!(
        slot.joined_path(&ids(&[50, 51, 52, 53])),
        Ok(ids(&[50, 51, 52, 53]))
    );
    // A teardrop: an arc and the two lines tangent to it meeting at a point below.
    let (x, y) = (3f64.sqrt() / 2.0, -0.5);
    let teardrop = loop_sketch(
        vec![
            (40, (0.0, -2.0)),
            (41, (x, y)),
            (42, (-x, y)),
            (43, (0.0, 0.0)),
        ],
        &[(50, &[40, 41]), (51, &[43, 41, 42]), (52, &[42, 40])],
    );
    assert_eq!(
        teardrop.joined_path(&ids(&[50, 51, 52])),
        Err(PathError::Corner)
    );
}

#[test]
fn joined_path_refuses_gaps_branches_and_corners() {
    let ids = |ids: &[u128]| {
        ids.iter()
            .map(|id| Uuid::from_u128(*id))
            .collect::<Vec<_>>()
    };
    let mut branched = bent_path();
    branched.points.push((
        Uuid::from_u128(46),
        SketchPoint {
            pos: Point2D::new(45.0, 45.0),
            fixed: false,
        },
    ));
    branched.entities.push((
        Uuid::from_u128(54),
        SketchEntity::Line {
            start: Uuid::from_u128(44),
            end: Uuid::from_u128(46),
        },
    ));
    assert_eq!(
        bent_path().joined_path(&ids(&[50, 52])),
        Err(PathError::Gap)
    );
    assert_eq!(
        branched.joined_path(&ids(&[52, 53, 54])),
        Err(PathError::Gap)
    );
    assert_eq!(
        bent_path().joined_path(&ids(&[52, 53])),
        Err(PathError::Corner)
    );
}

#[test]
fn sweep_along_curves_picked_out_of_order_follows_every_curve() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(disc_profile(5.0)),
    );
    add(&mut pd, PATH, ModelingOperation::Sketch(bent_path()));
    let path = [51, 50, 52].map(Uuid::from_u128).to_vec();
    add(
        &mut pd,
        SWEEP,
        ModelingOperation::Sweep(Sweep {
            path: path.clone(),
            ..match sweep_step() {
                ModelingOperation::Sweep(sweep) => sweep,
                _ => unreachable!("sweep_step makes a sweep"),
            }
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // Pappus: the disc's area times the length of the path through its center.
    let expected = 25.0 * std::f64::consts::PI * (30.0 + 15.0 * FRAC_PI_2 + 15.0);
    assert!(
        (built.shape.volume() - expected).abs() < expected * 1e-4,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    let mut swept_along: Vec<Uuid> = built
        .shape
        .faces()
        .filter_map(|f| match built.names.name_of(&Shape::from_face(&f))?.tag {
            NameTag::SweepSide { path, .. } => Some(path.entity),
            _ => None,
        })
        .collect();
    swept_along.sort();
    swept_along.dedup();
    assert_eq!(swept_along, [50, 51, 52].map(Uuid::from_u128).to_vec());
}

#[test]
fn sweep_side_ref_survives_profile_edit() {
    let mut pd = swept_prism();
    let first = pd.build();
    let side_ref = first
        .shape
        .faces()
        .find_map(|f| {
            let sub = Shape::from_face(&f);
            let name = first.names.name_of(&sub)?;
            matches!(name.tag, NameTag::SweepSide { .. }).then(|| TopoRef {
                name: name.clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&sub),
                adjacency: vec![],
            })
        })
        .expect("the prism has a named sweep side face");
    // Widen the profile from 0.2 to 0.3 along x.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(PROFILE),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(11),
            pos: Point2D::new(0.2, -0.1),
        }),
    });
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(PROFILE),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(12),
            pos: Point2D::new(0.2, 0.1),
        }),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = 0.3 * 0.2 * 2.0;
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    assert_eq!(
        built.names.resolve(&side_ref.name).len(),
        1,
        "the picked side face still resolves after the profile edit"
    );
}

#[test]
fn sweep_with_missing_path_entity_reports_error() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(profile_sketch()),
    );
    add(&mut pd, PATH, ModelingOperation::Sketch(line_path()));
    add(
        &mut pd,
        SWEEP,
        ModelingOperation::Sweep(Sweep {
            profile_sketch: Uuid::from_u128(PROFILE),
            regions: RegionSelection::All,
            path_sketch: Uuid::from_u128(PATH),
            path: vec![Uuid::from_u128(999)],
            chain: true,
            mode: ExtrudeMode::Add,
            start_on_profile: true,
            ..Sweep::default()
        }),
    );
    let built = pd.build();
    assert!(
        built
            .errors
            .iter()
            .any(|e| e.step == Uuid::from_u128(SWEEP)),
        "{:?}",
        built.errors
    );
}

#[test]
fn sweep_without_path_builds_nothing_quietly() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(profile_sketch()),
    );
    add(
        &mut pd,
        SWEEP,
        ModelingOperation::Sweep(Sweep {
            profile_sketch: Uuid::from_u128(PROFILE),
            regions: RegionSelection::All,
            ..Sweep::default()
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.volume().abs() < 1e-9);
}

/// Mug handle: a circle on the YZ plane moved to x = -23.5, swept along an
/// arc on XZ whose ends both sit at `path_x` and whose middle passes `through_x`.
fn mug_handle(path_x: f64, through_x: f64) -> PersistentData {
    let (s, e, m) = ((path_x, -12.1), (path_x, -38.1), (through_x, -25.1));
    let center_x = m.0 + (13.0f64.powi(2) + (s.0 - m.0).powi(2)) / (2.0 * (s.0 - m.0));
    let mut profile = Sketch {
        plane: SketchPlane::World(Plane::YZ).with_offset(-23.5),
        points: vec![(
            Uuid::from_u128(10),
            SketchPoint {
                pos: Point2D::new(0.0, -12.14),
                fixed: false,
            },
        )],
        ..profile_sketch()
    };
    profile.entities = vec![(
        Uuid::from_u128(20),
        SketchEntity::Circle {
            center: Uuid::from_u128(10),
            radius: 3.78,
        },
    )];
    let mut pd = PersistentData::default();
    add(&mut pd, PROFILE, ModelingOperation::Sketch(profile));
    add(
        &mut pd,
        PATH,
        ModelingOperation::Sketch(path_sketch(
            vec![(40, (center_x, -25.1)), (41, s), (42, e)],
            SketchEntity::Arc {
                center: Uuid::from_u128(40),
                start: Uuid::from_u128(41),
                end: Uuid::from_u128(42),
            },
        )),
    );
    add(&mut pd, SWEEP, sweep_step());
    pd
}

#[test]
fn sweep_starts_at_the_profile_when_the_path_misses_its_plane() {
    // Path ends a few tenths off the profile plane, as clicked ends land.
    for (i, semicircle) in (0..40).flat_map(|i| [(i, false), (i, true)]) {
        let path_x = -23.6 - f64::from(i) * 0.005;
        let through_x = if semicircle { path_x - 13.0 } else { -33.0 };
        let built = mug_handle(path_x, through_x).build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let (min, max) = built.shape.bounding_box().expect("the handle is not empty");
        assert!(
            min[0] < -34.0 && max[0] < -15.0,
            "the handle through x {through_x} leaves the arc: {min:?} {max:?}"
        );
    }
}

/// A path drawn from (0, 30) down to the profile at the origin, so the spine ends on the profile's plane.
fn path_toward_the_profile() -> Sketch {
    path_sketch(
        vec![(40, (0.0, 30.0)), (41, (0.0, 0.0))],
        SketchEntity::Line {
            start: Uuid::from_u128(40),
            end: Uuid::from_u128(41),
        },
    )
}

#[test]
fn a_new_sweep_starts_at_the_cap_on_its_profile() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(profile_sketch()),
    );
    add(
        &mut pd,
        PATH,
        ModelingOperation::Sketch(path_toward_the_profile()),
    );
    add(&mut pd, SWEEP, sweep_step());
    let built = pd.build();
    let start = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| {
            built.names.name_of(f).is_some_and(|n| {
                matches!(
                    n.tag,
                    NameTag::ExtrudeCap {
                        side: CapSide::Start,
                        ..
                    }
                )
            })
        })
        .expect("the sweep has a start cap");
    assert!(NameRegistry::fingerprint(&start).centroid[2].abs() < 1e-9);
}

/// Builds every step of the sweep in `tests/data/sweep-caps.log`, saved by a
/// build that named the cap where the path starts the start, with a sketch on each cap.
#[test]
fn a_saved_sweep_keeps_its_cap_names() {
    let path = format!("{}/tests/data/sweep-caps.log", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(path).expect("the fixture is readable");
    let mut registry = project::ModuleRegistry::new();
    registry.register::<modeling_module::ModelingModule>();
    let project = project::Project::from_bytes(&bytes, &registry).expect("the project opens");
    let view = project.create_view(&registry).expect("the log replays");
    let pd = view
        .open_data_by_type::<modeling_module::ModelingModule>()
        .next()
        .expect("the project holds a part")
        .persistent
        .clone();
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (min, max) = built.shape.bounding_box().expect("the part has a body");
    assert!(
        (min[2] + 4.0).abs() < 1e-6 && (max[2] - 35.0).abs() < 1e-6,
        "{min:?} {max:?}"
    );
    assert!(
        (built.shape.volume() - 3191.6372).abs() < 1e-3,
        "{}",
        built.shape.volume()
    );
}

#[test]
fn sweep_warns_when_its_path_stays_off_the_profile_plane() {
    let build = |from: (f64, f64), to: (f64, f64)| {
        let mut pd = PersistentData::default();
        add(
            &mut pd,
            PROFILE,
            ModelingOperation::Sketch(profile_sketch()),
        );
        let path = path_sketch(
            vec![(40, from), (41, to)],
            SketchEntity::Line {
                start: Uuid::from_u128(40),
                end: Uuid::from_u128(41),
            },
        );
        add(&mut pd, PATH, ModelingOperation::Sketch(path));
        add(&mut pd, SWEEP, sweep_step());
        pd.build()
    };
    let off = build((0.0, 1.0), (0.0, 3.0));
    assert!(off.errors.is_empty(), "{:?}", off.errors);
    assert!(
        (off.shape.volume() - 0.08).abs() < 1e-6,
        "{}",
        off.shape.volume()
    );
    let [warning] = off.warnings.as_slice() else {
        panic!("one warning, got {:?}", off.warnings);
    };
    assert_eq!(
        warning.pick_again,
        Some(WalkError::Profile(ProfileError::MissingPath))
    );
    for (from, to) in [((5.0, 0.0), (5.0, 2.0)), ((0.0, 0.02), (0.0, 2.0))] {
        let on = build(from, to);
        assert!(on.warnings.is_empty(), "{from:?}: {:?}", on.warnings);
    }
}

/// A U handle on XZ: a line out from `(start_x, 45)`, a half arc around (40, 30) and a line back to
/// `(end_x, 15)`, under a disc of radius 3 on the YZ plane at x = 25, centered on the first line.
fn u_handle((start_x, end_x): (f64, f64), path: &[u128]) -> PersistentData {
    let line = |start: u128, end: u128| SketchEntity::Line {
        start: Uuid::from_u128(start),
        end: Uuid::from_u128(end),
    };
    let path_sketch = Sketch {
        entities: vec![
            (Uuid::from_u128(50), line(40, 41)),
            (
                Uuid::from_u128(51),
                SketchEntity::Arc {
                    center: Uuid::from_u128(42),
                    start: Uuid::from_u128(43),
                    end: Uuid::from_u128(41),
                },
            ),
            (Uuid::from_u128(52), line(43, 44)),
        ],
        ..path_sketch(
            vec![
                (40, (start_x, 45.0)),
                (41, (40.0, 45.0)),
                (42, (40.0, 30.0)),
                (43, (40.0, 15.0)),
                (44, (end_x, 15.0)),
            ],
            line(40, 41),
        )
    };
    let profile = Sketch {
        plane: SketchPlane::World(Plane::YZ).with_offset(25.0),
        points: vec![(
            Uuid::from_u128(10),
            SketchPoint {
                pos: Point2D::new(0.0, 45.0),
                fixed: false,
            },
        )],
        ..disc_profile(3.0)
    };
    let mut pd = PersistentData::default();
    add(&mut pd, PROFILE, ModelingOperation::Sketch(profile));
    add(&mut pd, PATH, ModelingOperation::Sketch(path_sketch));
    add(
        &mut pd,
        SWEEP,
        ModelingOperation::Sweep(Sweep {
            path: path.iter().copied().map(Uuid::from_u128).collect(),
            ..match sweep_step() {
                ModelingOperation::Sweep(sweep) => sweep,
                _ => unreachable!("sweep_step makes a sweep"),
            }
        }),
    );
    pd
}

#[test]
fn sweep_along_a_u_handle_ending_short_of_the_profile_plane_builds_the_whole_handle() {
    // Both ends stop the same distance short of the plane, as clicked ends land.
    for start_x in [25.01, 25.3] {
        for path in [[50, 51, 52], [52, 51, 50]] {
            let built = u_handle((start_x, start_x), &path).build();
            assert!(
                built.errors.is_empty(),
                "{start_x} {path:?}: {:?}",
                built.errors
            );
            // Pappus: the disc's area times the length of the path through its center.
            let expected = 9.0
                * std::f64::consts::PI
                * 2.0f64.mul_add(40.0 - start_x, 15.0 * std::f64::consts::PI);
            assert!(
                (built.shape.volume() - expected).abs() < expected * 1e-4,
                "{start_x} {path:?}: mass {} vs {expected}",
                built.shape.volume()
            );
        }
    }
}

#[test]
fn sweep_along_a_u_handle_that_built_before_keeps_its_shape() {
    for path in [[50, 51, 52], [52, 51, 50]] {
        let built = u_handle((25.2, 25.3), &path).build();
        assert!(built.errors.is_empty(), "{path:?}: {:?}", built.errors);
        let (_, max) = built.shape.bounding_box().expect("the handle has bounds");
        // The half arc's far side plus the disc's radius, where the unmoved path puts it.
        assert!((max[0] - 58.0).abs() < 0.05, "{path:?}: max x {}", max[0]);
    }
}
