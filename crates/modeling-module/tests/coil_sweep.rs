use modeling_module::operation::coil::{Coil, CoilSection, CoilSize};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::step_error::{ProfileError, ProfileFeature, WalkError};
use nalgebra::{Point3, Vector3};
use occara::shape::{PointState, Shape};
use std::collections::BTreeMap;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

/// How far a coil's change of volume may lie from the estimate of its samples, as a share of its volume.
const TOLERANCE: f64 = 0.03;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Body {
    Rod,
    /// A tube with a bore, as long as given in tenths of a millimetre.
    Bore(u32),
    BoxEdge,
    /// The bore of 30 mm with a bar of its own inside it.
    TwoBodies,
}

#[derive(Debug, Clone, Copy)]
struct Case {
    body: Body,
    /// The coil's diameter less the bore's or rod's, in halves of the section size.
    offset: i32,
    pitch: f64,
    section: CoilSection,
    section_size: f64,
    revolutions: f64,
    mode: ExtrudeMode,
}

enum Outcome {
    Failed,
    Agreed,
    /// A result the step should not have given, with what was wrong.
    Wrong(String),
}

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
    depth: Option<f64>,
    mode: ExtrudeMode,
) {
    add(pd, id - 100, ModelingOperation::Sketch(sketch));
    add(
        pd,
        id,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(id - 100),
            extent: depth.map_or(ExtrudeExtent::ThroughAll, |depth| ExtrudeExtent::Blind {
                depth,
            }),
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

/// The model of `body` with the axis a coil about it takes, where that axis starts and which way it reaches out first.
fn model(body: Body) -> (PersistentData, Axis, Point3<f64>) {
    let mut pd = PersistentData::default();
    let z = Axis::world(WorldAxis::Z);
    match body {
        Body::Rod => {
            extrude(
                &mut pd,
                200,
                circle_sketch(3.0),
                Some(30.0),
                ExtrudeMode::Add,
            );
            (pd, z, Point3::origin())
        }
        Body::Bore(tenths) => {
            let length = f64::from(tenths) / 10.0;
            extrude(
                &mut pd,
                200,
                circle_sketch(5.0),
                Some(length),
                ExtrudeMode::Add,
            );
            extrude(
                &mut pd,
                220,
                circle_sketch(3.0),
                None,
                ExtrudeMode::Subtract,
            );
            (pd, z, Point3::origin())
        }
        Body::TwoBodies => {
            let (mut pd, axis, origin) = model(Body::Bore(300));
            let bar = rect_sketch(SketchPlane::World(Plane::XY), 10, (2.0, -0.5), (2.9, 0.5));
            extrude(&mut pd, 240, bar, Some(30.0), ExtrudeMode::NewBody);
            (pd, axis, origin)
        }
        Body::BoxEdge => {
            let square = rect_sketch(SketchPlane::World(Plane::XY), 10, (-3.0, -3.0), (3.0, 3.0));
            extrude(&mut pd, 200, square, Some(30.0), ExtrudeMode::Add);
            let built = pd.build();
            let edge = built
                .shape
                .edges()
                .map(|edge| Shape::from_edge(&edge))
                .find(|edge| {
                    let (a, b) = edge.as_edge().and_then(|e| e.endpoints()).unwrap();
                    (a.point().x() - 3.0).abs() < 1e-9
                        && (a.point().y() - 3.0).abs() < 1e-9
                        && (b.point().x() - 3.0).abs() < 1e-9
                        && (b.point().y() - 3.0).abs() < 1e-9
                })
                .expect("the box has an upright edge at x 3, y 3");
            let axis = Axis::picked(AxisRef::Edge(Box::new(
                built.names.reference(&edge, &built.shape).unwrap(),
            )));
            (pd, axis, Point3::new(3.0, 3.0, 0.0))
        }
    }
}

/// The diameter a coil's offsets count from: twice the rod's or bore's radius, or the box's half width.
fn reference_diameter(body: Body) -> f64 {
    match body {
        Body::BoxEdge => 3.0,
        _ => 6.0,
    }
}

/// Whether the coil of `case` fails with the boolean message or changes the volume by what its samples estimate.
fn check(case: Case) -> Outcome {
    let (mut pd, axis, origin) = model(case.body);
    let coil = Coil {
        axis: Some(axis),
        diameter: reference_diameter(case.body) + f64::from(case.offset) * case.section_size / 2.0,
        revolutions: case.revolutions,
        size: CoilSize::Pitch { pitch: case.pitch },
        section: case.section,
        section_size: case.section_size,
        mode: case.mode,
        profile: None,
    };
    let before = pd.build().shape;
    let area = match case.section {
        CoilSection::Circle => PI * (case.section_size / 2.0).powi(2),
        CoilSection::Square => case.section_size.powi(2),
        CoilSection::Sketch => unreachable!("the cases sweep circles and squares"),
    };
    // A helical sweep's volume is its section's area times the path of the section's center around the axis.
    let tool = area * PI * coil.diameter * coil.revolutions;
    let samples = coil.samples(origin, Vector3::z(), Vector3::x(), 12_000);
    if samples.is_empty() {
        return Outcome::Wrong("no samples".into());
    }
    let points: Vec<[f64; 3]> = samples.iter().map(|(p, _)| [p.x, p.y, p.z]).collect();
    let states = before.classify_points(&points, 1e-7).unwrap();
    let (mut inside, mut total) = (0.0, 0.0);
    for (state, (_, weight)) in states.iter().zip(&samples) {
        if *state == PointState::Inside {
            inside += weight;
        }
        total += weight;
    }
    if states.len() != samples.len() || !total.is_finite() || total <= 0.0 {
        return Outcome::Wrong(format!(
            "{} points classified, weight {total}",
            states.len()
        ));
    }
    let share = inside / total;
    add(&mut pd, 300, ModelingOperation::Coil(coil));
    let built = pd.build();
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    if errors
        == [&WalkError::Profile(ProfileError::Boolean(
            ProfileFeature::Coil,
        ))]
    {
        return Outcome::Failed;
    }
    if !errors.is_empty() {
        return Outcome::Wrong(format!("{errors:?}"));
    }
    if !built.shape.is_valid() {
        return Outcome::Wrong("invalid".into());
    }
    if built.shape.has_two_sided_face(2.5e-5) {
        return Outcome::Wrong("a face with the same side on both sides".into());
    }
    let volume = |shape: &Shape| shape.measures().expect("the body can be measured").volume;
    let volumes: Vec<f64> = built.shape.solids().iter().map(volume).collect();
    if volumes.iter().any(|v| *v <= 0.0) {
        return Outcome::Wrong(format!("{volumes:?}"));
    }
    let changed = volumes.iter().sum::<f64>() - volume(&before);
    let expected = match case.mode {
        ExtrudeMode::Subtract => -tool * share,
        _ => tool * (1.0 - share),
    };
    if !changed.is_finite()
        || !expected.is_finite()
        || (changed - expected).abs() > tool * TOLERANCE
    {
        return Outcome::Wrong(format!(
            "changed {changed}, estimated {expected} of {tool}, warnings {:?}",
            built.warnings
        ));
    }
    Outcome::Agreed
}

/// Checks every case, printing how many failed cleanly by kind and failing on every wrong one.
fn sweep(cases: &[Case]) {
    let mut failed: BTreeMap<String, u32> = BTreeMap::new();
    let mut wrong = Vec::new();
    for case in cases {
        match check(*case) {
            Outcome::Failed => {
                let kind = format!(
                    "{:?} offset {} {:?} {} turns {:?}",
                    case.body, case.offset, case.section, case.revolutions, case.mode
                );
                *failed.entry(kind).or_default() += 1;
            }
            Outcome::Wrong(what) => wrong.push(format!("{case:?}: {what}")),
            Outcome::Agreed => {}
        }
    }
    let count: u32 = failed.values().sum();
    println!(
        "{} cases, {count} failed with the boolean message",
        cases.len()
    );
    for (kind, n) in failed {
        println!("  {n}: {kind}");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn case(body: Body, offset: i32, revolutions: f64, mode: ExtrudeMode) -> Case {
    Case {
        body,
        offset,
        pitch: 1.5,
        section: CoilSection::Circle,
        section_size: 0.6,
        revolutions,
        mode,
    }
}

#[test]
fn coils_on_a_few_bodies_are_right_or_fail_cleanly() {
    let mut cases = Vec::new();
    for mode in [ExtrudeMode::Add, ExtrudeMode::Subtract] {
        cases.push(case(Body::Bore(310), 1, 25.0, mode));
        cases.push(case(Body::BoxEdge, 0, 5.0, mode));
    }
    // The kernel's face merge meets a zero direction here.
    cases.push(case(Body::Rod, 2, 20.0, ExtrudeMode::Subtract));
    // A square's outer side on the rod's surface, and its inner side on it.
    for (offset, mode) in [(-2, ExtrudeMode::Subtract), (2, ExtrudeMode::Add)] {
        cases.push(Case {
            section: CoilSection::Square,
            ..case(Body::Rod, offset, 5.0, mode)
        });
    }
    sweep(&cases);
}

#[test]
#[ignore = "too slow for a debug build, run with `cargo make geometry-sweeps`"]
fn coils_on_every_body_are_right_or_fail_cleanly() {
    let mut cases = Vec::new();
    let bodies = [
        Body::Rod,
        Body::Bore(300),
        Body::Bore(310),
        Body::BoxEdge,
        Body::TwoBodies,
    ];
    let sections = [
        (CoilSection::Circle, 0.6),
        (CoilSection::Square, 0.6),
        (CoilSection::Circle, 1.0),
    ];
    for body in bodies {
        for offset in [-2, -1, 0, 1, 2, 4] {
            for pitch in [1.5, 2.0] {
                for (section, section_size) in sections {
                    // Five turns, as many as reach the end of 30 mm, and five more.
                    for revolutions in [5.0, 30.0 / pitch, 30.0 / pitch + 5.0] {
                        for mode in [ExtrudeMode::Add, ExtrudeMode::Subtract] {
                            cases.push(Case {
                                body,
                                offset,
                                pitch,
                                section,
                                section_size,
                                revolutions,
                                mode,
                            });
                        }
                    }
                }
            }
        }
    }
    sweep(&cases);
}
