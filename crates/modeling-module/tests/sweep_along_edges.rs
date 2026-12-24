//! Sweeps along edges of the body and curves of several sketches.
#![expect(
    clippy::disallowed_methods,
    reason = "expected values come from the platform's math library"
)]

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::{PartLength, PathCurve, RoundProfile, Sweep, SweepPart};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::{PathError, ProfileError, WalkError};
use modeling_module::topo::name::{NameTag, TopoRef};
use occara::shape::Shape;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const BOX: u128 = 1000;
const EXTRUDE: u128 = 1001;
const ROUNDING: u128 = 1002;
const PROFILE: u128 = 1003;
const SWEEP: u128 = 1004;
const HEIGHT: f64 = 20.0;
const ROUND: f64 = 5.0;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// The base of the test box: `width` x 40 and 20 high, with one corner on the origin.
fn sharp_box(width: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let base = rect_sketch(SketchPlane::World(Plane::XY), 1, (0.0, 0.0), (width, 40.0));
    add(&mut pd, BOX, ModelingOperation::Sketch(base));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(BOX),
            extent: ExtrudeExtent::Blind { depth: HEIGHT },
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

/// References to the edges of `built` whose middle `keep` takes.
fn edges_where(built: &BuiltModel, keep: impl Fn([f64; 3]) -> bool) -> Vec<TopoRef> {
    let mut found: Vec<TopoRef> = Vec::new();
    for edge in built.shape.edges() {
        let Some(middle) = edge.centroid() else {
            continue;
        };
        if keep([middle.x(), middle.y(), middle.z()]) {
            let edge = built
                .names
                .reference(&Shape::from_edge(&edge), &built.shape)
                .expect("every edge has a name");
            if !found.contains(&edge) {
                found.push(edge);
            }
        }
    }
    found
}

/// [`sharp_box`] with its upright edges rounded.
fn rounded_box(width: f64) -> PersistentData {
    let mut pd = sharp_box(width);
    let upright = edges_where(&pd.build(), |[_, _, z]| (z - HEIGHT / 2.0).abs() < 1e-6);
    assert_eq!(upright.len(), 4);
    add(
        &mut pd,
        ROUNDING,
        ModelingOperation::Fillet(Fillet {
            radius: ROUND,
            target: FilletTarget::Edges(upright),
            end: None,
            more_sets: Vec::new(),
        }),
    );
    pd
}

fn rim(built: &BuiltModel) -> Vec<TopoRef> {
    edges_where(built, |[_, _, z]| (z - HEIGHT).abs() < 1e-6)
}

fn along(edges: &[TopoRef]) -> Vec<PathCurve> {
    (0..)
        .zip(edges)
        .map(|(i, edge)| PathCurve::Edge {
            id: id(5000 + i),
            reference: Box::new(edge.clone()),
        })
        .collect()
}

/// Length around the rim of a box as wide as `width`, moved out by `out`.
fn rim_length(width: f64, out: f64) -> f64 {
    2.0 * (width + 40.0 - 4.0 * ROUND) + TAU * (ROUND + out)
}

fn sketch(
    plane: SketchPlane,
    points: &[(u128, (f64, f64))],
    entities: Vec<(u128, SketchEntity)>,
) -> Sketch {
    Sketch {
        plane,
        points: points
            .iter()
            .map(|(point, (x, y))| {
                (
                    id(*point),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: entities.into_iter().map(|(e, s)| (id(e), s)).collect(),
        ..rect_sketch(SketchPlane::World(Plane::XY), 1, (0.0, 0.0), (1.0, 1.0))
    }
}

fn line(start: u128, end: u128) -> SketchEntity {
    SketchEntity::Line {
        start: id(start),
        end: id(end),
    }
}

/// An arc running counterclockwise from `start` to `end`.
fn arc(center: u128, start: u128, end: u128) -> SketchEntity {
    SketchEntity::Arc {
        center: id(center),
        start: id(start),
        end: id(end),
    }
}

/// A circle of `radius` on the plane x = `x`, around the point at `y` and `z`.
fn disc(x: f64, (y, z): (f64, f64), radius: f64) -> Sketch {
    sketch(
        SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::YZ)),
            distance: x,
        },
        &[(200, (y, z))],
        vec![(
            201,
            SketchEntity::Circle {
                center: id(200),
                radius,
            },
        )],
    )
}

/// Adds `profile` and its sweep along `curves` to `pd`.
fn sweep(pd: &mut PersistentData, profile: Sketch, curves: Vec<PathCurve>, mode: ExtrudeMode) {
    add(pd, PROFILE, ModelingOperation::Sketch(profile));
    let mut sweep = Sweep {
        profile_sketch: id(PROFILE),
        mode,
        ..Sweep::default()
    };
    sweep.set_path_curves(curves);
    add(pd, SWEEP, ModelingOperation::Sweep(sweep));
}

fn errors(built: &BuiltModel) -> Vec<WalkError> {
    built.errors.iter().map(|e| e.error.clone()).collect()
}

/// The volume of the solids, once nothing failed.
#[track_caller]
fn volumes(built: &BuiltModel) -> Vec<f64> {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mut volumes: Vec<f64> = built.shape.solids().iter().map(Shape::volume).collect();
    volumes.sort_by(f64::total_cmp);
    volumes
}

#[track_caller]
fn assert_close(value: f64, expected: f64) {
    assert!(
        (value - expected).abs() < 1e-3 * expected,
        "{value} instead of {expected}"
    );
}

#[test]
fn a_disc_swept_around_a_rim_has_its_area_times_the_rims_length() {
    let mut pd = rounded_box(60.0);
    let edges = rim(&pd.build());
    assert_eq!(edges.len(), 8);
    sweep(
        &mut pd,
        disc(30.0, (0.0, HEIGHT), 1.0),
        along(&edges),
        ExtrudeMode::NewBody,
    );
    let built = pd.build();
    let volumes = volumes(&built);
    assert_eq!(volumes.len(), 2);
    assert_close(volumes[0], PI * rim_length(60.0, 0.0));
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let mut swept: Vec<Uuid> = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .filter_map(|name| match name.tag {
            NameTag::SweepSide { path, .. } => Some(path.entity),
            _ => None,
        })
        .collect();
    swept.sort_unstable();
    let ids: Vec<Uuid> = (5000..5008).map(id).collect();
    assert_eq!(swept, ids, "each edge names the face swept along it");
}

#[test]
fn the_chain_of_a_rim_edge_is_the_whole_rim() {
    let built = rounded_box(60.0).build();
    let edges = rim(&built);
    for edge in &edges {
        let chain = built.edge_chain(edge);
        assert_eq!(chain.len(), 8);
        assert!(edges.iter().all(|e| chain.contains(e)));
    }
    let upright = edges_where(&built, |[_, _, z]| (z - HEIGHT / 2.0).abs() < 1e-6);
    assert_eq!(upright.len(), 8);
    assert_eq!(built.edge_chain(&upright[0]), upright[..1]);
    let sharp = sharp_box(60.0).build();
    let edges = rim(&sharp);
    assert_eq!(sharp.edge_chain(&edges[0]), edges[..1]);
}

/// A closed edge carries on into itself, and a chain never runs along a seam.
#[test]
fn the_chain_of_a_circle_is_the_circle() {
    let mut pd = PersistentData::default();
    let base = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..disc(0.0, (0.0, 0.0), 10.0)
    };
    add(&mut pd, BOX, ModelingOperation::Sketch(base));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(BOX),
            extent: ExtrudeExtent::Blind { depth: HEIGHT },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
    let edges = rim(&pd.build());
    assert_eq!(edges.len(), 1);
    assert_eq!(pd.build().edge_chain(&edges[0]), edges);
    let profile = sketch(
        SketchPlane::World(Plane::XZ),
        &[(200, (10.0, HEIGHT))],
        vec![(
            201,
            SketchEntity::Circle {
                center: id(200),
                radius: 1.0,
            },
        )],
    );
    sweep(&mut pd, profile, along(&edges), ExtrudeMode::NewBody);
    assert_close(volumes(&pd.build())[0], PI * TAU * 10.0);
}

/// A line of one sketch, an arc of another and an edge of the box join into one path.
#[test]
fn a_path_through_two_sketches_and_an_edge_builds_in_any_pick_order() {
    let mut pd = sharp_box(60.0);
    let edges = edges_where(&pd.build(), |[x, y, z]| {
        (x - 30.0).abs() < 1e-6 && y.abs() < 1e-6 && (z - HEIGHT).abs() < 1e-6
    });
    assert_eq!(edges.len(), 1);
    // The arc carries on from the edge at x = 60 in the plane of the box's front.
    let bend = sketch(
        SketchPlane::World(Plane::XZ),
        &[
            (300, (60.0, HEIGHT + 10.0)),
            (301, (60.0, HEIGHT)),
            (302, (70.0, HEIGHT + 10.0)),
        ],
        vec![(303, arc(300, 301, 302))],
    );
    let riser = sketch(
        SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::YZ)),
            distance: 70.0,
        },
        &[(310, (0.0, HEIGHT + 10.0)), (311, (0.0, HEIGHT + 40.0))],
        vec![(312, line(310, 311))],
    );
    add(&mut pd, 2000, ModelingOperation::Sketch(bend));
    add(&mut pd, 2001, ModelingOperation::Sketch(riser));
    let curves = [
        along(&edges).remove(0),
        PathCurve::Sketch {
            sketch: id(2000),
            curve: id(303),
        },
        PathCurve::Sketch {
            sketch: id(2001),
            curve: id(312),
        },
    ];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut pd = pd.clone();
        sweep(
            &mut pd,
            disc(0.0, (0.0, HEIGHT), 1.0),
            order.map(|i| curves[i].clone()).to_vec(),
            ExtrudeMode::NewBody,
        );
        let volumes = volumes(&pd.build());
        assert_close(volumes[0], PI * (60.0 + 10.0 * FRAC_PI_2 + 30.0));
    }
}

#[test]
fn a_path_that_does_not_join_says_why() {
    let mut pd = sharp_box(60.0);
    let edges = rim(&pd.build());
    let profile = disc(30.0, (0.0, HEIGHT), 1.0);
    sweep(&mut pd, profile, along(&edges), ExtrudeMode::Subtract);
    assert_eq!(
        errors(&pd.build()),
        [WalkError::Profile(ProfileError::Path(
            PathError::EdgeCorner
        ))]
    );
    let mut pd = rounded_box(60.0);
    let edges = rim(&pd.build());
    let straight = edges_where(&pd.build(), |[x, _, z]| {
        (x - 30.0).abs() < 1e-6 && (z - HEIGHT).abs() < 1e-6
    });
    assert_eq!((edges.len(), straight.len()), (8, 2));
    let profile = disc(30.0, (0.0, HEIGHT), 1.0);
    sweep(&mut pd, profile, along(&straight), ExtrudeMode::Subtract);
    assert_eq!(
        errors(&pd.build()),
        [WalkError::Profile(ProfileError::Path(PathError::Gap))]
    );
}

#[test]
fn a_lost_edge_is_counted() {
    let mut pd = rounded_box(60.0);
    let mut curves = along(&rim(&pd.build()));
    for curve in &mut curves[..2] {
        if let PathCurve::Edge { reference, .. } = curve {
            reference.name.step = id(77);
            reference.adjacency.clear();
            reference.fingerprint.centroid = [900.0; 3];
        }
    }
    let profile = disc(30.0, (0.0, HEIGHT), 1.0);
    sweep(&mut pd, profile, curves, ExtrudeMode::Subtract);
    let built = pd.build();
    assert_eq!(
        errors(&built),
        [WalkError::Profile(ProfileError::MissingPathEdges {
            lost: 2,
            of: 8
        })]
    );
    assert_eq!(
        built.errors[0].to_string(),
        "2 of the 8 path curves are edges no longer in the model. Pick the path again."
    );
}

/// A prism on the plane z = `z` with the corners `outline`.
fn prism(
    pd: &mut PersistentData,
    outline: [(f64, f64); 4],
    (z, height): (f64, f64),
    mode: ExtrudeMode,
) {
    let points: Vec<(u128, (f64, f64))> = (400..).zip(outline).collect();
    let sides = (0..4).map(|i| (410 + i, line(400 + i, 400 + (i + 1) % 4)));
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: z,
    };
    let base = sketch(plane, &points, sides.collect());
    add(pd, 2000, ModelingOperation::Sketch(base));
    add(
        pd,
        2001,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(2000),
            extent: ExtrudeExtent::Blind { depth: height },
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

/// Cuts a notch 4 mm wide through the front rim edge, which runs from x = 5 to 55.
fn notch(pd: &mut PersistentData) {
    let outline = [(48.0, -1.0), (52.0, -1.0), (52.0, 5.0), (48.0, 5.0)];
    prism(pd, outline, (0.0, HEIGHT), ExtrudeMode::Subtract);
}

#[test]
fn a_rim_edge_split_by_an_earlier_notch_fails_the_groove() {
    for mode in [ExtrudeMode::Subtract, ExtrudeMode::NewBody] {
        let mut pd = rounded_box(60.0);
        let edges = rim(&pd.build());
        notch(&mut pd);
        sweep(&mut pd, disc(30.0, (0.0, HEIGHT), 1.0), along(&edges), mode);
        let built = pd.build();
        assert_eq!(
            errors(&built),
            [WalkError::Profile(ProfileError::Path(PathError::EdgeSplit))]
        );
        assert_eq!(
            built.errors[0].to_string(),
            "An edge of the path was split by an earlier step. Pick the path again."
        );
        assert!(edges[1..].iter().any(|edge| built.holds_edge(edge)));
        assert!(!edges.iter().all(|edge| built.holds_edge(edge)));
    }
}

/// A block standing on the top with a corner on the rim splits the edge and leaves its pieces touching.
#[test]
fn a_rim_edge_split_into_touching_pieces_is_followed_whole() {
    let mut pd = rounded_box(60.0);
    let edges = rim(&pd.build());
    let outline = [(30.0, 0.0), (35.0, 5.0), (30.0, 10.0), (25.0, 5.0)];
    prism(&mut pd, outline, (HEIGHT, 5.0), ExtrudeMode::Add);
    let split = edges_where(&pd.build(), |[_, y, z]| {
        y.abs() < 1e-6 && (z - HEIGHT).abs() < 1e-6
    });
    assert_eq!(split.len(), 2);
    let profile = disc(20.0, (0.0, HEIGHT), 1.0);
    sweep(&mut pd, profile, along(&edges), ExtrudeMode::NewBody);
    let built = pd.build();
    assert_close(volumes(&built)[0], PI * rim_length(60.0, 0.0));
}

/// A piece picked after the split is an edge like any other, also once the box grows.
#[test]
fn a_piece_picked_after_the_split_stays_that_piece() {
    let notched = |width: f64| {
        let mut pd = rounded_box(width);
        notch(&mut pd);
        pd
    };
    let long = edges_where(&notched(60.0).build(), |[x, y, z]| {
        x < 48.0 && y.abs() < 1e-6 && (z - HEIGHT).abs() < 1e-6
    });
    assert_eq!(long.len(), 1);
    let short = edges_where(&notched(60.0).build(), |[x, y, z]| {
        x > 52.0 && y.abs() < 1e-6 && (z - HEIGHT).abs() < 1e-6
    });
    assert_eq!(short.len(), 1);
    for (edge, x, lengths) in [(&long, 20.0, [43.0, 43.0]), (&short, 54.0, [3.0, 23.0])] {
        for (width, length) in [60.0, 80.0].into_iter().zip(lengths) {
            let mut pd = notched(width);
            assert!(pd.build().holds_edge(&edge[0]));
            let profile = disc(x, (0.0, HEIGHT), 0.5);
            sweep(&mut pd, profile, along(edge), ExtrudeMode::NewBody);
            assert_close(volumes(&pd.build())[0], PI * 0.25 * length);
        }
    }
}

/// The groove and a fillet on its edge follow the rim of a box made wider.
#[test]
fn a_groove_and_a_fillet_on_it_follow_a_wider_box() {
    let groove = |width: f64, edges: &[TopoRef]| {
        let mut pd = rounded_box(width);
        sweep(
            &mut pd,
            disc(30.0, (0.0, HEIGHT), 1.0),
            along(edges),
            ExtrudeMode::Subtract,
        );
        pd
    };
    let edges = rim(&rounded_box(60.0).build());
    let pd = groove(60.0, &edges);
    let built = pd.build();
    let quarter = |width| PI / 4.0 * rim_length(width, -4.0 / (3.0 * PI));
    let solid = |width: f64| (width * 40.0 - (4.0 - PI) * ROUND * ROUND) * HEIGHT;
    let cut = solid(60.0) - volumes(&built)[0];
    assert_close(cut, quarter(60.0));
    let lip = edges_where(&built, |[x, y, z]| {
        (x - 30.0).abs() < 1e-6 && (y - 1.0).abs() < 1e-3 && (z - HEIGHT).abs() < 1e-6
    });
    assert_eq!(lip.len(), 1);
    let mut wider = groove(80.0, &edges);
    assert_close(solid(80.0) - volumes(&wider.build())[0], quarter(80.0));
    add(
        &mut wider,
        1005,
        ModelingOperation::Fillet(Fillet {
            radius: 0.2,
            target: FilletTarget::Edges(lip),
            end: None,
            more_sets: Vec::new(),
        }),
    );
    let built = wider.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .any(|name| name.step == id(1005)));
}

/// An arc edge whose circle crosses the profile's plane beside the arc is turned to start on it, like a sketched arc.
#[test]
fn an_arc_edge_off_the_profile_plane_is_turned_to_it() {
    let mut pd = rounded_box(60.0);
    let corner = edges_where(&pd.build(), |[x, y, z]| {
        x < ROUND && y < ROUND && (z - HEIGHT).abs() < 1e-6
    });
    assert_eq!(corner.len(), 1);
    // The arc runs from (0, 5) to (5, 0), the plane x = 8 cuts its circle at y = 1 and y = 9.
    let profile = disc(8.0, (1.0, HEIGHT + 10.0), 0.5);
    sweep(&mut pd, profile, along(&corner), ExtrudeMode::NewBody);
    let built = pd.build();
    let volume = volumes(&built)[0];
    // The disc stands slanted across the arc, so less than its full area sweeps along.
    let across = 3.0f64.atan2(4.0).cos();
    assert_close(volume, PI * 0.25 * across * ROUND * FRAC_PI_2);
}

/// Three sketches whose curves close through three planes, which brings a profile back a quarter turn on.
fn path_through_three_planes() -> (PersistentData, Vec<PathCurve>) {
    let mut pd = PersistentData::default();
    // From (20, 0) along the first axis around to (0, 20) along the second.
    let points = |base: u128, swap: bool| -> Vec<(u128, (f64, f64))> {
        (base..)
            .zip([
                (20.0, 0.0),
                (20.0, 5.0),
                (20.0, 10.0),
                (10.0, 10.0),
                (10.0, 20.0),
                (0.0, 20.0),
            ])
            .map(|(i, (x, y))| (i, if swap { (y, x) } else { (x, y) }))
            .collect()
    };
    let mut curves = Vec::new();
    for (i, (plane, swap)) in (0..).zip([(Plane::XY, false), (Plane::YZ, false), (Plane::XZ, true)])
    {
        let base = 100 * (i + 1);
        let ends = |a, b| if swap { (b, a) } else { (a, b) };
        let (a, b) = ends(base, base + 2);
        let (c, d) = ends(base + 5, base + 3);
        let quarter = sketch(
            SketchPlane::World(plane),
            &points(base, swap),
            vec![
                (base + 10, arc(base + 1, a, b)),
                (base + 11, line(base + 2, base + 3)),
                (base + 12, arc(base + 4, c, d)),
            ],
        );
        add(&mut pd, 2000 + i, ModelingOperation::Sketch(quarter));
        curves.extend((10..13).map(|e| PathCurve::Sketch {
            sketch: id(2000 + i),
            curve: id(base + e),
        }));
    }
    (pd, curves)
}

#[test]
fn a_closed_path_in_no_plane_is_refused() {
    let (pd, curves) = path_through_three_planes();
    for profile in [
        rect_sketch(
            SketchPlane::Offset {
                base: Box::new(SketchPlane::World(Plane::YZ)),
                distance: 15.0,
            },
            900,
            (9.0, -0.5),
            (11.0, 0.5),
        ),
        disc(15.0, (10.0, 0.0), 1.0),
    ] {
        let mut pd = pd.clone();
        sweep(&mut pd, profile, curves.clone(), ExtrudeMode::Add);
        assert_eq!(
            errors(&pd.build()),
            [WalkError::Profile(ProfileError::TurningPath)]
        );
        // Without its last curve the path has two ends.
        let mut open = pd.clone();
        let ModelingOperation::Sweep(mut step) = open
            .steps()
            .iter()
            .find(|s| s.id == id(SWEEP))
            .expect("the sweep is there")
            .operation
            .clone()
        else {
            panic!("the step is a sweep");
        };
        step.along.pop();
        add(&mut open, SWEEP + 1, ModelingOperation::Sweep(step));
        assert_eq!(open.build().errors.len(), 1);
    }
}

#[test]
fn part_of_a_closed_path_in_no_plane_sweeps() {
    let (mut pd, curves) = path_through_three_planes();
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::YZ)),
        distance: 15.0,
    };
    let profile = rect_sketch(plane, 900, (9.0, -0.5), (11.0, 0.5));
    add(&mut pd, PROFILE, ModelingOperation::Sketch(profile));
    let mut half = Sweep {
        profile_sketch: id(PROFILE),
        part: Some(SweepPart {
            length: PartLength::Share(50.0),
            flipped: false,
            start: None,
        }),
        ..Sweep::default()
    };
    half.set_path_curves(curves);
    add(&mut pd, SWEEP, ModelingOperation::Sweep(half));
    let built = pd.build();
    assert_eq!(errors(&built), []);
    // Three times half a circle of radius 5, a line of 10 and a quarter of radius 10.
    let whole = 3.0 * (10.0 * PI + 10.0);
    assert_close(volumes(&built)[0], 2.0 * whole / 2.0);
}

/// The rim of a box whose top is cut round lies in no plane, but brings the profile back as it left.
#[test]
fn a_disc_runs_around_a_curved_rim() {
    let mut pd = rounded_box(60.0);
    // A cylinder along the second axis cuts the top down to 15 at both ends.
    let (reach, drop) = (30.0f64, 5.0f64);
    let radius = (reach * reach + drop * drop) / (2.0 * drop);
    let points = [
        (300, (30.0, HEIGHT - radius)),
        (
            301,
            (
                60.0 + 1.0,
                HEIGHT - radius + (radius * radius - 31.0 * 31.0).sqrt(),
            ),
        ),
        (
            302,
            (
                -1.0,
                HEIGHT - radius + (radius * radius - 31.0 * 31.0).sqrt(),
            ),
        ),
        (303, (-1.0, 40.0)),
        (304, (61.0, 40.0)),
    ];
    let above = sketch(
        SketchPlane::World(Plane::XZ),
        &points,
        vec![
            (310, arc(300, 301, 302)),
            (311, line(302, 303)),
            (312, line(303, 304)),
            (313, line(304, 301)),
        ],
    );
    add(&mut pd, 2000, ModelingOperation::Sketch(above));
    add(
        &mut pd,
        2001,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(2000),
            extent: ExtrudeExtent::ThroughAll,
            picked_mode: Some(ExtrudeMode::Subtract),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let front = edges_where(&built, |[_, y, z]| y.abs() < 1e-3 && z > 16.0);
    assert_eq!(front.len(), 1);
    let rim = built.edge_chain(&front[0]);
    assert_eq!(rim.len(), 8);
    let length: f64 = rim
        .iter()
        .filter_map(|e| built.names.resolve_single(e)?.as_edge()?.length())
        .sum();
    sweep(
        &mut pd,
        disc(30.0, (0.0, HEIGHT), 1.0),
        along(&rim),
        ExtrudeMode::NewBody,
    );
    assert_close(volumes(&pd.build())[0], PI * length);
}

#[test]
fn a_path_is_saved_in_one_sketch_where_it_can_be() {
    let curve = |sketch: u128, curve: u128| PathCurve::Sketch {
        sketch: id(sketch),
        curve: id(curve),
    };
    let mut sweep = Sweep::default();
    let own = vec![curve(1, 10), curve(1, 11)];
    sweep.set_path_curves(own.clone());
    assert_eq!((sweep.path_sketch, sweep.along.len()), (id(1), 0));
    assert_eq!(sweep.path, [id(10), id(11)]);
    assert_eq!(sweep.path_curves(), own);
    let both = vec![curve(1, 10), curve(2, 20)];
    sweep.set_path_curves(both.clone());
    assert_eq!((sweep.path.len(), &sweep.along), (0, &both));
    assert_eq!((sweep.path_curves(), sweep.path_len()), (both, 2));
    sweep.set_path_curves(vec![]);
    assert_eq!((sweep.path_len(), sweep.along.len()), (0, 0));
}

/// The sweep reads the sketches and steps of its path's curves and no longer the sketch its path was in.
#[test]
fn a_sweep_depends_on_what_its_path_holds() {
    let edge = rim(&rounded_box(60.0).build()).remove(0);
    let sweep = |curves: Vec<PathCurve>| {
        let mut sweep = Sweep {
            profile_sketch: id(PROFILE),
            path_sketch: id(9),
            path: vec![id(90)],
            ..Sweep::default()
        };
        sweep.set_path_curves(curves);
        ModelingOperation::Sweep(sweep)
    };
    let mut curves = along(std::slice::from_ref(&edge));
    curves.push(PathCurve::Sketch {
        sketch: id(8),
        curve: id(80),
    });
    let step = sweep(curves);
    assert_eq!(step.consumed_sketches(), [id(PROFILE), id(8)]);
    assert_eq!(
        step.referenced_steps(),
        [id(PROFILE), id(8), edge.name.step]
    );
    assert_eq!(
        step.pick_again(&edge),
        Some(ProfileError::MissingPath.into())
    );
}

/// Adds a sweep of `round` along `curves` to `pd`, which needs no profile sketch.
fn round_sweep(
    pd: &mut PersistentData,
    round: RoundProfile,
    curves: Vec<PathCurve>,
    mode: ExtrudeMode,
) {
    let mut sweep = Sweep {
        round: Some(round),
        mode,
        ..Sweep::default()
    };
    sweep.set_path_curves(curves);
    add(pd, SWEEP, ModelingOperation::Sweep(sweep));
}

#[test]
fn a_rod_cuts_a_groove_into_a_rim() {
    let mut pd = rounded_box(60.0);
    let before = volumes(&pd.build())[0];
    let edges = along(&rim(&pd.build()));
    let rod = RoundProfile {
        diameter: 2.0,
        wall: None,
    };
    round_sweep(&mut pd, rod, edges, ExtrudeMode::Subtract);
    let built = pd.build();
    let cut = before - volumes(&built)[0];
    // A quarter of the disc lies in the box, its centroid 4 r / 3 pi in from the rim.
    assert_close(cut, PI / 4.0 * rim_length(60.0, -4.0 / (3.0 * PI)));
}

/// A circle that comes back turned still closes.
#[test]
fn a_tube_closes_along_a_path_in_no_plane() {
    let (pd, curves) = path_through_three_planes();
    // In each plane half a circle of radius 5, a line and a quarter of radius 10.
    let length = 3.0 * (5.0 * PI + 10.0 + 10.0 * FRAC_PI_2);
    for (wall, area) in [(None, PI), (Some(0.5), PI * 0.75)] {
        let mut pd = pd.clone();
        let round = RoundProfile {
            diameter: 2.0,
            wall,
        };
        round_sweep(&mut pd, round, curves.clone(), ExtrudeMode::Add);
        let built = pd.build();
        let volumes = volumes(&built);
        assert_eq!(volumes.len(), 1);
        assert_close(volumes[0], area * length);
        assert!(built.shape.shells_are_closed());
        assert!(
            built.shape.faces().all(|face| {
                let name = built.names.name_of(&Shape::from_face(&face));
                name.is_some_and(|name| matches!(name.tag, NameTag::SweepSide { .. }))
            }),
            "only faces along the path are left"
        );
    }
}

/// [`path_through_three_planes`], but the path leaves two of the planes through necks 4 mm wide.
fn path_through_necks() -> (PersistentData, Vec<PathCurve>, f64) {
    const BULB: f64 = 6.0;
    let far = 80.0f64.sqrt();
    let narrow = [
        (20.0, 0.0),
        (20.0, -6.0),
        (20.0 + far / 2.0, -2.0),
        (20.0 + far, 2.0),
        (20.0 + far / 2.0, 6.0),
        (20.0, 10.0),
        (20.0, 4.0),
        (16.0, 4.0),
        (16.0, 20.0),
        (0.0, 20.0),
    ];
    let wide = [
        (20.0, 0.0),
        (20.0, 5.0),
        (20.0, 10.0),
        (10.0, 10.0),
        (10.0, 20.0),
        (0.0, 20.0),
    ];
    let mut pd = PersistentData::default();
    let mut curves = Vec::new();
    for (n, plane, swap, points) in [
        (0, Plane::XY, false, &narrow[..]),
        (1, Plane::YZ, false, &narrow[..]),
        (2, Plane::XZ, true, &wide[..]),
    ] {
        let base = 100 * (n + 1);
        // Swapping the coordinates mirrors the arcs, which then run the other way.
        let turn = |center: u128, start: u128, end: u128| {
            let (start, end) = if swap { (end, start) } else { (start, end) };
            arc(base + center, base + start, base + end)
        };
        let shapes = if points.len() == wide.len() {
            vec![turn(1, 0, 2), line(base + 2, base + 3), turn(4, 5, 3)]
        } else {
            vec![
                turn(1, 2, 0),
                turn(3, 2, 4),
                turn(5, 6, 4),
                line(base + 6, base + 7),
                turn(8, 9, 7),
            ]
        };
        let points: Vec<_> = (base..)
            .zip(points)
            .map(|(i, &(x, y))| (i, if swap { (y, x) } else { (x, y) }))
            .collect();
        let shapes: Vec<_> = (base + 50..).zip(shapes).collect();
        curves.extend(shapes.iter().map(|(e, _)| PathCurve::Sketch {
            sketch: id(2000 + n),
            curve: id(*e),
        }));
        let drawn = sketch(SketchPlane::World(plane), &points, shapes);
        add(&mut pd, 2000 + n, ModelingOperation::Sketch(drawn));
    }
    let bulb = TAU - 2.0 * 4.0f64.atan2(far / 2.0);
    let neck = 2.0 * (far / 2.0).atan2(4.0);
    let narrow = BULB * (bulb + neck) + 4.0 + 16.0 * FRAC_PI_2;
    let wide = 5.0 * PI + 10.0 + 10.0 * FRAC_PI_2;
    (pd, curves, 2.0 * narrow + wide)
}

#[test]
fn a_rod_running_into_itself_along_a_path_in_no_plane_says_so() {
    let (pd, mut curves, length) = path_through_necks();
    // From the middle of one neck, which ends the first half in the middle of the other, so
    // neither half runs into itself.
    curves.rotate_left(1);
    let along_necks = |diameter| {
        let mut pd = pd.clone();
        let rod = RoundProfile {
            diameter,
            wall: None,
        };
        round_sweep(&mut pd, rod, curves.clone(), ExtrudeMode::Add);
        pd.build()
    };
    assert_close(volumes(&along_necks(3.0))[0], PI * 2.25 * length);
    assert_eq!(
        errors(&along_necks(4.5)),
        [WalkError::Profile(ProfileError::SweepSelfIntersects)]
    );
}
