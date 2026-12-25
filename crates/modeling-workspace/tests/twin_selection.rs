//! A pick stands for one subshape, also when its name holds several.

use model_mesh::mesh_cache::SharedModel;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::session_data::Rollback;
use modeling_module::topo::name::{Fingerprint, GeometryKey, SubshapeKind, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use modeling_workspace::viewport::state::{ModelingViewportState, SelectedPick};
use module::DataSection;
use occara::shape::Shape;
use serde::Deserialize;
use std::sync::Arc;
use uuid::Uuid;

#[path = "../../modeling-module/tests/common/twin_cases.rs"]
mod twin_cases;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn add(pd: &mut PersistentData, n: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: id(n),
        before: None,
        name: format!("Step {n}"),
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
}

fn sketch(
    plane: SketchPlane,
    base: u128,
    points: &[(f64, f64)],
    entities: Vec<SketchEntity>,
) -> Sketch {
    Sketch {
        plane,
        points: points
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    id(base + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: entities
            .into_iter()
            .enumerate()
            .map(|(i, e)| (id(base + 50 + i as u128), e))
            .collect(),
        ..Sketch::default()
    }
}

fn rect(plane: SketchPlane, base: u128, (x0, y0): (f64, f64), (x1, y1): (f64, f64)) -> Sketch {
    let line = |a: u128, b: u128| SketchEntity::Line {
        start: id(base + a),
        end: id(base + b),
    };
    sketch(
        plane,
        base,
        &[(x0, y0), (x1, y0), (x1, y1), (x0, y1)],
        vec![line(0, 1), line(1, 2), line(2, 3), line(3, 0)],
    )
}

fn extrude(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

fn pick(name: &TopoName, fingerprint: Fingerprint) -> SelectedPick {
    SelectedPick {
        thread: None,
        name: name.clone(),
        kind: name.kind,
        fingerprint,
        planar: true,
        adjacency: Vec::new(),
    }
}

/// `built`'s faces and edges, each with its name and fingerprint.
fn named(built: &BuiltModel) -> Vec<(TopoName, Fingerprint)> {
    built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
        .filter_map(|sub| {
            let (name, fingerprint) = built.names.live_of(&sub)?;
            Some((name.clone(), fingerprint))
        })
        .collect()
}

fn state_on(built: BuiltModel, selected: SelectedPick) -> ModelingViewportState {
    ModelingViewportState {
        view: modeling_workspace::viewport::state::ViewState {
            model: Some(SharedModel(Arc::new(built), true)),
            selected: std::iter::once(selected).collect(),
            ..Default::default()
        }
        .into(),
        ..ModelingViewportState::default()
    }
}

#[test]
fn a_pick_on_a_split_face_shows_on_its_own_piece() {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect(xy.clone(), 100, (0.0, 0.0), (3.0, 1.0))),
    );
    add(&mut pd, 2, extrude(1, 1.0, ExtrudeMode::Add));
    add(
        &mut pd,
        3,
        ModelingOperation::Sketch(rect(xy.with_offset(0.5), 200, (1.0, -1.0), (2.0, 2.0))),
    );
    add(&mut pd, 4, extrude(3, 1.0, ExtrudeMode::Subtract));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let tops: Vec<(TopoName, Fingerprint)> = named(&built)
        .into_iter()
        .filter(|(name, fp)| {
            name.kind == SubshapeKind::Face
                && matches!(fp.geometry, GeometryKey::Plane { normal } if normal[2] > 0.5)
                && (fp.centroid[2] - 1.0).abs() < 1e-9
        })
        .collect();
    let [(left, left_print), (right, right_print)] = tops.as_slice() else {
        panic!("the slot splits the top in two: {tops:?}");
    };
    assert_eq!(left, right);

    let state = state_on(built, pick(left, *left_print));
    assert!(state.is_selected(left, left_print));
    assert!(!state.is_selected(right, right_print));
}

/// A plate 4 by 1 by 1 with its line at X 4 drawn first or last, cut into a left and a right half.
fn halved_plate_steps(right_line_last: bool) -> PersistentData {
    let xy = SketchPlane::World(Plane::XY);
    let mut plate = rect(xy.clone(), 100, (0.0, 0.0), (4.0, 1.0));
    if right_line_last {
        let (_, right) = plate.entities.remove(1);
        plate.entities.push((id(190), right));
    }
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(plate));
    add(&mut pd, 2, extrude(1, 1.0, ExtrudeMode::Add));
    let slot = rect(xy, 200, (1.5, -1.0), (2.0, 2.0));
    add(&mut pd, 3, ModelingOperation::Sketch(slot));
    add(&mut pd, 4, extrude(3, 2.0, ExtrudeMode::Subtract));
    pd
}

fn halved_plate(right_line_last: bool) -> BuiltModel {
    let built = halved_plate_steps(right_line_last).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    built
}

#[test]
fn a_pick_on_a_half_shows_on_that_half_after_the_halves_traded_names() {
    let (before, after) = (halved_plate(false), halved_plate(true));
    let mut traded = 0;
    for (name, print) in named(&before) {
        let named_after = named(&after);
        let still = |(n, p): &(TopoName, Fingerprint)| *n == name && !p.matches(&print);
        let Some(other) = named_after.iter().find(|named| still(named)) else {
            continue;
        };
        let there = named_after.iter().find(|(_, p)| p.matches(&print));
        let (place, place_print) = there.expect("nothing moved");
        traded += 1;
        let state = state_on(halved_plate(true), pick(&name, print));
        assert!(state.is_selected(place, place_print), "{name:?}");
        assert!(!state.is_selected(&other.0, &other.1), "{name:?}");
    }
    assert!(traded >= 4, "the tops and bottoms trade names");
}

#[test]
fn an_edge_pick_shows_on_its_half_while_its_fillet_previews() {
    let after = named(&halved_plate(true));
    let (name, print) = named(&halved_plate(false))
        .into_iter()
        .find(|(_, p)| p.centroid == [3.0, 0.0, 1.0])
        .expect("the right half has a top front edge");
    let (other, other_print) = after.iter().find(|(n, _)| *n == name).unwrap();
    let (place, place_print) = after.iter().find(|(_, p)| p.matches(&print)).unwrap();
    assert_ne!(name, *place, "the halves traded names");

    let picked = pick(&name, print);
    let mut steps = halved_plate_steps(true);
    let fillet = Fillet {
        radius: 0.1,
        target: FilletTarget::Edges(vec![picked.reference()]),
        more_sets: vec![],
        end: None,
    };
    add(&mut steps, 5, ModelingOperation::Fillet(fillet));
    let filleted = steps.build();
    let left = named(&filleted);
    assert!(left.iter().all(|(_, p)| !p.matches(&print)));

    let mut state = state_on(filleted, picked);
    state.view.before_draft = Some(SharedModel(Arc::new(halved_plate(true)), true));
    assert!(state.is_selected(place, place_print));
    assert!(!state.is_selected(other, other_print));
}

#[test]
fn a_pick_on_the_cap_of_one_extruded_half_shows_on_that_cap_only() {
    for mode in [ExtrudeMode::Add, ExtrudeMode::NewBody] {
        let mut pd = PersistentData::default();
        let xy = SketchPlane::World(Plane::XY);
        let plate = rect(xy.clone(), 100, (0.0, 0.0), (3.0, 1.0));
        add(&mut pd, 1, ModelingOperation::Sketch(plate));
        add(&mut pd, 2, extrude(1, 1.0, ExtrudeMode::Add));
        let slot = rect(xy.with_offset(0.5), 200, (1.0, -1.0), (2.0, 2.0));
        add(&mut pd, 3, ModelingOperation::Sketch(slot));
        add(&mut pd, 4, extrude(3, 1.0, ExtrudeMode::Subtract));
        let tops_at = |built: &BuiltModel, z: f64| -> Vec<TopoRef> {
            let faces = built.shape.faces().map(|f| Shape::from_face(&f));
            faces
                .filter(|f| (NameRegistry::fingerprint(f).centroid[2] - z).abs() < 1e-9)
                .filter_map(|f| built.names.reference(&f, &built.shape))
                .collect()
        };
        let faces = tops_at(&pd.build(), 1.0);
        assert_eq!(faces.len(), 2, "the slot splits the top in two");
        let ModelingOperation::Extrude(halves) = extrude(1, 0.5, mode) else {
            unreachable!("extrude makes an Extrude")
        };
        add(
            &mut pd,
            5,
            ModelingOperation::Extrude(Extrude { faces, ..halves }),
        );
        let caps = tops_at(&pd.build(), 1.5);
        let [first, second] = caps.as_slice() else {
            panic!("each half has a cap: {caps:?}");
        };
        for (picked, other) in [(first, second), (second, first)] {
            let state = state_on(pd.build(), pick(&picked.name, picked.fingerprint));
            assert!(state.is_selected(&picked.name, &picked.fingerprint));
            assert!(!state.is_selected(&other.name, &other.fingerprint));
        }
    }
}

/// A reference to one subshape of a twin case, taken after `step` by the
/// build before twins had names of their own (f45e4fab6), and where that subshape lies.
#[derive(Deserialize)]
struct Taken {
    case: String,
    step: String,
    at: String,
    reference: TopoRef,
}

fn at(sub: &Shape) -> String {
    let print = NameRegistry::fingerprint(sub);
    let geometry = format!("{:?}", print.geometry);
    let kind = geometry.split([' ', '{']).next().unwrap_or_default();
    let [x, y, z] = print.centroid;
    format!("{kind}({x:.4},{y:.4},{z:.4}) s={:.4}", print.size)
}

#[test]
fn every_pick_taken_before_twins_shows_on_its_own_subshape() {
    let taken: Vec<Taken> = include_str!("../../modeling-module/tests/data/twin-references.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).expect("each line is a reference"))
        .collect();
    let mut wrong = Vec::new();
    let mut checked = 0;
    for (case, pd) in twin_cases::twin_cases() {
        for step in pd.steps() {
            let built = pd.build_until(Rollback::After(step.id));
            let subshapes: Vec<(String, TopoName, Fingerprint)> = built
                .shape
                .faces()
                .map(|f| Shape::from_face(&f))
                .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
                .chain(built.shape.vertices().map(|v| Shape::from_vertex(&v)))
                .filter_map(|sub| {
                    let (name, fingerprint) = built.names.live_of(&sub)?;
                    Some((at(&sub), name.clone(), fingerprint))
                })
                .collect();
            let state = ModelingViewportState {
                view: modeling_workspace::viewport::state::ViewState {
                    model: Some(SharedModel(Arc::new(built), true)),
                    ..Default::default()
                }
                .into(),
                ..ModelingViewportState::default()
            };
            for t in taken
                .iter()
                .filter(|t| t.case == case && t.step == step.name)
            {
                checked += 1;
                let picked = SelectedPick {
                    thread: None,
                    adjacency: t.reference.adjacency.clone(),
                    ..pick(&t.reference.name, t.reference.fingerprint)
                };
                let shown: Vec<&String> = subshapes
                    .iter()
                    .filter(|(_, name, print)| state.pick_is(&picked, name, print))
                    .map(|(at, _, _)| at)
                    .collect();
                if shown.len() != 1 || !twin_cases::same_place(shown[0], &t.at) {
                    wrong.push(format!("{case} / {}: {} shows on {shown:?}", t.step, t.at));
                }
            }
        }
    }
    assert_eq!(
        checked,
        taken.len(),
        "every reference belongs to a case step"
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
