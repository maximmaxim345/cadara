//! Names steps gave before twins had names of their own still resolve to
//! the subshapes they named, also the names derived from twins.

use modeling_module::body::BodyId;
use modeling_module::operation::ModelingOperation;
use modeling_module::session_data::Rollback;
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use serde::Deserialize;

mod common;
use common::twin_cases::{same_place, twin_cases};

/// A reference to one subshape of a twin case, taken after `step` by the
/// build before twins had names of their own (f45e4fab6), where that subshape
/// lies and where that build resolved the reference.
#[derive(Deserialize)]
struct Taken {
    case: String,
    step: String,
    at: String,
    resolves_to: Vec<String>,
    reference: TopoRef,
}

fn taken() -> Vec<Taken> {
    include_str!("data/twin-references.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).expect("each line is a reference"))
        .collect()
}

/// The bodies after `step` of a twin case as that build numbered them.
#[derive(Deserialize)]
struct TakenBodies {
    case: String,
    step: String,
    bodies: Vec<TakenBody>,
}

#[derive(Deserialize, Debug, PartialEq)]
struct TakenBody {
    id: BodyId,
    number: u32,
    at: String,
}

fn at(sub: &Shape) -> String {
    let print = NameRegistry::fingerprint(sub);
    let geometry = format!("{:?}", print.geometry);
    let kind = geometry.split([' ', '{']).next().unwrap_or_default();
    let [x, y, z] = print.centroid;
    format!("{kind}({x:.4},{y:.4},{z:.4}) s={:.4}", print.size)
}

#[test]
fn every_reference_taken_before_twins_resolves_as_it_did() {
    let taken = taken();
    let mut wrong = Vec::new();
    let mut checked = 0;
    for (case, pd) in twin_cases() {
        for step in pd.steps() {
            let built = pd.build_until(Rollback::After(step.id));
            for t in taken
                .iter()
                .filter(|t| t.case == case && t.step == step.name)
            {
                checked += 1;
                let got: Vec<String> = built
                    .names
                    .resolve_all(&t.reference)
                    .into_iter()
                    .map(at)
                    .collect();
                if got.len() != t.resolves_to.len()
                    || !got
                        .iter()
                        .zip(&t.resolves_to)
                        .all(|(g, r)| same_place(g, r))
                {
                    wrong.push(format!(
                        "{case} / {}: {} resolves to {got:?}, not {:?}",
                        t.step, t.at, t.resolves_to
                    ));
                }
            }
        }
    }
    assert_eq!(
        checked,
        taken.len(),
        "every reference belongs to a case step"
    );
    assert!(
        wrong.is_empty(),
        "{} of {checked} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Names numbered by fingerprint order number another subshape of their kind
/// only where `data/twin-renumbered.txt` lists them: mirrored subshapes whose
/// order rounding noise decided, which that build numbered the other way.
#[test]
fn every_name_taken_before_twins_still_names_its_subshape() {
    let taken = taken();
    let mut lost = Vec::new();
    let mut renumbered_by_noise = Vec::new();
    for (case, pd) in twin_cases() {
        for step in pd.steps() {
            let built = pd.build_until(Rollback::After(step.id));
            let shape = &built.shape;
            let subshapes: Vec<Shape> = shape
                .faces()
                .map(|f| Shape::from_face(&f))
                .chain(shape.edges().map(|e| Shape::from_edge(&e)))
                .chain(shape.vertices().map(|v| Shape::from_vertex(&v)))
                .collect();
            for t in taken
                .iter()
                .filter(|t| t.case == case && t.step == step.name)
            {
                let live = built.names.resolve_or_twins(&t.reference.name);
                let renumbered = || {
                    subshapes
                        .iter()
                        .filter(|sub| same_place(&at(sub), &t.at))
                        .filter_map(|sub| built.names.name_of(sub))
                        .any(|name| name.alike_but_order(&t.reference.name))
                };
                if !live.iter().any(|l| same_place(&at(&l.shape), &t.at)) {
                    let entry = format!("{case} / {}: {}", t.step, t.at);
                    if renumbered() {
                        renumbered_by_noise.push(entry);
                    } else {
                        lost.push(entry);
                    }
                }
            }
        }
    }
    assert!(lost.is_empty(), "names lost:\n{}", lost.join("\n"));
    let pinned: Vec<&str> = include_str!("data/twin-renumbered.txt").lines().collect();
    assert_eq!(
        renumbered_by_noise, pinned,
        "names renumbered among alike names"
    );
}

#[test]
fn bodies_keep_the_ids_and_numbers_they_had_before_twins() {
    let taken: Vec<TakenBodies> = include_str!("data/twin-bodies.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).expect("each line lists bodies"))
        .collect();
    let mut checked = 0;
    for (case, pd) in twin_cases() {
        for step in pd.steps() {
            let Some(t) = taken.iter().find(|t| t.case == case && t.step == step.name) else {
                continue;
            };
            checked += 1;
            let built = pd.build_until(Rollback::After(step.id));
            let bodies: Vec<TakenBody> = built
                .bodies
                .iter()
                .map(|b| TakenBody {
                    id: b.id.clone(),
                    number: b.number,
                    at: at(&b.shape),
                })
                .collect();
            assert_eq!(bodies, t.bodies, "{case} / {}", t.step);
        }
    }
    assert_eq!(checked, taken.len(), "every list belongs to a case step");
}

#[test]
fn names_numbered_among_twins_count_as_before() {
    for (_, pd) in twin_cases() {
        for step in pd.steps() {
            if !matches!(step.operation, ModelingOperation::Sketch(_)) {
                common::assert_numbered_apart(&pd.build_until(Rollback::After(step.id)));
            }
        }
    }
}
