//! Part picks must survive an independent rebuild exactly. Only the resulting
//! feature, never a connection's selection handle, belongs in the project.
#![cfg(not(target_arch = "wasm32"))]

#[path = "common/bare.rs"]
mod bare;
#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;
#[path = "assistant_part_commands/regions.rs"]
mod regions;
#[path = "assistant_part_commands/words.rs"]
mod words;

use bare::bare;
use common::Fixture;
use design::{
    batch,
    inspection::{GeometryKey, Inspection, Item, Kind, Source},
    part_edit,
};
use design_tools::PlanError;
use desktop_mcp::policy::{
    self as wire, part_edit::Edit, Error, Operation, Selection, SelectionKind,
};
use model_cache::ModelCache;
use modeling_module::{
    operation::{chamfer::ChamferTarget, ModelingOperation},
    persistent_data::ModelingTransaction as Tx,
    topo::name::{SubshapeKind, TopoRef},
    ModelingModule,
};
use project::{DataId, DocumentId, Project};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use uuid::Uuid;

fn cache() -> ModelCache {
    ModelCache::new(modules::kinds())
}

fn pick(
    f: &Fixture,
    doc: DocumentId,
    data: DataId,
    kind: SubshapeKind,
) -> (Selection, GeometryKey, TopoRef) {
    let view = f.view();
    let cache = cache();
    let inspect = Inspection::open(&view, &cache, doc, Source::Definition(data)).unwrap();
    let key = inspect.page(Kind::Topology(kind), 0).unwrap().0.remove(0);
    let Item::Subshape { reference, .. } = inspect.resolve(&key, key.kind()).unwrap() else {
        panic!()
    };
    let selection = Selection {
        snapshot: Uuid::new_v4(),
        document: doc.uuid(),
        id: Uuid::new_v4(),
        path: vec![],
        kind: match kind {
            SubshapeKind::Face => SelectionKind::Face,
            SubshapeKind::Edge => SelectionKind::Edge,
            SubshapeKind::Vertex => unreachable!(),
        },
    };
    let placed = cache.built(&view, data).unwrap().placing()(&reference).unwrap();
    (selection, key, placed)
}

fn volume(action: &str, size: f64) -> f64 {
    match action {
        "fillet" => 1. - (1. - std::f64::consts::FRAC_PI_4) * size.powi(2),
        "chamfer" => 1. - size.powi(2) / 2.,
        "shell" => 1. - (1. - 2. * size).powi(2) * (1. - size),
        _ => unreachable!(),
    }
}

#[test]
fn features_keep_the_exact_pick_through_resize_and_reopen() {
    for (action, kind, list, field) in [
        ("fillet", SubshapeKind::Edge, "edges", "radius"),
        ("chamfer", SubshapeKind::Edge, "edges", "distance"),
        ("shell", SubshapeKind::Face, "faces", "thickness"),
    ] {
        let mut f = Fixture::new();
        let (doc, data) = f.part(0.);
        let (selection, key, placed) = pick(&f, doc, data, kind);
        let keys = BTreeMap::from([(selection.id, key)]);
        let edit: Edit = serde_json::from_value(json!({
            "action":action,"name":"Finish",(list):[selection],(format!("{field}_mm")):0.1
        }))
        .unwrap();
        let seed = Uuid::new_v4();
        let plan = || {
            part_edit::plan_selected(&f.view(), &cache(), doc.uuid(), &edit, seed, &keys).unwrap()
        };
        let (writes, id, result) = plan();
        assert_eq!(id, seed);
        assert_eq!(result, json!({"object":seed}));
        assert_eq!(writes, plan().0);
        assert!(matches!(&writes[..], [Tx::Create(created)] if created.id == id));
        f.part_change(data, writes.into_iter().next().unwrap());
        let check = |project: &Project, size| {
            let view = project.create_view(&modules::registry()).unwrap();
            let part = view
                .open_data_by_id::<ModelingModule>(data)
                .unwrap()
                .persistent;
            let step = part.steps().iter().find(|step| step.id == id).unwrap();
            let refs = match &step.operation {
                ModelingOperation::Fillet(fillet) => fillet.edges_of_set(0).unwrap(),
                ModelingOperation::Chamfer(chamfer) => {
                    let ChamferTarget::Edges(edges) = &chamfer.target;
                    edges
                }
                ModelingOperation::Shell(shell) => &shell.faces,
                _ => panic!(),
            };
            assert_eq!(refs, std::slice::from_ref(&placed));
            let model = part.build();
            assert!(model.errors.is_empty(), "{:?}", model.errors);
            assert!(model.warnings.is_empty(), "{:?}", model.warnings);
            assert!(
                (model.shape.volume() - volume(action, size)).abs() < 1e-6,
                "{action}"
            );
        };
        check(f.project(), 0.1);
        for (size, resize) in [
            (
                0.2,
                json!({"action":"number","step":id,"field":field,"unit":"mm","value":0.2}),
            ),
            (
                0.15,
                json!({"action":"expression","step":id,"field":field,"unit":"mm","expression":"0.3 mm / 2"}),
            ),
        ] {
            let resize = serde_json::from_value(resize).unwrap();
            let view = f.view();
            let part = view
                .open_data_by_id::<ModelingModule>(data)
                .unwrap()
                .persistent;
            let (writes, changed, _) =
                part_edit::plan(part, &part.build(), &resize, Uuid::new_v4()).unwrap();
            assert_eq!(changed, id);
            for tx in writes {
                f.part_change(data, tx);
            }
            let bytes = f.project().to_bytes(f.registry()).unwrap();
            check(&Project::from_bytes(&bytes, f.registry()).unwrap(), size);
        }
    }
}

#[test]
fn each_distinct_edge_in_one_chamfer_is_cut_once() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let view = f.view();
    let inspect = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let kind = Kind::Topology(SubshapeKind::Edge);
    let mut keys = BTreeMap::new();
    let mut edges = Vec::new();
    let snapshot = Uuid::new_v4();
    for key in inspect.page(kind, 0).unwrap().0 {
        let Item::Subshape { reference, .. } = inspect.resolve(&key, kind).unwrap() else {
            panic!()
        };
        if (reference.fingerprint.centroid[2] - 0.5).abs() < 1e-6 {
            let id = Uuid::new_v4();
            keys.insert(id, key);
            edges.push(Selection {
                snapshot,
                document: doc.uuid(),
                id,
                path: vec![],
                kind: SelectionKind::Edge,
            });
        }
    }
    assert_eq!(edges.len(), 4);
    let edit = Edit::Chamfer {
        name: "Corners".into(),
        edges: edges.clone(),
        distance_mm: 0.1,
        second: None,
        flip: false,
    };
    let plan = |keys: &_| {
        part_edit::plan_selected(&view, &cache(), doc.uuid(), &edit, Uuid::new_v4(), keys)
    };
    let (writes, _, _) = plan(&keys).unwrap();
    keys.insert(edges[1].id, keys[&edges[0].id].clone());
    assert_eq!(
        plan(&keys).unwrap_err().to_string(),
        "The same face or edge is picked twice. Name each once."
    );
    for tx in writes {
        f.part_change(data, tx);
    }
    let model = cache().built(&f.view(), data).unwrap();
    assert!(model.errors.is_empty());
    assert!((model.shape.volume() - 0.98).abs() < 1e-6);
}

#[test]
fn evidence_must_match_the_kind_document_and_current_part() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let (other, other_data) = f.part(0.);
    let (edge, key, _) = pick(&f, doc, data, SubshapeKind::Edge);
    let (_, face, _) = pick(&f, doc, data, SubshapeKind::Face);
    let (_, other_edge, _) = pick(&f, other, other_data, SubshapeKind::Edge);
    let edit = Edit::Fillet {
        name: "Round".into(),
        edges: vec![edge.clone()],
        radius_mm: 0.1,
        more_sets: Vec::new(),
    };
    let plan = |f: &Fixture, keys: &_| {
        part_edit::plan_selected(&f.view(), &cache(), doc.uuid(), &edit, Uuid::new_v4(), keys)
    };
    assert_eq!(plan(&f, &BTreeMap::new()).unwrap_err(), PlanError::Stale);
    for wrong in [face, other_edge] {
        assert_eq!(
            plan(&f, &BTreeMap::from([(edge.id, wrong)])).unwrap_err(),
            PlanError::Stale
        );
    }
    let keys = BTreeMap::from([(edge.id, key)]);
    assert!(plan(&f, &keys).is_ok());
    // The picked edge is still on the same cube but the Part has changed.
    f.cube(data, 3., 3);
    assert_eq!(plan(&f, &keys).unwrap_err(), PlanError::Stale);
}

#[test]
fn batch_checks_the_pick_at_its_turn_and_rebuilds_the_result() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let (edge, key, _) = pick(&f, doc, data, SubshapeKind::Edge);
    let keys = BTreeMap::from([(edge.id, key)]);
    let fillet = |radius_mm| Operation::PartEdit {
        document: doc.uuid(),
        output: None,
        edit: Edit::Fillet {
            name: "Round".into(),
            edges: vec![edge.clone()],
            radius_mm,
            more_sets: Vec::new(),
        },
    };
    let plan = |ops: &[Operation]| {
        batch::plan_checked(
            f.project(),
            f.registry(),
            &cache(),
            ops,
            true,
            &keys,
            |_, _, _, _| Ok(()),
        )
    };
    let (report, groups) = plan(&[fillet(0.1)]).unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(report["diagnostics"], json!([]));
    assert_eq!(
        bare(plan(&[fillet(0.1), fillet(0.1)]).unwrap_err()),
        Error::Stale.at(1)
    );
    assert!(matches!(
        plan(&[fillet(10.)]),
        Err(Error::Operation { index: 0, source }) if matches!(*source, Error::Design(_))
    ));
    assert_eq!(
        f.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
            .steps()
            .len(),
        2
    );
}

#[test]
fn wire_rejects_malformed_or_ambiguous_feature_inputs() {
    let doc = Uuid::new_v4();
    let edge = json!({"kind":"edge","document":doc,"id":Uuid::new_v4(),"snapshot":Uuid::new_v4(),"path":[]});
    let valid = |edit: Value| {
        let args = json!({"grant":Uuid::new_v4(),"request_id":Uuid::new_v4(),"revision":Uuid::new_v4(),
            "operations":[{"op":"part_edit","document":doc,"edit":edit}]});
        wire::Call::parse("batch", args).is_ok()
    };
    let fillet =
        |edges: Value| json!({"action":"fillet","name":"Round","radius_mm":0.1,"edges":edges});
    assert!(valid(fillet(json!([edge]))));
    assert!(!valid(fillet(json!([]))));
    assert!(!valid(fillet(json!([edge, edge]))));
    assert!(!valid(fillet(json!([edge["id"]]))));
    for (field, value) in [
        ("id", json!(Uuid::nil())),
        ("kind", json!("face")),
        ("path", json!([Uuid::new_v4()])),
        ("document", json!(Uuid::new_v4())),
        ("snapshot", json!(Uuid::new_v4())),
        ("reference", json!({})),
    ] {
        let mut bad = edge.clone();
        bad["id"] = json!(Uuid::new_v4());
        bad[field] = value;
        assert!(!valid(fillet(json!([edge, bad]))), "{field}");
    }
    let mut too_many = Vec::new();
    for _ in 0..=wire::part_edit::MAX_PICKS {
        let mut item = edge.clone();
        item["id"] = json!(Uuid::new_v4());
        too_many.push(item);
    }
    assert!(!valid(fillet(json!(too_many))));
    too_many.pop();
    assert!(valid(fillet(json!(too_many))));
    for size in [-1., 0., 0.0001, 1_000_001.] {
        assert!(!valid(
            json!({"action":"chamfer","name":"Cut","distance_mm":size,"edges":[edge]})
        ));
    }
    assert!(!valid(
        json!({"action":"shell","name":"Open","thickness_mm":0.1,"faces":[edge]})
    ));
}
