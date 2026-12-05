//! No step of the projects of the user test of 2026-11-30 gives two of its
//! subshapes one name. `crates/cadara/tests/baselines.rs` checks what they build.

mod common;

use common::assert_numbered_apart;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::session_data::Rollback;
use modeling_module::topo::name::{Fingerprint, GeometryKey, TopoName};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::ModelingModule;
use occara::shape::Shape;
use std::collections::HashMap;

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

/// Builds `log` up to every step, passing each build to `check`.
fn build_steps(log: &str, check: impl Fn(&PersistentData, usize, &BuiltModel)) {
    let pd = part(log);
    for (index, step) in pd.steps().iter().enumerate() {
        check(&pd, index, &pd.build_until(Rollback::After(step.id)));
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
fn drybox_numbers_the_subshapes_of_every_step_apart() {
    build_steps("drybox.log", |_, _, built| {
        assert_numbered_apart(built);
    });
}

#[test]
fn drybox_1_names_the_subshapes_of_every_step_apart() {
    build_steps("drybox-1.log", |pd, index, built| {
        assert_own_names_apart(pd, index, built);
        assert_numbered_apart(built);
    });
}
