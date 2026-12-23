// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{ExtrudeMode, RegionSelection};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::sketch::{
    compute_regions, Plane, Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::{CurveChain, Sweep, SweepGuide, SweepOrientation};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::step_error::{ProfileError, WalkError};
use modeling_module::topo::name::{CapSide, NameTag, SubshapeKind};
use occara::geom::{Direction, Point};
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const PROFILE: u128 = 100;
const PATH: u128 = 200;
const SWEEP: u128 = 300;
const PATH_LINE: u128 = 50;
const RAIL: u128 = 51;
const PATH_ARC: u128 = 52;

fn sketch(
    plane: SketchPlane,
    points: &[(u128, (f64, f64))],
    entities: Vec<(u128, SketchEntity)>,
) -> Sketch {
    Sketch {
        points: points
            .iter()
            .map(|&(id, (x, y))| {
                (
                    Uuid::from_u128(id),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: entities
            .into_iter()
            .map(|(id, entity)| (Uuid::from_u128(id), entity))
            .collect(),
        ..rect_sketch(plane, 0, (0.0, 0.0), (1.0, 1.0))
    }
}

fn line(start: u128, end: u128) -> SketchEntity {
    SketchEntity::Line {
        start: Uuid::from_u128(start),
        end: Uuid::from_u128(end),
    }
}

fn circle(center: u128, radius: f64) -> SketchEntity {
    SketchEntity::Circle {
        center: Uuid::from_u128(center),
        radius,
    }
}

/// Circles centered on the XY origin, a disc for one radius, a ring for two.
fn rings(radii: &[f64]) -> Sketch {
    sketch(
        SketchPlane::World(Plane::XY),
        &[(10, (0.0, 0.0))],
        (0u128..)
            .zip(radii)
            .map(|(i, r)| (20 + i, circle(10, *r)))
            .collect(),
    )
}

/// A line two units up world Z from the origin, and a rail beside it from
/// (0.3, 0, 0) to (0.6, 0, 2).
fn path() -> Sketch {
    sketch(
        SketchPlane::World(Plane::XZ),
        &[
            (40, (0.0, 0.0)),
            (41, (0.0, 2.0)),
            (42, (0.3, 0.0)),
            (43, (0.6, 2.0)),
        ],
        vec![(PATH_LINE, line(40, 41)), (RAIL, line(42, 43))],
    )
}

fn build(profile: Sketch, path: Sketch, edit: impl FnOnce(&mut Sweep)) -> BuiltModel {
    let mut sweep = Sweep {
        profile_sketch: Uuid::from_u128(PROFILE),
        regions: RegionSelection::All,
        path_sketch: Uuid::from_u128(PATH),
        path: vec![Uuid::from_u128(PATH_LINE)],
        mode: ExtrudeMode::Add,
        ..Sweep::default()
    };
    edit(&mut sweep);
    let mut pd = PersistentData::default();
    add(&mut pd, PROFILE, ModelingOperation::Sketch(profile));
    add(&mut pd, PATH, ModelingOperation::Sketch(path));
    add(&mut pd, SWEEP, ModelingOperation::Sweep(sweep));
    pd.build()
}

/// Width along world X, Y and Z of the face named as the sweep's end cap.
fn end_cap_size(built: &BuiltModel) -> [f64; 3] {
    let cap = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| {
            built.names.name_of(f).is_some_and(|n| {
                matches!(
                    n.tag,
                    NameTag::ExtrudeCap {
                        side: CapSide::End,
                        ..
                    }
                )
            })
        })
        .expect("the sweep names its end cap");
    let (min, max) = cap.bounding_box().expect("the cap has a size");
    [max[0] - min[0], max[1] - min[1], max[2] - min[2]]
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn twist_turns_the_profile_about_the_path() {
    let profile = rect_sketch(SketchPlane::World(Plane::XY), 10, (-0.2, -0.1), (0.2, 0.1));
    let built = build(profile, path(), |s| s.twist = 90f64.to_radians());
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let [x, y, _] = end_cap_size(&built);
    assert!(close(x, 0.2, 1e-3) && close(y, 0.4, 1e-3), "{x} x {y}");
    assert!(
        close(built.shape.volume(), 0.4 * 0.2 * 2.0, 1e-3),
        "{}",
        built.shape.volume()
    );
}

/// A 0.1 square centered 0.35 off the origin along world X.
fn off_center_square() -> Sketch {
    rect_sketch(SketchPlane::World(Plane::XY), 10, (0.3, -0.05), (0.4, 0.05))
}

fn center(shape: &Shape) -> [f64; 3] {
    let (min, max) = shape.bounding_box().expect("the shape has a size");
    [0, 1, 2].map(|i| (min[i] + max[i]) / 2.0)
}

#[test]
fn twist_turns_right_handed_about_the_way_away_from_the_profile() {
    // A line from two units below the profile up to it.
    let toward = sketch(
        SketchPlane::World(Plane::XZ),
        &[(40, (0.0, -2.0)), (41, (0.0, 0.0))],
        vec![(PATH_LINE, line(40, 41))],
    );
    let built = build(off_center_square(), toward, |s| {
        s.twist = 90f64.to_radians()
    });
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let far = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| f.bounding_box().is_some_and(|(_, max)| max[2] < -1.99))
        .expect("a cap lies at the far end of the path");
    let [x, y, _] = center(&far);
    assert!(close(x, 0.0, 1e-3) && close(y, -0.35, 1e-3), "{x}, {y}");
}

#[test]
fn many_turns_on_one_curve_keep_their_angle_along_it() {
    let built = build(off_center_square(), path(), |s| s.twist = 12.25 * 2.0 * PI);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let slab = Shape::cylinder(
        &Point::new(0.0, 0.0, 0.9995).plane_axis_with(&Direction::z()),
        1.0,
        0.001,
    )
    .expect("the slab has a size");
    // Halfway the profile has turned 6.125 times, an eighth past whole turns.
    let [x, y, _] = center(
        &built
            .shape
            .intersect(&slab)
            .expect("the slab cuts the sweep"),
    );
    let expected = 0.35 * 0.5f64.sqrt();
    assert!(
        close(x, expected, 1e-2) && close(y, expected, 1e-2),
        "{x}, {y}"
    );
}

#[test]
fn twist_follows_a_bend_tighter_than_twice_the_profile() {
    // A line one unit up world Z, then a quarter arc of radius 0.13 over to +X.
    let bend = sketch(
        SketchPlane::World(Plane::XZ),
        &[
            (40, (0.0, 0.0)),
            (41, (0.0, 1.0)),
            (42, (0.13, 1.0)),
            (43, (0.13, 1.13)),
        ],
        vec![
            (PATH_LINE, line(40, 41)),
            (
                PATH_ARC,
                SketchEntity::Arc {
                    center: Uuid::from_u128(42),
                    start: Uuid::from_u128(43),
                    end: Uuid::from_u128(41),
                },
            ),
        ],
    );
    let rect = || {
        rect_sketch(
            SketchPlane::World(Plane::XY),
            10,
            (-0.08, -0.04),
            (0.08, 0.04),
        )
    };
    let path = |s: &mut Sweep| s.path = vec![Uuid::from_u128(PATH_LINE), Uuid::from_u128(PATH_ARC)];
    let plain = build(rect(), bend.clone(), path);
    let twisted = build(rect(), bend, |s| {
        path(s);
        s.twist = 90f64.to_radians();
    });
    assert!(twisted.errors.is_empty(), "{:?}", twisted.errors);
    let volume = plain.shape.volume();
    assert!(
        close(twisted.shape.volume(), volume, volume * 1e-3),
        "{} vs {volume}",
        twisted.shape.volume()
    );
}

#[test]
fn taper_sweeps_a_disc_into_a_frustum() {
    let built = build(rings(&[0.5]), path(), |s| s.taper = 10f64.to_radians());
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let far = 2.0f64.mul_add(10f64.to_radians().tan(), 0.5);
    let [x, ..] = end_cap_size(&built);
    assert!(close(x, 2.0 * far, 1e-3), "{x} vs {}", 2.0 * far);
    let frustum = PI * 2.0 / 3.0 * (0.25 + 0.5 * far + far * far);
    assert!(
        close(built.shape.volume(), frustum, frustum * 1e-3),
        "{} vs {frustum}",
        built.shape.volume()
    );
}

#[test]
fn taper_that_shrinks_the_profile_away_names_it() {
    let built = build(rings(&[0.5]), path(), |s| s.taper = (-30f64).to_radians());
    let errors: Vec<&WalkError> = built
        .errors
        .iter()
        .filter(|e| e.step == Uuid::from_u128(SWEEP))
        .map(|e| &e.error)
        .collect();
    assert_eq!(errors, [&WalkError::Profile(ProfileError::TaperVanishes)]);
}

#[test]
fn taper_on_a_closed_path_names_the_path() {
    let ring = sketch(
        SketchPlane::World(Plane::XZ),
        &[(40, (1.0, 0.0))],
        vec![(PATH_LINE, circle(40, 1.0))],
    );
    let built = build(rings(&[0.2]), ring, |s| s.taper = 0.05);
    assert!(
        built
            .errors
            .iter()
            .any(|e| e.error == WalkError::Profile(ProfileError::ClosedPath)),
        "{:?}",
        built.errors
    );
}

#[test]
fn parallel_keeps_the_profile_flat_along_a_bend() {
    // A quarter arc from the origin over to x = 1.
    let arc = sketch(
        SketchPlane::World(Plane::XZ),
        &[(40, (1.0, 0.0)), (41, (0.0, 0.0)), (42, (1.0, -1.0))],
        vec![(
            PATH_LINE,
            SketchEntity::Arc {
                center: Uuid::from_u128(40),
                start: Uuid::from_u128(41),
                end: Uuid::from_u128(42),
            },
        )],
    );
    let square = || rect_sketch(SketchPlane::World(Plane::XY), 10, (-0.1, -0.1), (0.1, 0.1));
    let turned = build(square(), arc.clone(), |_| {});
    let parallel = build(square(), arc, |s| {
        s.orientation = SweepOrientation::Parallel
    });
    assert!(turned.errors.is_empty(), "{:?}", turned.errors);
    assert!(parallel.errors.is_empty(), "{:?}", parallel.errors);
    assert!(
        close(end_cap_size(&turned)[0], 0.0, 1e-6),
        "{:?}",
        end_cap_size(&turned)
    );
    assert!(
        close(end_cap_size(&parallel)[2], 0.0, 1e-6),
        "{:?}",
        end_cap_size(&parallel)
    );
}

/// The region between the two circles of `rings`.
fn ring_region(sketch: &Sketch) -> RegionRef {
    let probe = Point2D::new(0.35, 0.0);
    let regions = compute_regions(
        Uuid::from_u128(PROFILE),
        sketch,
        &ResolvedFrame::world(Plane::XY),
    )
    .expect("the rings bound regions");
    let profile = build_profile(Uuid::from_u128(PROFILE), sketch);
    let region = profile
        .region_containing(probe)
        .expect("a region holds the probe");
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

#[test]
fn options_keep_the_holes_of_the_profile() {
    let ring = rings(&[0.5, 0.2]);
    let region = ring_region(&ring);
    let built = build(ring, path(), |s| {
        s.regions = RegionSelection::Regions(vec![region]);
        s.twist = 1.0;
    });
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let ring = PI * (0.25 - 0.04) * 2.0;
    assert!(
        close(built.shape.volume(), ring, ring * 1e-3),
        "{} vs {ring}",
        built.shape.volume()
    );
    let sides = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .filter(|n| {
            // Concentric circles name their sides as twins of one shared name.
            let shared = n.parents.first().unwrap_or(n);
            matches!(shared.tag, NameTag::SweepSide { .. }) && n.kind == SubshapeKind::Face
        })
        .collect::<std::collections::HashSet<_>>()
        .len();
    assert_eq!(sides, 2);
}

#[test]
fn a_scaling_guide_rail_grows_the_profile_to_keep_touching_it() {
    let built = build(rings(&[0.3]), path(), |s| {
        s.guide = Some(SweepGuide {
            rail: CurveChain {
                sketch: Uuid::from_u128(PATH),
                curves: vec![Uuid::from_u128(RAIL)],
            },
            scale: true,
        });
    });
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let [x, ..] = end_cap_size(&built);
    assert!(close(x, 1.2, 1e-3), "{x}");
}

#[test]
fn a_missing_guide_rail_names_the_rail() {
    let built = build(rings(&[0.3]), path(), |s| {
        s.guide = Some(SweepGuide {
            rail: CurveChain {
                sketch: Uuid::from_u128(PATH),
                curves: vec![Uuid::from_u128(999)],
            },
            scale: false,
        });
    });
    assert!(
        built
            .errors
            .iter()
            .any(|e| e.error == WalkError::Profile(ProfileError::MissingGuide)),
        "{:?}",
        built.errors
    );
}

fn lofted(sections: [u128; 2]) -> BuiltModel {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            10,
            (-0.5, -0.5),
            (0.5, 0.5),
        )),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY).with_offset(2.0),
            ..rings(&[0.25])
        }),
    );
    add(&mut pd, PATH, ModelingOperation::Sketch(path()));
    add(
        &mut pd,
        SWEEP,
        ModelingOperation::Loft(Loft {
            sections: sections.map(Uuid::from_u128).to_vec(),
            mode: ExtrudeMode::Add,
            owns_faces: false,
            centerline: CurveChain {
                sketch: Uuid::from_u128(PATH),
                curves: vec![Uuid::from_u128(PATH_LINE)],
            },
            points: Vec::new(),
            closed: false,
            follows_turns: false,
        }),
    );
    pd.build()
}

#[test]
fn loft_along_a_centerline_takes_sections_in_either_direction() {
    let up = lofted([1, 2]);
    let down = lofted([2, 1]);
    assert!(up.errors.is_empty(), "{:?}", up.errors);
    assert!(down.errors.is_empty(), "{:?}", down.errors);
    assert!(up.shape.volume() > 0.5, "{}", up.shape.volume());
    assert!(close(up.shape.volume(), down.shape.volume(), 1e-6));
    let start_cap = |built: &BuiltModel| {
        built.shape.faces().map(|f| Shape::from_face(&f)).find(|f| {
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
    };
    // The start cap lies on the first section in loft order.
    let z = |built: &BuiltModel| {
        start_cap(built)
            .and_then(|f| f.bounding_box())
            .map(|(min, _)| min[2])
    };
    assert_eq!(z(&up).map(f64::round), Some(0.0));
    assert_eq!(z(&down).map(f64::round), Some(2.0));
}

#[test]
fn a_loft_whose_centerline_lost_its_curves_saves_without_one() {
    let loft = Loft {
        sections: vec![Uuid::from_u128(1), Uuid::from_u128(2)],
        mode: ExtrudeMode::Add,
        owns_faces: false,
        centerline: CurveChain {
            sketch: Uuid::from_u128(PATH),
            curves: Vec::new(),
        },
        points: Vec::new(),
        closed: false,
        follows_turns: false,
    };
    let saved = serde_json::to_value(&loft).expect("the loft serializes");
    assert!(saved.get("centerline").is_none(), "{saved}");
}
