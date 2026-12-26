//! Extruding the pieces a cut left of one flat face names the subshapes of each
//! piece apart, and projects saved before that build as they did but for the
//! picks that led to another piece than the one picked. Those move to the piece
//! picked, with the warning.
//!
//! `data/split-face-parts.jsonl` and `data/split-face-references.jsonl` were
//! written by the build before (c56e92881) and are never written again. Only the
//! `now` of an entry, what it gives since those picks move, was added to them.

use modeling_module::body::BodyId;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::session_data::Rollback;
use modeling_module::topo::name::{GeometryKey, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use serde::Deserialize;
use std::collections::HashMap;
use uuid::Uuid;

mod common;
use common::twin_cases::same_place;
use common::{add, rect_sketch};

/// A part as the build before the pieces had names of their own (c56e92881)
/// stored it, with what that build made of each step.
#[derive(Deserialize)]
struct SavedCase {
    case: String,
    steps: Vec<SavedStep>,
}

#[derive(Deserialize)]
struct SavedStep {
    id: Uuid,
    name: String,
    operation: ModelingOperation,
    #[serde(flatten)]
    then: SavedResult,
    /// What the step gives now where a pick of it or of an earlier step moved.
    now: Option<SavedResult>,
}

#[derive(Deserialize)]
struct SavedResult {
    volume: f64,
    faces: usize,
    edges: usize,
    bodies: Vec<SavedBody>,
    errors: Vec<String>,
    warnings: Vec<(Uuid, String)>,
}

#[derive(Deserialize)]
struct SavedBody {
    id: BodyId,
    number: u32,
    at: String,
}

/// A reference that build took after `step` of a case, or of the narrower plate
/// a ", wider" case was resized from, and where it resolved it in `case`.
#[derive(Deserialize)]
struct SavedReference {
    case: String,
    step: String,
    at: String,
    #[serde(flatten)]
    then: SavedTarget,
    /// Where it resolves now if it moved.
    now: Option<SavedTarget>,
    reference: TopoRef,
}

#[derive(Deserialize)]
struct SavedTarget {
    resolves_to: Vec<String>,
    /// Whether it was repaired from its position and from its neighbors.
    repaired: [bool; 2],
}

fn lines<T: for<'de> Deserialize<'de>>(file: &str) -> Vec<T> {
    file.lines()
        .map(|line| serde_json::from_str(line).expect("each line is an entry"))
        .collect()
}

fn saved_cases() -> Vec<SavedCase> {
    lines(include_str!("data/split-face-parts.jsonl"))
}

fn part(case: &SavedCase) -> PersistentData {
    let mut pd = PersistentData::default();
    for step in &case.steps {
        // Saved without the mark of a step that joins the bodies it only touches.
        pd.apply(ModelingTransaction::Create(Create {
            id: step.id,
            before: None,
            name: step.name.clone(),
            operation: step.operation.clone(),
            part_number: None,
            joins_touching: false,
            folder: None,
        }));
    }
    pd
}

fn at(sub: &Shape) -> String {
    let print = NameRegistry::fingerprint(sub);
    let geometry = format!("{:?}", print.geometry);
    let kind = geometry.split([' ', '{']).next().unwrap_or_default();
    let [x, y, z] = print.centroid;
    format!("{kind}({x:.4},{y:.4},{z:.4}) s={:.4}", print.size)
}

fn new_warnings(step: &SavedStep) -> usize {
    step.now.as_ref().map_or(0, |now| {
        let before = &step.then.warnings;
        now.warnings.iter().filter(|w| !before.contains(w)).count()
    })
}

#[test]
fn saved_parts_build_as_they_did_or_warn() {
    let mut moved = 0;
    for case in saved_cases() {
        let pd = part(&case);
        for step in &case.steps {
            let place = format!("{} / {}", case.case, step.name);
            let built = pd.build_until(Rollback::After(step.id));
            let saved = step.now.as_ref().unwrap_or(&step.then);
            if step.now.is_some() {
                moved += 1;
                assert!(new_warnings(step) > 0, "{place}: a moved pick warns");
            }
            let volume = built.shape.volume();
            assert!(
                (volume - saved.volume).abs() <= 1e-6 * saved.volume.abs(),
                "{place}: volume {volume}, not {}",
                saved.volume
            );
            assert_eq!(built.shape.faces().count(), saved.faces, "{place}: faces");
            assert_eq!(built.shape.edges().count(), saved.edges, "{place}: edges");
            let mut errors: Vec<String> = built.errors.iter().map(|e| format!("{e:?}")).collect();
            errors.sort();
            assert_eq!(errors, saved.errors, "{place}: errors");
            let warnings: Vec<(Uuid, String)> = built
                .warnings
                .iter()
                .map(|w| (w.step, w.message.clone()))
                .collect();
            assert_eq!(warnings, saved.warnings, "{place}: warnings");
            assert_eq!(built.bodies.len(), saved.bodies.len(), "{place}: bodies");
            for (body, saved) in built.bodies.iter().zip(&saved.bodies) {
                assert_eq!(body.id, saved.id, "{place}: body id");
                assert_eq!(body.number, saved.number, "{place}: part number");
                assert!(
                    same_place(&at(&body.shape), &saved.at),
                    "{place}: part {}",
                    body.number
                );
            }
        }
    }
    assert!(moved > 0, "some steps work on the piece picked now");
}

#[test]
fn saved_references_resolve_as_they_did_or_warn() {
    let mut by_step: HashMap<(String, String), Vec<SavedReference>> = HashMap::new();
    for saved in lines::<SavedReference>(include_str!("data/split-face-references.jsonl")) {
        by_step
            .entry((saved.case.clone(), saved.step.clone()))
            .or_default()
            .push(saved);
    }
    let mut wrong = Vec::new();
    let mut onto_the_picked = 0;
    for case in saved_cases() {
        let pd = part(&case);
        for step in &case.steps {
            let Some(saved) = by_step.remove(&(case.case.clone(), step.name.clone())) else {
                continue;
            };
            let names = pd.build_until(Rollback::After(step.id)).names;
            for s in saved {
                let got: Vec<String> = names
                    .resolve_all(&s.reference)
                    .into_iter()
                    .map(at)
                    .collect();
                let repaired = [
                    names.found_by_fingerprint(&s.reference),
                    names.repaired_by_neighbors(&s.reference),
                ];
                let expected = s.now.as_ref().unwrap_or(&s.then);
                if let Some(now) = &s.now {
                    // In a model a moved pick changed, the step of that pick warns.
                    assert!(
                        now.repaired.contains(&true) || new_warnings(step) > 0,
                        "{} / {}: {} moves without a warning",
                        s.case,
                        s.step,
                        s.at
                    );
                    let there = |to: &SavedTarget| to.resolves_to.contains(&s.at);
                    onto_the_picked += usize::from(there(now) && !there(&s.then));
                }
                let same = got.len() == expected.resolves_to.len()
                    && got
                        .iter()
                        .zip(&expected.resolves_to)
                        .all(|(g, r)| same_place(g, r));
                if !same || repaired != expected.repaired {
                    wrong.push(format!(
                        "{} / {}: {} resolves to {got:?} {repaired:?}, not {:?} {:?}",
                        s.case, s.step, s.at, expected.resolves_to, expected.repaired
                    ));
                }
            }
        }
    }
    assert!(by_step.is_empty(), "every reference belongs to a case step");
    assert!(
        onto_the_picked > 0,
        "some references move to the piece picked"
    );
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

const XY: SketchPlane = SketchPlane::World(Plane::XY);
const HALVES: u128 = 10;

fn regions(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        ..Extrude::default()
    })
}

fn extrude_faces(
    faces: Vec<TopoRef>,
    extent: ExtrudeExtent,
    mode: ExtrudeMode,
) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        extent,
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        faces,
        ..Extrude::default()
    })
}

/// A plate `width` wide, 20 deep and 10 high whose top a slot from x 18 to 22 splits in two.
fn slotted_plate(width: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let plate = rect_sketch(XY, 100, (0.0, 0.0), (width, 20.0));
    add(&mut pd, 1, ModelingOperation::Sketch(plate));
    add(&mut pd, 2, regions(1, 10.0, ExtrudeMode::Add));
    let slot = rect_sketch(XY.with_offset(6.0), 200, (18.0, -5.0), (22.0, 25.0));
    add(&mut pd, 3, ModelingOperation::Sketch(slot));
    add(&mut pd, 4, regions(3, 20.0, ExtrudeMode::Subtract));
    pd
}

/// A round bar over the plate for To next to end on.
fn bar_above(pd: &mut PersistentData) {
    let center = Uuid::from_u128(300);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::YZ).with_offset(-5.0),
        points: [(
            center,
            SketchPoint {
                pos: Point2D::new(10.0, 27.0),
                fixed: false,
            },
        )]
        .into_iter()
        .collect(),
        entities: [(
            Uuid::from_u128(301),
            SketchEntity::Circle {
                center,
                radius: 14.0,
            },
        )]
        .into_iter()
        .collect(),
        ..Sketch::default()
    };
    add(pd, 5, ModelingOperation::Sketch(sketch));
    add(pd, 6, regions(5, 60.0, ExtrudeMode::NewBody));
}

/// The flat face centered at `center`.
fn flat_face(built: &BuiltModel, center: [f64; 3]) -> TopoRef {
    let face = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| {
            let print = NameRegistry::fingerprint(f);
            matches!(print.geometry, GeometryKey::Plane { .. })
                && (0..3).all(|i| (print.centroid[i] - center[i]).abs() < 1e-6)
        })
        .unwrap_or_else(|| panic!("a flat face lies at {center:?}"));
    built
        .names
        .reference(&face, &built.shape)
        .expect("the face has a name")
}

/// Extrudes the left and the right half of the top of `pd`'s plate in one step.
fn extrude_halves(pd: &mut PersistentData, extent: ExtrudeExtent, mode: ExtrudeMode) {
    let built = pd.build();
    let halves = vec![
        flat_face(&built, [9.0, 10.0, 10.0]),
        flat_face(&built, [31.0, 10.0, 10.0]),
    ];
    add(pd, HALVES, extrude_faces(halves, extent, mode));
}

#[test]
fn every_subshape_of_both_halves_has_a_name_of_its_own() {
    for mode in [ExtrudeMode::Add, ExtrudeMode::NewBody] {
        for extent in [
            ExtrudeExtent::Blind { depth: 4.0 },
            ExtrudeExtent::TwoSides {
                start: 2.0,
                end: 4.0,
            },
            ExtrudeExtent::UpToNext,
        ] {
            let case = format!("{mode:?} {extent:?}");
            let mut pd = slotted_plate(40.0);
            if extent == ExtrudeExtent::UpToNext {
                bar_above(&mut pd);
            }
            extrude_halves(&mut pd, extent, mode);
            let built = pd.build();
            assert!(built.errors.is_empty(), "{case}: {:?}", built.errors);
            let mut made: HashMap<TopoName, Shape> = HashMap::new();
            for sub in built
                .shape
                .faces()
                .map(|f| Shape::from_face(&f))
                .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
                .chain(built.shape.vertices().map(|v| Shape::from_vertex(&v)))
            {
                let reference = built
                    .names
                    .reference(&sub, &built.shape)
                    .expect("every subshape has a name");
                if reference.name.step != Uuid::from_u128(HALVES) {
                    continue;
                }
                let found = built.names.resolve_single(&reference);
                assert!(
                    found.is_some_and(|f| f.is_same(&sub))
                        && !built.names.found_by_fingerprint(&reference),
                    "{case}: {} resolves to itself by its name",
                    at(&sub)
                );
                if let Some(other) = made.insert(reference.name, sub.clone()) {
                    assert!(
                        other.is_same(&sub),
                        "{case}: {} and {} share a name",
                        at(&other),
                        at(&sub)
                    );
                }
            }
            assert!(made.len() > 10, "{case}: {} subshapes", made.len());
        }
    }
}

#[test]
fn a_step_on_the_second_cap_works_on_that_cap() {
    for mode in [ExtrudeMode::Add, ExtrudeMode::NewBody] {
        let mut pd = slotted_plate(40.0);
        extrude_halves(&mut pd, ExtrudeExtent::Blind { depth: 4.0 }, mode);
        let cap = flat_face(&pd.build(), [31.0, 10.0, 14.0]);
        let higher = extrude_faces(
            vec![cap],
            ExtrudeExtent::Blind { depth: 2.0 },
            ExtrudeMode::Add,
        );
        add(&mut pd, 11, higher);
        let built = pd.build();
        assert!(
            built.errors.is_empty() && built.warnings.is_empty(),
            "{mode:?}"
        );
        flat_face(&built, [31.0, 10.0, 16.0]);
        flat_face(&built, [9.0, 10.0, 14.0]);

        // 6 mm wider, the cap lies elsewhere and is larger, so only its name leads to it.
        let mut wider = slotted_plate(46.0);
        for step in &pd.steps()[4..] {
            add(&mut wider, step.id.as_u128(), step.operation.clone());
        }
        let built = wider.build();
        assert!(
            built.errors.is_empty() && built.warnings.is_empty(),
            "{mode:?}"
        );
        flat_face(&built, [34.0, 10.0, 16.0]);
        flat_face(&built, [9.0, 10.0, 14.0]);
    }
}

/// The top of a plate that two slots split in three, with the pieces' x ranges.
const PIECES: [(f64, f64); 3] = [(0.0, 18.0), (22.0, 34.0), (38.0, 62.0)];

/// The three pieces of a top extruded in one step, but for the one at `unpicked`.
fn three_pieces(mode: ExtrudeMode, unpicked: Option<usize>) -> PersistentData {
    let mut pd = PersistentData::default();
    let plate = rect_sketch(XY, 100, (0.0, 0.0), (62.0, 20.0));
    add(&mut pd, 1, ModelingOperation::Sketch(plate));
    add(&mut pd, 2, regions(1, 10.0, ExtrudeMode::Add));
    for (step, left, right) in [(3, 18.0, 22.0), (5, 34.0, 38.0)] {
        let slot = rect_sketch(XY.with_offset(6.0), step * 100, (left, -5.0), (right, 25.0));
        add(&mut pd, step, ModelingOperation::Sketch(slot));
        add(
            &mut pd,
            step + 1,
            regions(step, 20.0, ExtrudeMode::Subtract),
        );
    }
    let built = pd.build();
    let faces = PIECES
        .iter()
        .enumerate()
        .filter(|(piece, _)| Some(*piece) != unpicked)
        .map(|(_, (left, right))| flat_face(&built, [f64::midpoint(*left, *right), 10.0, 10.0]))
        .collect();
    let extent = ExtrudeExtent::Blind { depth: 4.0 };
    add(&mut pd, HALVES, extrude_faces(faces, extent, mode));
    pd
}

#[test]
fn unpicking_a_face_keeps_the_picks_on_the_others() {
    for mode in [ExtrudeMode::Add, ExtrudeMode::NewBody] {
        let all = three_pieces(mode, None).build();
        let subshapes: Vec<Shape> = all
            .shape
            .faces()
            .map(|f| Shape::from_face(&f))
            .chain(all.shape.edges().map(|e| Shape::from_edge(&e)))
            .chain(all.shape.vertices().map(|v| Shape::from_vertex(&v)))
            .collect();
        for (unpicked, (left, right)) in PIECES.into_iter().enumerate() {
            let fewer = three_pieces(mode, Some(unpicked)).build();
            let mut checked = 0;
            for sub in &subshapes {
                let reference = all
                    .names
                    .reference(sub, &all.shape)
                    .expect("every subshape has a name");
                let x = reference.fingerprint.centroid[0];
                if reference.name.step != Uuid::from_u128(HALVES)
                    || (left - 1e-6..=right + 1e-6).contains(&x)
                {
                    continue;
                }
                let found = fewer.names.resolve_single(&reference).map(at);
                assert!(
                    found.as_ref().is_some_and(|f| same_place(f, &at(sub))),
                    "{mode:?} without {unpicked}: {} leads to {found:?}",
                    at(sub)
                );
                checked += 1;
            }
            assert!(checked >= 18, "{mode:?} without {unpicked}: {checked}");
        }
    }
}

#[test]
fn a_step_on_a_later_cap_stays_there_when_an_earlier_face_is_unpicked() {
    for mode in [ExtrudeMode::Add, ExtrudeMode::NewBody] {
        for (unpicked, center) in [(0, 28.0), (0, 50.0), (1, 50.0)] {
            let cap = flat_face(&three_pieces(mode, None).build(), [center, 10.0, 14.0]);
            let mut pd = three_pieces(mode, Some(unpicked));
            let depth = ExtrudeExtent::Blind { depth: 2.0 };
            add(
                &mut pd,
                11,
                extrude_faces(vec![cap], depth, ExtrudeMode::Add),
            );
            let built = pd.build();
            let case = format!("{mode:?} without {unpicked}, the cap at {center}");
            assert!(built.errors.is_empty(), "{case}: {:?}", built.errors);
            flat_face(&built, [center, 10.0, 16.0]);
            let warned = built.warnings.iter().any(|w| w.step == Uuid::from_u128(11));
            assert!(warned, "{case}: the pick was repaired");
        }
    }
}
