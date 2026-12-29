//! Exercise the drawing commands on a replica and inspect the saved marks.
#![cfg(not(target_arch = "wasm32"))]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;

use assembly_module::{
    assembly::{AssemblyTransaction, InstanceChange},
    AssemblyModule,
};
use common::Fixture;
use design::{batch, drawing_edit};
use desktop_mcp::policy::{drawing_edit::Edit, Error, Operation};
use drawing_module::{DrawingModule, DrawingTransaction, Measures};
use model_cache::ModelCache;
use project::{Change, ChangeBuilder, Project};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

fn cache() -> ModelCache {
    ModelCache::new(modules::kinds())
}

fn rows(project: &Project, document: Uuid) -> Vec<Value> {
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());
    drawing_edit::read(&view, &cache(), document, 0).unwrap()["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn run(project: &mut Project, document: Uuid, edits: Vec<Value>) -> Result<Value, Error> {
    let registry = modules::registry();
    let ops: Vec<Operation> = edits
        .into_iter()
        .map(|edit| {
            let mut op = json!({"op":"drawing_edit","document":document,"edit":edit});
            if let Some(name) = op["edit"].as_object_mut().unwrap().remove("as") {
                op["as"] = name;
            }
            serde_json::from_value(op).unwrap()
        })
        .collect();
    let (result, groups) = batch::plan_checked(
        project,
        &registry,
        &cache(),
        &ops,
        false,
        &std::collections::BTreeMap::new(),
        |_, _, _, _| Ok(()),
    )?;
    let view = project.create_view(&registry).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    for write in groups.into_iter().flatten() {
        cb.push(write);
    }
    project.apply_changes(cb, &registry).unwrap();
    Ok(result["operations"].clone())
}

fn box_sheet() -> (Project, Uuid, Vec<Value>) {
    saved_sheet(include_bytes!("data/assistant-drawing/box"))
}

fn saved_sheet(bytes: &[u8]) -> (Project, Uuid, Vec<Value>) {
    let reg = modules::registry();
    let project = Project::from_bytes(bytes, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let doc = view
        .documents()
        .find(|doc| {
            view.open_data_by_id::<DrawingModule>(doc.primary())
                .is_some()
        })
        .unwrap()
        .id
        .uuid();
    let original = rows(&project, doc);
    (project, doc, original)
}

#[test]
fn a_new_side_can_be_dimensioned_and_repicked_without_listing_geometry() {
    let (mut project, doc, original) = box_sheet();
    let sheet = &original[0]["sheet"];
    let front = &original[1]["view"];
    let results = run(&mut project, doc, vec![
        json!({"action":"set_sheet","sheet":sheet,"length_unit":"inch","scale":[1,4]}),
        json!({"action":"add_side","sheet":sheet,"parent":front,"side":"above","as":"top"}),
        json!({"action":"add_dimension","sheet":sheet,"view":{"ref":"top"},"picks":{"overall":"height"},"at_mm":[200,50]}),
        json!({"action":"add_dimension","sheet":sheet,"view":front,"picks":{"overall":"width"}}),
        json!({"action":"add_dimension","sheet":sheet,"view":front,"picks":{"overall":"width"},"decimals":4,"as":"d"}),
        json!({"action":"repick_dimension","sheet":sheet,"dimension":{"ref":"d"},"picks":{"overall":"height"},"at_mm":[190,116]}),
    ]).unwrap();
    let reg = modules::registry();
    let reopened = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
    let drawn = rows(&reopened, doc);
    let dimension = |op: usize| {
        drawn
            .iter()
            .find(|r| r["dimension"] == results[op]["id"])
            .unwrap()
    };
    assert_eq!(dimension(2)["value_mm"], 60.);
    assert_eq!(dimension(2)["view"], results[1]["id"]);
    assert_eq!(dimension(2)["at_mm"], json!([200., 50.]));
    assert_eq!(dimension(3)["value_mm"], 100.);
    assert_eq!(results[3]["value_mm"], dimension(3)["value_mm"]);
    assert_eq!(results[3]["at_mm"], dimension(3)["at_mm"]);
    assert_eq!(dimension(4)["value_mm"], 32.);
    assert_eq!(results[5]["value_mm"], dimension(4)["value_mm"]);
    assert_eq!(dimension(4)["trust"], "sure");
    assert_eq!(dimension(4)["decimals"], 4);
    assert_eq!(dimension(4)["display_unit"], "inch");
    assert_eq!(dimension(4)["at_mm"], json!([190., 116.]));
    assert!(dimension(4)["label_bounds_mm"].is_array());
    assert_eq!(results[4]["id"], results[5]["id"]);
    let side = drawn
        .iter()
        .find(|r| r["type"] == "view" && r["view"] == results[1]["id"])
        .unwrap();
    assert_eq!(side["source_document"], original[1]["source_document"]);
    assert_eq!(side["effective_direction"], "top");
}

#[test]
fn the_drilled_plate_measures_the_outside_and_preserves_a_manual_diameter() {
    let (mut project, doc, initial) = saved_sheet(include_bytes!("data/assistant-drawing/plate"));
    let sheet = &initial[0]["sheet"];
    let top = &initial[1]["view"];
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());
    let page = drawing_edit::candidates(&view, &cache(), doc, Uuid::new_v4(), 0).unwrap();
    let rim = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["single_kinds"]
                .as_array()
                .unwrap()
                .contains(&json!("diameter"))
        })
        .unwrap();
    let changes = run(&mut project, doc, vec![
        json!({"sheet":sheet,"view":top,"action":"add_dimension","picks":[rim["selection"]],"kind":"diameter"}),
        json!({"sheet":sheet,"view":top,"action":"add_dimension","picks":{"overall":"width"}}),
        json!({"sheet":sheet,"view":top,"action":"add_dimension","picks":{"overall":"height"}}),
    ]).unwrap();
    // The clipped corner shortens the top and right edges. The plate still
    // runs from -50 to 50 in X and from -30 to 30 in Y.
    for (index, expected) in [8., 100., 60.].into_iter().enumerate() {
        assert_eq!(changes[index]["trust"], "sure");
        assert!(
            (changes[index]["value_mm"].as_f64().unwrap() - expected).abs() < 1e-6,
            "{changes}"
        );
    }
}

#[test]
fn opposite_edges_follow_assembly_placements_after_reopen() {
    let mut f = Fixture::new();
    let (_, part) = f.part(11.);
    let (source, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, part, 0.);
    f.place(assembly, 11, part, 24.5);
    let (drawing, data) = f.document::<DrawingModule>();
    let doc = drawing.uuid();
    let reg = f.registry();
    let mut project = f.project().fork_replica(f.project().user());
    let start = run(
        &mut project,
        doc,
        vec![json!({"action":"start_sheet","source_document":source,"direction":"back"})],
    )
    .unwrap();
    let edit: Edit = serde_json::from_value(json!({"action":"add_dimension","sheet":start[0]["sheet"],"view":start[0]["view"],"picks":{"overall":"width"}})).unwrap();
    let view = Arc::new(project.create_view(reg).unwrap());
    assert_eq!(
        drawing_edit::overall_source(&view, doc, &edit).unwrap(),
        Some(assembly)
    );
    let seed = Uuid::new_v4();
    let plan = || drawing_edit::plan(&view, &cache(), doc, &edit, seed).unwrap();
    let writes = plan().writes;
    assert_eq!(writes, plan().writes);
    let [DrawingTransaction::AddDimension(d)] = &writes[..] else {
        panic!()
    };
    let Measures::Distance {
        from, to: Some(to), ..
    } = &d.measures
    else {
        panic!()
    };
    assert_eq!(from.path, [Uuid::from_u128(11)]);
    assert_eq!(to.path, [Uuid::from_u128(10)]);
    let mut cb = ChangeBuilder::from(view.as_ref());
    cb.push(Change::new_transaction::<DrawingModule>(
        data,
        writes[0].clone(),
    ));
    project.apply_changes(cb, reg).unwrap();
    assert_eq!(rows(&project, doc)[2]["value_mm"], 25.5);
    let view = project.create_view(reg).unwrap();
    let mut change = ChangeBuilder::from(&view);
    change.push(Change::new_transaction::<AssemblyModule>(
        assembly,
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(11),
            change: InstanceChange::SetPlacement(common::instance(11, part, 40.).placement),
        },
    ));
    project.apply_changes(change, reg).unwrap();
    let reopened = Project::from_bytes(&project.to_bytes(reg).unwrap(), reg).unwrap();
    let drawn = rows(&reopened, doc);
    assert_eq!(drawn[2]["trust"], "sure");
    assert_eq!(drawn[2]["value_mm"], 41.);
}

#[test]
fn an_automatic_base_avoids_existing_marks_and_reports_paper_bounds() {
    let (mut project, doc, original) = box_sheet();
    let sheet = &original[0]["sheet"];
    let source = &original[1]["source_document"];
    let results = run(&mut project,doc,vec![
        json!({"action":"add_note","sheet":sheet,"text":"Edge","at_mm":[2,2]}),
        json!({"action":"add_base","sheet":sheet,"source_document":source,"direction":"top","at_mm":"auto"}),
    ]).unwrap();
    let drawn = rows(&project, doc);
    let note = drawn
        .iter()
        .find(|r| r["note"] == results[0]["id"])
        .unwrap();
    assert_eq!(note["collision"], "border");
    let new = drawn
        .iter()
        .find(|r| r["view"] == results[1]["id"])
        .unwrap();
    assert!(new["collision"].is_null());
    assert_eq!(new["at_mm"], results[1]["at_mm"]);
    let area = |row: &Value| {
        let [low, high] = serde_json::from_value(row["bounds_mm"].clone()).unwrap();
        drawing_module::Area { low, high }
    };
    for old in original.iter().skip(1) {
        assert!(!area(new).overlaps(&area(old)));
    }
}

#[test]
fn invalid_or_unmeasurable_extents_leave_no_writes() {
    let (mut project, doc, original) = box_sheet();
    let sheet = &original[0]["sheet"];
    let source = &original[1]["source_document"];
    let previous = project.log_len();
    let result = run(
        &mut project,
        doc,
        vec![
            json!({"action":"add_base","sheet":sheet,"source_document":source,"direction":"iso","at_mm":[80,80],"as":"iso"}),
            json!({"action":"add_dimension","sheet":sheet,"view":{"ref":"iso"},"picks":{"overall":"width"}}),
        ],
    );
    assert!(
        matches!(&result, Err(Error::Operation { index: 1, source }) if matches!(source.as_ref(), Error::Design(_))),
        "{result:?}"
    );
    let missing = run(
        &mut project,
        doc,
        vec![
            json!({"action":"add_dimension","sheet":sheet,"view":Uuid::new_v4(),"picks":{"overall":"height"}}),
        ],
    );
    assert_eq!(missing, Err(Error::Stale.at(0)));
    let no_room = run(
        &mut project,
        doc,
        vec![
            json!({"action":"set_sheet","sheet":sheet,"scale":[4,1]}),
            json!({"action":"add_base","sheet":sheet,"source_document":source,"direction":"front","at_mm":"auto"}),
        ],
    );
    assert!(
        matches!(&no_room, Err(Error::Operation { index: 1, source }) if matches!(source.as_ref(), Error::Design(_))),
        "{no_room:?}"
    );
    assert_eq!(project.log_len(), previous);
}

#[test]
fn overall_rejects_a_nested_assembly_missing_a_component() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (_, empty) = f.document::<modeling_module::ModelingModule>();
    let nested = f.assembly();
    f.place(nested, 11, part, 0.);
    f.place(nested, 12, empty, 30.);
    let (source, root) = f.document::<AssemblyModule>();
    f.place(root, 13, nested, 0.);
    let (drawing, _) = f.document::<DrawingModule>();
    let doc = drawing.uuid();
    let mut project = f.project().fork_replica(f.project().user());
    let start = run(
        &mut project,
        doc,
        vec![json!({
            "action":"start_sheet","source_document":source,"direction":"front"
        })],
    )
    .unwrap();
    // The built part provides straight edges. They cannot
    // establish the overall width while the other placement is missing.
    let view = Arc::new(project.create_view(f.registry()).unwrap());
    let page = drawing_edit::candidates(&view, &cache(), doc, Uuid::new_v4(), 0).unwrap();
    assert!(!page["items"].as_array().unwrap().is_empty());
    let request = json!({
        "action":"add_dimension","sheet":start[0]["sheet"],"view":start[0]["view"],
        "picks":{"overall":"width"}
    });
    let edit: Edit = serde_json::from_value(request.clone()).unwrap();
    assert!(matches!(
        drawing_edit::plan(&view, &cache(), doc, &edit, Uuid::new_v4()),
        Err(design_tools::PlanError::Failed)
    ));
    let result = run(&mut project, doc, vec![request]);
    assert_eq!(result, Err(Error::Failed.at(0)));
}

#[test]
fn a_part_turned_on_one_corner_has_no_straight_edge_at_either_extreme() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (source, assembly) = f.document::<AssemblyModule>();
    let mut rotated = common::instance(12, part, 0.);
    rotated.placement.rotation_deg = [0., 45., 0.];
    f.change(assembly, AssemblyTransaction::AddInstance(rotated));
    let (drawing, _) = f.document::<DrawingModule>();
    let doc = drawing.uuid();
    let mut project = f.project().fork_replica(f.project().user());
    let start = run(
        &mut project,
        doc,
        vec![json!({
            "action":"start_sheet","source_document":source,"direction":"front"
        })],
    )
    .unwrap();
    let view = Arc::new(project.create_view(f.registry()).unwrap());
    let page = drawing_edit::candidates(&view, &cache(), doc, Uuid::new_v4(), 0).unwrap();
    assert!(!page["items"].as_array().unwrap().is_empty());
    let width: Edit = serde_json::from_value(json!({
        "action":"add_dimension","sheet":start[0]["sheet"],"view":start[0]["view"],
        "picks":{"overall":"width"}
    }))
    .unwrap();
    assert!(matches!(
        drawing_edit::plan(&view, &cache(), doc, &width, Uuid::new_v4()),
        Err(design_tools::PlanError::Design(_))
    ));
}

#[test]
fn a_view_edit_invalidates_a_manual_pick_but_an_overall_uses_the_new_direction() {
    let (mut project, doc, original) = box_sheet();
    let sheet = &original[0]["sheet"];
    let side = &original[2]["view"];
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());
    let items = drawing_edit::candidates(&view, &cache(), doc, Uuid::new_v4(), 0).unwrap();
    let pick = &items["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["view"] == *side)
        .unwrap()["selection"];
    let turn = json!({"action":"edit_view","sheet":sheet,"view":side,"side":"above"});
    let manual = json!({"action":"add_dimension","sheet":sheet,"view":side,"picks":[pick]});
    let result = run(&mut project, doc, vec![turn.clone(), manual]);
    assert_eq!(result, Err(Error::Stale.at(1)));
    let current =
        json!({"action":"add_dimension","sheet":sheet,"view":side,"picks":{"overall":"width"}});
    let result = run(&mut project, doc, vec![turn, current]).unwrap();
    assert_eq!(result[1]["value_mm"], 100.);
    assert_eq!(result[1]["trust"], "sure");
}

#[test]
fn the_wire_keeps_overall_requests_separate_from_explicit_selections() {
    let sheet = Uuid::new_v4();
    let view = Uuid::new_v4();
    let mut request =
        json!({"action":"add_dimension","sheet":sheet,"view":view,"picks":{"overall":"width"}});
    let valid = |v: Value| serde_json::from_value::<Edit>(v).is_ok_and(|edit| edit.valid());
    assert!(valid(request.clone()));
    for picks in [
        json!({"overall":"depth"}),
        json!({"overall":"width","value_mm":20}),
        json!({"overall":"height","id":view}),
        json!([]),
        json!(null),
        json!(["width"]),
        json!({"overall":null}),
    ] {
        let mut bad = request.clone();
        bad["picks"] = picks;
        assert!(!valid(bad));
    }
    request["kind"] = json!("aligned");
    assert!(!valid(request));
    for at in [
        json!(null),
        json!("automatic"),
        json!([-1, 1]),
        json!([1, 1, 1]),
    ] {
        assert!(!valid(
            json!({"action":"add_base","sheet":sheet,"source_document":view,"direction":"top","at_mm":at})
        ));
    }
}
