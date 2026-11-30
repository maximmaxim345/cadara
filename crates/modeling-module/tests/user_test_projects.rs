//! The projects of the user test of 2026-11-30 open and build every step as
//! that test build did, and no step gives two of its subshapes one name.

mod common;

use common::assert_numbered_apart;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::session_data::Rollback;
use modeling_module::topo::name::{Fingerprint, GeometryKey, TopoName};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::ModelingModule;
use occara::shape::Shape;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Step name, solids, volume and bounding box after the step.
type Expected = (&'static str, usize, f64, Option<[f64; 6]>);

/// `drybox-1.log` step by step, `drybox.log` holds its first 23 steps.
const DRYBOX_1: &[Expected] = &[
    ("Sketch 1", 0, 0.0000, None),
    (
        "Extrude 1",
        1,
        11716.8840,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 90.000]),
    ),
    (
        "Sketch 2",
        1,
        11716.8840,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 90.000]),
    ),
    (
        "Extrude 2",
        1,
        28059.4489,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 90.000]),
    ),
    (
        "Sketch 3",
        1,
        28059.4489,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 90.000]),
    ),
    (
        "Extrude 3",
        1,
        57326.9188,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 108.000]),
    ),
    (
        "Chamfer 1",
        1,
        58247.3400,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 108.000]),
    ),
    (
        "Chamfer 2",
        1,
        61813.5713,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 108.000]),
    ),
    (
        "Sketch 4",
        1,
        61813.5713,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 108.000]),
    ),
    (
        "Extrude 4",
        4,
        82592.0130,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 108.000]),
    ),
    (
        "Sketch 5",
        4,
        82592.0130,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 108.000]),
    ),
    (
        "Revolve 1",
        4,
        81398.0114,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 108.000]),
    ),
    (
        "Sketch 6",
        4,
        81398.0114,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 108.000]),
    ),
    (
        "Extrude 5",
        4,
        57633.4338,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 108.000]),
    ),
    (
        "Sketch 7",
        4,
        57633.4338,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 108.000]),
    ),
    (
        "Sketch 8",
        4,
        57633.4338,
        Some([-26.300, -26.300, 0.000, 26.300, 26.300, 108.000]),
    ),
    (
        "Extrude 6",
        4,
        65486.5358,
        Some([-30.000, -30.000, 0.000, 30.000, 30.000, 108.000]),
    ),
    (
        "Sketch 9",
        4,
        65486.5358,
        Some([-30.000, -30.000, 0.000, 30.000, 30.000, 108.000]),
    ),
    (
        "Extrude 7",
        4,
        97295.1614,
        Some([-105.000, -105.000, 0.000, 105.000, 105.000, 108.000]),
    ),
    (
        "Sketch 10",
        4,
        97295.1614,
        Some([-105.000, -105.000, 0.000, 105.000, 105.000, 108.000]),
    ),
    (
        "Extrude 8",
        4,
        110088.5592,
        Some([-105.000, -105.000, 0.000, 105.000, 105.000, 108.000]),
    ),
    (
        "Sketch 11",
        4,
        110088.5592,
        Some([-105.000, -105.000, 0.000, 105.000, 105.000, 108.000]),
    ),
    (
        "Extrude 9",
        4,
        140394.1212,
        Some([-105.000, -105.000, 0.000, 105.000, 105.000, 108.000]),
    ),
    (
        "Sketch 12",
        4,
        140394.1212,
        Some([-105.000, -105.000, 0.000, 105.000, 105.000, 108.000]),
    ),
    (
        "Revolve 2",
        4,
        144352.9536,
        Some([-105.000, -115.000, 0.0, 105.000, 105.000, 108.000]),
    ),
    (
        "Sketch 13",
        4,
        144352.9536,
        Some([-105.000, -115.000, 0.0, 105.000, 105.000, 108.000]),
    ),
    (
        "Sketch 14",
        4,
        144352.9536,
        Some([-105.000, -115.000, 0.0, 105.000, 105.000, 108.000]),
    ),
    (
        "Revolve 3",
        4,
        142488.3667,
        Some([-105.000, -115.000, 0.0, 105.000, 105.000, 108.000]),
    ),
    (
        "Extrude 10",
        4,
        143464.3176,
        Some([-105.000, -115.000, 0.0, 105.000, 105.000, 108.000]),
    ),
    (
        "Sketch 15",
        4,
        143464.3176,
        Some([-105.000, -115.000, 0.0, 105.000, 105.000, 108.000]),
    ),
    (
        "Extrude 11",
        4,
        159077.6061,
        Some([-105.000, -115.000, 0.0, 105.000, 105.000, 108.000]),
    ),
    (
        "Fillet 1",
        4,
        159425.8022,
        Some([-105.000, -115.000, 0.0, 105.000, 105.000, 108.000]),
    ),
    (
        "Sketch 16",
        4,
        159425.8022,
        Some([-105.000, -115.000, 0.0, 105.000, 105.000, 108.000]),
    ),
    (
        "Sketch 17",
        4,
        159425.8022,
        Some([-105.000, -115.000, 0.0, 105.000, 105.000, 108.000]),
    ),
];

/// Longest a debug build may take to build up to one step.
const STEP_LIMIT: Duration = Duration::from_secs(10);

fn part(log: &str) -> PersistentData {
    let path = format!("{}/tests/data/{log}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(path).expect("the fixture is readable");
    let mut registry = project::ModuleRegistry::new();
    registry.register::<ModelingModule>();
    let project = project::Project::from_bytes(&bytes, &registry).expect("the project opens");
    let view = project.create_view(&registry).expect("the log replays");
    let mut parts = view.open_data_by_type::<ModelingModule>();
    let part = parts
        .next()
        .expect("the project holds a part")
        .persistent
        .clone();
    assert!(parts.next().is_none());
    part
}

/// Builds `log` up to every step, checking each against `expected` and passing it to `check`.
fn build_steps(
    log: &str,
    expected: &[Expected],
    check: impl Fn(&PersistentData, usize, &BuiltModel),
) {
    let pd = part(log);
    let names: Vec<&str> = pd.steps().iter().map(|s| s.name.as_str()).collect();
    let expected_names: Vec<&str> = expected.iter().map(|e| e.0).collect();
    assert_eq!(names, expected_names);
    for (index, (step, (name, solids, volume, bounds))) in
        pd.steps().iter().zip(expected).enumerate()
    {
        let started = Instant::now();
        let built = pd.build_until(Rollback::After(step.id));
        assert!(
            started.elapsed() < STEP_LIMIT,
            "{name} took {:?}",
            started.elapsed()
        );
        assert!(built.errors.is_empty(), "{name}: {:?}", built.errors);
        assert_eq!(built.shape.solids().len(), *solids, "{name}");
        assert!(
            (built.shape.mass() - volume).abs() < 1e-3,
            "{name}: volume {}",
            built.shape.mass()
        );
        let built_bounds = built
            .shape
            .bounding_box()
            .map(|(min, max)| [min[0], min[1], min[2], max[0], max[1], max[2]]);
        match (built_bounds, bounds) {
            (Some(a), Some(b)) => assert!(
                a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3),
                "{name}: {a:?}"
            ),
            (a, b) => assert_eq!(a.is_none(), b.is_none(), "{name}"),
        }
        check(&pd, index, &built);
    }
}

/// Whether two subshapes lie on one surface or curve, as the pieces of a split one do.
fn on_one_carrier(a: &Fingerprint, b: &Fingerprint) -> bool {
    let dot = |u: &[f64; 3], v: &[f64; 3]| u.iter().zip(v).map(|(x, y)| x * y).sum::<f64>();
    let apart: [f64; 3] = std::array::from_fn(|i| b.centroid[i] - a.centroid[i]);
    let parallel = |u: &[f64; 3], v: &[f64; 3]| dot(u, v).abs() > 1.0 - 1e-9;
    let close = |x: f64, y: f64| (x - y).abs() < 1e-6;
    match (a.geometry, b.geometry) {
        (GeometryKey::Plane { normal: n }, GeometryKey::Plane { normal: m }) => {
            parallel(&n, &m) && dot(&apart, &n).abs() < 1e-6
        }
        (GeometryKey::Line { direction: d }, GeometryKey::Line { direction: e }) => {
            let along = dot(&apart, &d);
            parallel(&d, &e) && (dot(&apart, &apart) - along * along).abs() < 1e-9
        }
        (
            GeometryKey::Circle { axis: u, radius: r }
            | GeometryKey::Cylinder { axis: u, radius: r },
            GeometryKey::Circle { axis: v, radius: s }
            | GeometryKey::Cylinder { axis: v, radius: s },
        ) => {
            std::mem::discriminant(&a.geometry) == std::mem::discriminant(&b.geometry)
                && parallel(&u, &v)
                && close(r, s)
        }
        (x, y) => std::mem::discriminant(&x) == std::mem::discriminant(&y),
    }
}

/// The faces and edges named by step `index`, only pieces of one surface or curve sharing a name.
fn assert_own_names_apart(pd: &PersistentData, index: usize, built: &BuiltModel) {
    let step = &pd.steps()[index];
    let mut by_name: HashMap<TopoName, Vec<Fingerprint>> = HashMap::new();
    for sub in built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
    {
        if let Some(name) = built.names.name_of(&sub).filter(|n| n.step == step.id) {
            by_name
                .entry(name.clone())
                .or_default()
                .push(NameRegistry::fingerprint(&sub));
        }
    }
    for (name, prints) in by_name {
        assert!(
            prints.iter().all(|p| on_one_carrier(&prints[0], p)),
            "{} names apart subshapes alike: {name:?} at {:?}",
            step.name,
            prints.iter().map(|p| p.centroid).collect::<Vec<_>>()
        );
    }
}

#[test]
fn drybox_builds_every_step_as_the_test_build_did() {
    build_steps("drybox.log", &DRYBOX_1[..23], |_, _, built| {
        assert_numbered_apart(built);
    });
}

#[test]
fn drybox_1_builds_every_step_as_the_test_build_did_naming_its_subshapes_apart() {
    build_steps("drybox-1.log", DRYBOX_1, |pd, index, built| {
        assert_own_names_apart(pd, index, built);
        assert_numbered_apart(built);
    });
}
