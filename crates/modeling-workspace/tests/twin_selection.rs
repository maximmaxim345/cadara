//! A pick stands for one subshape, also when its name holds several.

use model_mesh::mesh_cache::SharedModel;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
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
            selected: std::collections::BTreeSet::from([selected]).into(),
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
