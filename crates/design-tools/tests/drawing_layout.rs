//! Layout advice on the proposed project must agree with inspecting that project.
#![cfg(not(target_arch = "wasm32"))]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;

use common::Fixture;
use design_tools::{
    dependencies::{dependents, report},
    drawing_edit,
    layout::place::fine,
};
use drawing_module::{
    Direction, DrawingModule, DrawingTransaction as Tx, Note, Paper, ProjectionAngle, Scale, Sheet,
    Shows, Side, View,
};
use model_cache::ModelCache;
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::{Input, Number},
    persistent_data::ModelingTransaction,
};
use project::{Change, ChangeBuilder, DataId, Project, ProjectView};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

fn edited(f: &Fixture, data: DataId, edits: impl IntoIterator<Item = Tx>) -> Project {
    let mut project = f.project().fork_replica(f.project().user());
    let mut changes = ChangeBuilder::from(f.view().as_ref());
    for edit in edits {
        changes.push(Change::new_transaction::<DrawingModule>(data, edit));
    }
    project.apply_changes(changes, f.registry()).unwrap();
    project
}

fn proposed(f: &Fixture, data: DataId, edits: impl IntoIterator<Item = Tx>) -> Arc<ProjectView> {
    Arc::new(edited(f, data, edits).create_view(f.registry()).unwrap())
}

fn warnings(cache: &ModelCache, before: &Arc<ProjectView>, after: &Arc<ProjectView>) -> Vec<Value> {
    let trial = report(cache, before, after).unwrap();
    assert!(trial.introduced.is_empty());
    let (affected, diagnostics) = dependents(cache, before, after).unwrap();
    assert_eq!(trial.affected, affected);
    assert_eq!(trial.diagnostics, diagnostics);
    assert!(diagnostics.iter().all(|row| row["severity"] == "warning"));
    diagnostics
}

#[test]
fn the_side_that_crosses_the_top_border_depends_on_the_projection_angle() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (document, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let mut page = Sheet::new("Sheet", Paper::A4, Scale::new(29, 1).unwrap());
    page.landscape = true;
    let sheet = page.id;
    let base = View::new(Shows::Model {
        source: part,
        direction: Direction::Front,
        at: [88., 151.].map(fine),
        explosion: None,
        left_out: BTreeSet::new(),
    });
    let parent = base.id;
    let mut side = View::new(Shows::Side {
        of: parent,
        side: Side::Below,
        gap: fine(32.),
    });
    side.scale = Scale::new(56, 1);
    let id = side.id;
    let with_angle = |angle| {
        proposed(
            &f,
            data,
            [
                Tx::AddSheet(page.clone()),
                Tx::AddView {
                    sheet,
                    view: base.clone(),
                },
                Tx::AddView {
                    sheet,
                    view: side.clone(),
                },
                Tx::SetAngle(angle),
            ],
        )
    };
    let first = with_angle(ProjectionAngle::First);
    let third = with_angle(ProjectionAngle::Third);
    let read =
        |view| drawing_edit::read(view, &cache, document.uuid(), 0).unwrap()["items"].clone();
    let drawn = read(&first);
    assert_eq!(drawn[2]["effective_direction"], "bottom");
    assert_eq!(drawn[2]["at_mm"], json!([88., 193.5]));
    assert_eq!(drawn[2]["bounds_mm"][1][1], 221.5);
    assert_eq!(drawn[0]["border_mm"][1][1], 200.);
    assert_eq!(drawn[2]["collision"], "border");
    let rows = warnings(&cache, &third, &first);
    assert_eq!(rows.len(), 1);
    let warning = &rows[0];
    assert_eq!(warning["kind"], "drawing_layout");
    assert_eq!(warning["document"], json!(document));
    assert_eq!(warning["sheet"], json!(sheet));
    assert_eq!(warning["view"], json!(id));
    assert_eq!(warning["parent"], json!(parent));
    assert_eq!(warning["projection_angle"], "first");
    for key in ["collision", "bounds_mm", "effective_direction", "at_mm"] {
        assert_eq!(warning[key], drawn[2][key], "{key}");
    }
    assert_eq!(warning["border_mm"], drawn[0]["border_mm"]);
    assert_eq!(warning["past_border_mm"], json!({"top":21.5}));
    assert_eq!(read(&third)[2]["at_mm"], json!([88., 76.5]));
    assert!(warnings(&cache, &first, &third).is_empty());
    assert!(read(&f.view()).as_array().unwrap().is_empty());
}

#[test]
fn many_preexisting_title_block_collisions_do_not_prevent_partial_repairs() {
    let mut f = Fixture::new();
    let (document, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let page = Sheet::new("Sheet", Paper::A4, Scale::FULL);
    let sheet = page.id;
    let notes = |count| {
        proposed(
            &f,
            data,
            std::iter::once(Tx::AddSheet(page.clone())).chain((1..=count).map(|id| Tx::AddNote {
                sheet,
                note: Note {
                    id: Uuid::from_u128(id),
                    at: [80., 20.].map(fine),
                    text: "private".into(),
                },
            })),
        )
    };
    let before = notes(301);
    let after = notes(300);
    let rows = warnings(&cache, &before, &after);
    assert!(!rows.is_empty() && rows.len() < 256);
    let read = drawing_edit::read(&after, &cache, document.uuid(), 0).unwrap();
    assert_eq!(rows[0]["note"], read["items"][1]["note"]);
    assert_eq!(rows[0]["collision"], "title_block");
    assert_eq!(
        rows[0]["title_block_mm"],
        read["items"][0]["title_block_mm"]
    );
    assert_eq!(rows[0]["bounds_mm"], read["items"][1]["bounds_mm"]);
    assert_eq!(rows.last().unwrap()["truncated"], true);
    assert!(!format!("{rows:?}").contains("private"));
}

#[test]
fn a_dimension_uses_the_projected_middle_even_on_a_model_off_the_origin() {
    let mut f = Fixture::new();
    let (_, part) = f.part(42.);
    let (document, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let page = Sheet::new("Sheet", Paper::A4, Scale::new(10, 1).unwrap());
    let sheet = page.id;
    let base = View::new(Shows::Model {
        source: part,
        direction: Direction::Front,
        at: [100., 97.].map(fine),
        explosion: None,
        left_out: BTreeSet::new(),
    });
    let view = base.id;
    let edits = [Tx::AddSheet(page), Tx::AddView { sheet, view: base }];
    let before = proposed(&f, data, edits.clone());
    let dimension = Uuid::new_v4();
    let edit = serde_json::from_value(json!({"action":"add_dimension","sheet":sheet,"view":view,
        "picks":{"overall":"width"},"at_mm":[100,20]}))
    .unwrap();
    let plan = drawing_edit::plan(&before, &cache, document.uuid(), &edit, dimension).unwrap();
    let after = proposed(&f, data, edits.into_iter().chain(plan.writes));
    let read = drawing_edit::read(&after, &cache, document.uuid(), 0).unwrap();
    let rows = warnings(&cache, &before, &after);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["dimension"], json!(dimension));
    assert_eq!(rows[0]["view"], json!(view));
    assert_eq!(rows[0]["collision"], "title_block");
    assert_eq!(rows[0]["bounds_mm"], read["items"][2]["bounds_mm"]);
}

#[test]
fn a_full_diagnostic_report_preserves_every_existing_error_before_layout_advice() {
    let mut f = Fixture::new();
    let (document, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let page = Sheet::new("Sheet", Paper::A4, Scale::FULL);
    let sheet = page.id;
    let missing = DataId::from_uuid(Uuid::new_v4());
    let edits = |count| {
        let missing_views = (1..=count).map(|id| {
            let mut view = View::new(Shows::Model {
                source: missing,
                direction: Direction::Front,
                at: [40., 70.].map(fine),
                explosion: None,
                left_out: BTreeSet::new(),
            });
            view.id = Uuid::from_u128(id);
            Tx::AddView { sheet, view }
        });
        let note = Note {
            id: Uuid::from_u128(500),
            at: [1., 1.].map(fine),
            text: "Margin".into(),
        };
        proposed(
            &f,
            data,
            [Tx::AddSheet(page.clone()), Tx::AddNote { sheet, note }]
                .into_iter()
                .chain(missing_views),
        )
    };
    let before = edits(257);
    let after = edits(256);
    let trial = report(&cache, &before, &after).unwrap();
    assert!(trial.introduced.is_empty());
    assert_eq!(trial.diagnostics.len(), 256);
    assert!(trial
        .diagnostics
        .iter()
        .all(|row| row["document"] == json!(document)
            && row["severity"] == "error"
            && row["kind"] == "missing_source"));
    assert_eq!(
        dependents(&cache, &before, &after).unwrap().1,
        trial.diagnostics
    );
}

#[test]
fn an_exhausted_layout_budget_is_informational_and_does_not_disclose_the_note() {
    let mut f = Fixture::new();
    let (_, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let page = Sheet::new("Sheet", Paper::A4, Scale::FULL);
    let sheet = page.id;
    let note = Note {
        id: Uuid::new_v4(),
        at: [80., 110.].map(fine),
        text: "x".repeat(16_385),
    };
    let after = proposed(&f, data, [Tx::AddSheet(page), Tx::AddNote { sheet, note }]);
    let rows = warnings(&cache, &f.view(), &after);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["kind"], "drawing_layout_incomplete");
    assert_eq!(rows[0]["truncated"], true);
    assert!(rows[0].get("bounds_mm").is_none());
    assert!(!format!("{rows:?}").contains("xxx"));
}

#[test]
fn a_parameter_trial_reprojects_its_reader_without_moving_the_saved_view() {
    let mut f = Fixture::new();
    let (source, part) = f.part(0.);
    let height = Parameter::new("height", "1 mm");
    let parameter = height.id;
    f.part_change(part, ModelingTransaction::SetParameter(height));
    f.part_change(
        part,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("height", Units::default())),
            settled: None,
        },
    );
    let (drawing, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let mut page = Sheet::new("Sheet", Paper::A4, Scale::new(10, 1).unwrap());
    page.landscape = true;
    let sheet = page.id;
    let base = View::new(Shows::Model {
        source: part,
        direction: Direction::Front,
        at: [100., 195.].map(fine),
        explosion: None,
        left_out: BTreeSet::new(),
    });
    let view = base.id;
    let project = edited(
        &f,
        data,
        [Tx::AddSheet(page), Tx::AddView { sheet, view: base }],
    );
    let read = || {
        let saved = Arc::new(project.create_view(f.registry()).unwrap());
        drawing_edit::read(&saved, &cache, drawing.uuid(), 0).unwrap()
    };
    let original = read();
    assert_eq!(original["items"][1]["bounds_mm"][1][1], 200.);
    assert!(original["items"][1]["collision"].is_null());
    let check = design_tools::validation::check(
        &project,
        f.registry(),
        &cache,
        source.uuid(),
        Some(parameter),
    )
    .unwrap();
    let trials = &check["trials"];
    assert_eq!(trials[0]["status"], "ok");
    assert_eq!(trials[0]["diagnostics"], json!([]));
    assert_eq!(trials[1]["status"], "warning");
    assert_eq!(trials[1]["introduced"], json!([]));
    let warning = &trials[1]["diagnostics"][0];
    assert_eq!(warning["document"], json!(drawing));
    assert_eq!(warning["view"], json!(view));
    assert_eq!(warning["past_border_mm"], json!({"top":0.5}));
    assert_eq!(read(), original);
}

#[test]
fn a_scale_label_can_overlap_the_title_block_when_the_view_is_clear() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (document, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let mut page = Sheet::new("Sheet", Paper::A4, Scale::FULL);
    page.landscape = true;
    let sheet = page.id;
    let base = View::new(Shows::Model {
        source: part,
        direction: Direction::Front,
        at: [150., 43.].map(fine),
        explosion: None,
        left_out: BTreeSet::new(),
    });
    let view = base.id;
    let mut project = edited(
        &f,
        data,
        [Tx::AddSheet(page), Tx::AddView { sheet, view: base }],
    );
    let before = Arc::new(project.create_view(f.registry()).unwrap());
    let edit = serde_json::from_value(json!({"action":"edit_view","sheet":sheet,
        "view":view,"scale":[20,1]}))
    .unwrap();
    let plan = drawing_edit::plan(&before, &cache, document.uuid(), &edit, Uuid::new_v4()).unwrap();
    let mut changes = ChangeBuilder::from(before.as_ref());
    for tx in plan.writes {
        changes.push(Change::new_transaction::<DrawingModule>(plan.data, tx));
    }
    project.apply_changes(changes, f.registry()).unwrap();
    let after = Arc::new(project.create_view(f.registry()).unwrap());
    let checked = warnings(&cache, &before, &after);
    let read = drawing_edit::read(&after, &cache, document.uuid(), 0).unwrap();
    let row = &read["items"][1];
    assert_eq!(row["bounds_mm"], json!([[140., 33.], [160., 53.]]));
    assert_eq!(row["at_mm"], json!([150., 43.]));
    assert_eq!(read["items"][0]["title_block_mm"][1][1], 32.);
    assert_eq!(row["collision"], "title_block");
    assert_eq!(row["scale_label_collision"], "title_block");
    let label = &row["scale_label_bounds_mm"];
    assert_eq!(label[0][1], 28.);
    assert_eq!(label[1][1], 30.5);
    assert_eq!(checked.len(), 1);
    let warning = &checked[0];
    assert_eq!(warning["kind"], "drawing_layout");
    assert_eq!(warning["component"], "scale_label");
    assert_eq!(warning["view"], json!(view));
    assert_eq!(warning["sheet"], json!(sheet));
    assert_eq!(warning["document"], json!(document));
    assert_eq!(warning["bounds_mm"], *label);
    assert_eq!(warning["collision"], row["scale_label_collision"]);
    assert_eq!(
        warning["title_block_mm"],
        read["items"][0]["title_block_mm"]
    );
    assert!(warnings(&cache, &after, &before).is_empty());
}

#[test]
fn a_side_inherits_the_scale_label_unless_the_sheet_has_the_same_ratio() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (document, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let mut page = Sheet::new("Sheet", Paper::A4, Scale::FULL);
    page.landscape = true;
    let sheet = page.id;
    let mut base = View::new(Shows::Model {
        source: part,
        direction: Direction::Front,
        at: [50., 60.].map(fine),
        explosion: None,
        left_out: BTreeSet::new(),
    });
    base.scale = Scale::new(20, 1);
    let side = View::new(Shows::Side {
        of: base.id,
        side: Side::Above,
        gap: fine(20.),
    });
    let views = [
        Tx::AddView {
            sheet,
            view: base.clone(),
        },
        Tx::AddView {
            sheet,
            view: side.clone(),
        },
    ];
    let with_label = proposed(
        &f,
        data,
        std::iter::once(Tx::AddSheet(page.clone())).chain(views.clone()),
    );
    page.scale = Scale::new(40, 2).unwrap();
    let same_scale = proposed(&f, data, std::iter::once(Tx::AddSheet(page)).chain(views));
    let read =
        |view| drawing_edit::read(view, &cache, document.uuid(), 0).unwrap()["items"].clone();
    let rows = read(&with_label);
    assert_eq!(rows[2]["scale"], "inherit");
    assert_eq!(rows[2]["effective_scale"], json!([20, 1]));
    assert_eq!(rows[2]["at_mm"], json!([50., 20.]));
    assert_eq!(rows[2]["bounds_mm"][0][1], 10.);
    assert_eq!(rows[2]["scale_label_bounds_mm"][0][1], 5.);
    assert_eq!(rows[2]["scale_label_collision"], "border");
    let checked = warnings(&cache, &same_scale, &with_label);
    assert_eq!(checked.len(), 1);
    let warning = &checked[0];
    assert_eq!(warning["component"], "scale_label");
    assert_eq!(warning["view"], json!(side.id));
    assert_eq!(warning["parent"], json!(base.id));
    assert_eq!(warning["bounds_mm"], rows[2]["scale_label_bounds_mm"]);
    assert_eq!(warning["past_border_mm"], json!({"bottom":5.}));
    let clear = read(&same_scale);
    assert_eq!(clear[2]["bounds_mm"], rows[2]["bounds_mm"]);
    for row in [&clear[1], &clear[2]] {
        assert!(row.get("scale_label_bounds_mm").is_none());
        assert!(row.get("scale_label_collision").is_none());
        assert!(row["collision"].is_null());
    }
    assert!(warnings(&cache, &with_label, &same_scale).is_empty());
}

#[test]
fn only_the_printed_parts_of_a_view_count_toward_collisions() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (document, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let mut page = Sheet::new("Sheet", Paper::A4, Scale::FULL);
    page.landscape = true;
    let sheet = page.id;
    let id = Uuid::new_v4();
    let at = |center: [f64; 2]| {
        let mut view = View::new(Shows::Model {
            source: part,
            direction: Direction::Front,
            at: center.map(fine),
            explosion: None,
            left_out: BTreeSet::new(),
        });
        view.id = id;
        view.scale = Scale::new(20, 1);
        proposed(
            &f,
            data,
            [Tx::AddSheet(page.clone()), Tx::AddView { sheet, view }],
        )
    };
    let read =
        |view| drawing_edit::read(view, &cache, document.uuid(), 0).unwrap()["items"][1].clone();
    // Only the empty space below the lower right corner covers the block.
    let beside = at([100., 43.]);
    let row = read(&beside);
    assert_eq!(row["bounds_mm"][1][0], 110.);
    assert!(row["scale_label_bounds_mm"][1][0].as_f64().unwrap() < 107.);
    assert!(row["collision"].is_null());
    assert_eq!(row.get("scale_label_collision"), Some(&Value::Null));
    let touching = at([150., 47.]);
    assert_eq!(read(&touching)["scale_label_bounds_mm"][0][1], 32.);
    assert!(warnings(&cache, &beside, &touching).is_empty());
    assert!(warnings(&cache, &touching, &beside).is_empty());

    // The geometry and label can hit different obstacles at once.
    let both = at([150., 23.]);
    let row = read(&both);
    assert_eq!(row["collision"], "title_block");
    assert_eq!(row["scale_label_collision"], "border");
    let checked = warnings(&cache, &beside, &both);
    assert_eq!(checked.len(), 2);
    assert_eq!(checked[0]["bounds_mm"], row["bounds_mm"]);
    assert_eq!(checked[0]["collision"], "title_block");
    assert_eq!(checked[1]["component"], "scale_label");
    assert_eq!(checked[1]["bounds_mm"], row["scale_label_bounds_mm"]);
    assert_eq!(checked[1]["past_border_mm"], json!({"bottom":2.}));
}

#[test]
fn a_note_over_a_dimension_label_warns_on_both_rows_and_clears_after_moving() {
    let mut f = Fixture::new();
    let (_, part) = f.part(42.);
    let (drawing, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let page = Sheet::new("Sheet", Paper::A4, Scale::new(10, 1).unwrap());
    let sheet = page.id;
    let base = View::new(Shows::Model {
        source: part,
        direction: Direction::Front,
        at: [100., 97.].map(fine),
        explosion: None,
        left_out: BTreeSet::new(),
    });
    let view = base.id;
    let mut edits = vec![Tx::AddSheet(page), Tx::AddView { sheet, view: base }];
    let before = proposed(&f, data, edits.clone());
    let dimension = Uuid::new_v4();
    let edit = serde_json::from_value(json!({"action":"add_dimension","sheet":sheet,"view":view,
        "picks":{"overall":"width"},"at_mm":[100,130]}))
    .unwrap();
    edits.extend(
        drawing_edit::plan(&before, &cache, drawing.uuid(), &edit, dimension)
            .unwrap()
            .writes,
    );
    let note = Uuid::new_v4();
    let at = |xy: [f64; 2], words: &str| Tx::AddNote {
        sheet,
        note: Note {
            id: note,
            at: xy.map(fine),
            text: words.to_owned(),
        },
    };
    let with = |change| proposed(&f, data, edits.iter().cloned().chain([change]));
    let read = |state: &Arc<ProjectView>| {
        drawing_edit::read(state, &cache, drawing.uuid(), 0).unwrap()["items"].clone()
    };
    let overlap = with(at([100., 131.], "THRU"));
    let rows = read(&overlap);
    assert_eq!(rows[2]["collision"], "text_overlap");
    assert_eq!(rows[3]["collision"], "text_overlap");
    assert_eq!(rows[2]["overlapping_note"], json!(note));
    assert_eq!(rows[3]["overlapping_dimension"], json!(dimension));
    let checked = warnings(&cache, &before, &overlap);
    assert_eq!(checked.len(), 1);
    let warning = &checked[0];
    assert_eq!(warning["kind"], "drawing_layout");
    assert_eq!(warning["collision"], "text_overlap");
    assert_eq!(warning["dimension"], json!(dimension));
    assert_eq!(warning["view"], json!(view));
    assert_eq!(warning["note"], json!(note));
    assert_eq!(warning["label_bounds_mm"], rows[2]["label_bounds_mm"]);
    assert_eq!(warning["note_bounds_mm"], rows[3]["bounds_mm"]);
    assert!(!warning.to_string().contains("THRU"));
    for change in [
        at([106.75, 131.], "THRU"),
        at([95., 110.], "Across an extension"),
        at([100., 137.], "Top\n\nBottom"),
    ] {
        let repaired = with(change);
        assert!(warnings(&cache, &overlap, &repaired).is_empty());
        assert!(read(&repaired)
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["collision"].is_null()));
    }
    let paged = proposed(
        &f,
        data,
        edits
            .into_iter()
            .chain((0..32).map(|id| Tx::AddNote {
                sheet,
                note: Note {
                    id: Uuid::from_u128(id + 1),
                    at: [40., 160.].map(fine),
                    text: "Other".to_owned(),
                },
            }))
            .chain([at([100., 131.], "THRU")]),
    );
    assert_eq!(read(&paged)[2]["overlapping_note"], json!(note));
    let last = drawing_edit::read(&paged, &cache, drawing.uuid(), 32).unwrap();
    assert_eq!(last["items"][3]["overlapping_dimension"], json!(dimension));
}

#[test]
fn a_parameter_trial_warns_when_a_longer_dimension_label_reaches_a_note() {
    let mut f = Fixture::new();
    let (source, part) = f.part(0.);
    let height = Parameter::new("height", "1 mm");
    let parameter = height.id;
    f.part_change(part, ModelingTransaction::SetParameter(height));
    f.part_change(
        part,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("height", Units::default())),
            settled: None,
        },
    );
    let (drawing, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let page = Sheet::new("Sheet", Paper::A4, Scale::new(10, 1).unwrap());
    let sheet = page.id;
    let base = View::new(Shows::Model {
        source: part,
        direction: Direction::Front,
        at: [100., 100.].map(fine),
        explosion: None,
        left_out: BTreeSet::new(),
    });
    let view = base.id;
    let edits = [Tx::AddSheet(page), Tx::AddView { sheet, view: base }];
    let before = proposed(&f, data, edits.clone());
    let dimension = Uuid::new_v4();
    let edit = serde_json::from_value(json!({"action":"add_dimension","sheet":sheet,"view":view,
        "picks":{"overall":"height"},"at_mm":[140,100]}))
    .unwrap();
    let plan = drawing_edit::plan(&before, &cache, drawing.uuid(), &edit, dimension).unwrap();
    let note = Uuid::new_v4();
    let suffix = Tx::AddNote {
        sheet,
        note: Note {
            id: note,
            at: [136., 101.6].map(fine),
            text: "THRU".into(),
        },
    };
    let project = edited(
        &f,
        data,
        edits.into_iter().chain(plan.writes).chain([suffix]),
    );
    let read = || {
        let saved = Arc::new(project.create_view(f.registry()).unwrap());
        drawing_edit::read(&saved, &cache, drawing.uuid(), 0).unwrap()
    };
    let original = read();
    let rows = &original["items"];
    assert_eq!(rows[2]["label"], "1");
    assert!(rows[2]["collision"].is_null());
    assert!(rows[3]["collision"].is_null());
    let check = design_tools::validation::check(
        &project,
        f.registry(),
        &cache,
        source.uuid(),
        Some(parameter),
    )
    .unwrap();
    let trial = &check["trials"][1];
    assert_eq!(trial["percent"], 10);
    assert_eq!(trial["status"], "warning", "{trial}");
    assert_eq!(trial["introduced"], json!([]));
    let diagnostics = trial["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1);
    let warning = &diagnostics[0];
    assert_eq!(warning["collision"], "text_overlap");
    assert_eq!(warning["dimension"], json!(dimension));
    assert_eq!(warning["note"], json!(note));
    assert_eq!(warning["note_bounds_mm"], rows[3]["bounds_mm"]);
    assert!(warning["label_bounds_mm"][1][1].as_f64().unwrap() > 101.6);
    assert_eq!(read(), original);
}

#[test]
fn sheet_limits_and_existing_collisions_still_apply_to_text_checks() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (drawing, data) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let page = Sheet::new("Sheet", Paper::A4, Scale::new(10, 1).unwrap());
    let sheet = page.id;
    let base = View::new(Shows::Model {
        source: part,
        direction: Direction::Front,
        at: [100., 97.].map(fine),
        explosion: None,
        left_out: BTreeSet::new(),
    });
    let view = base.id;
    let edits = [Tx::AddSheet(page), Tx::AddView { sheet, view: base }];
    let before = proposed(&f, data, edits.clone());
    let dimension = Uuid::new_v4();
    let label = |y: f64| {
        let edit =
            serde_json::from_value(json!({"action":"add_dimension","sheet":sheet,"view":view,
            "picks":{"overall":"width"},"at_mm":[100,y]}))
            .unwrap();
        let mut plan =
            drawing_edit::plan(&before, &cache, drawing.uuid(), &edit, dimension).unwrap();
        let Tx::AddDimension(d) = plan.writes.remove(0) else {
            panic!("adding a dimension writes one dimension");
        };
        d
    };
    let note = Uuid::new_v4();
    let suffix = |sheet, y| Tx::AddNote {
        sheet,
        note: Note {
            id: note,
            at: [100., y].map(fine),
            text: "THRU".into(),
        },
    };
    let read = |state: &Arc<ProjectView>| {
        drawing_edit::read(state, &cache, drawing.uuid(), 0).unwrap()["items"].clone()
    };
    let both = proposed(
        &f,
        data,
        edits
            .clone()
            .into_iter()
            .chain([Tx::AddDimension(label(20.)), suffix(sheet, 21.)]),
    );
    let rows = read(&both);
    assert_eq!(rows[2]["collision"], "title_block");
    assert_eq!(rows[3]["collision"], "title_block");
    assert_eq!(rows[3]["overlapping_dimension"], json!(dimension));
    let checked = warnings(&cache, &before, &both);
    assert_eq!(checked.len(), 3);
    assert_eq!(checked[0]["collision"], "title_block");
    assert_eq!(checked[1]["collision"], "title_block");
    assert_eq!(checked[2]["collision"], "text_overlap");

    let other = Sheet::new("Other", Paper::A4, Scale::FULL);
    let id = other.id;
    let separate = proposed(
        &f,
        data,
        edits.clone().into_iter().chain([
            Tx::AddDimension(label(130.)),
            Tx::AddSheet(other),
            suffix(id, 131.),
        ]),
    );
    assert!(warnings(&cache, &before, &separate).is_empty());
    assert!(read(&separate)[2]["collision"].is_null());
    assert!(read(&separate)[4]["collision"].is_null());

    // Even misses count. The first page alone has 30 x 750 x 3 line checks.
    let original = label(130.);
    let dimensions = (1..=30).map(|id| {
        let mut d = original.clone();
        d.id = Uuid::from_u128(id);
        Tx::AddDimension(d)
    });
    let notes = (31..=780).map(|id| Tx::AddNote {
        sheet,
        note: Note {
            id: Uuid::from_u128(id),
            at: [40., 170.].map(fine),
            text: "A\nB\nC".into(),
        },
    });
    let crowded = proposed(&f, data, edits.into_iter().chain(dimensions).chain(notes));
    let checked = warnings(&cache, &before, &crowded);
    assert_eq!(checked.len(), 1);
    assert_eq!(checked[0]["kind"], "drawing_layout_incomplete");
    assert_eq!(checked[0]["truncated"], true);
    let rows = read(&crowded);
    assert_eq!(rows[2]["text_check_incomplete"], true);
    assert!(rows[2]["collision"].is_null());
}

#[test]
fn the_diameter_can_run_into_thru_as_the_hole_moves() {
    let reg = modules::registry();
    let plate = Project::from_bytes(
        include_bytes!("../../cadara/tests/data/assistant-drawing/plate"),
        &reg,
    )
    .unwrap();
    let cache = ModelCache::new(modules::kinds());
    let before = Arc::new(plate.create_view(&reg).unwrap());
    let doc = before
        .documents()
        .find(|doc| {
            before
                .open_data_by_id::<DrawingModule>(doc.primary())
                .is_some()
        })
        .unwrap();
    let document = doc.id.uuid();
    let read = |state: &Arc<ProjectView>| {
        drawing_edit::read(state, &cache, document, 0).unwrap()["items"].clone()
    };
    let original = read(&before);
    assert_eq!(original[2]["label"], "Ø8");
    let dimension = original[2]["dimension"].clone();
    let sheet = original[0]["sheet"].clone();
    let note = Uuid::new_v4();
    // The fixture uses the same diameter and the jig's two relative positions.
    let at = |x: f64, suffix: f64| {
        let mut project = plate.fork_replica(plate.user());
        let mut changes = ChangeBuilder::from(before.as_ref());
        for command in [
            json!({"action":"edit_dimension","sheet":sheet,"dimension":dimension,"at_mm":[x,148]}),
            json!({"action":"add_note","sheet":sheet,"text":"THRU","at_mm":[suffix,149]}),
        ] {
            let edit = serde_json::from_value(command).unwrap();
            let plan = drawing_edit::plan(&before, &cache, document, &edit, note).unwrap();
            for tx in plan.writes {
                changes.push(Change::new_transaction::<DrawingModule>(plan.data, tx));
            }
        }
        project.apply_changes(changes, &reg).unwrap();
        Arc::new(project.create_view(&reg).unwrap())
    };
    let clear = at(158., 163.5);
    let stressed = at(164.75, 163.5);
    let repaired = at(164.75, 170.25);
    let rows = read(&stressed);
    let label = &rows[2];
    let suffix = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["note"] == json!(note))
        .unwrap();
    assert_eq!(label["collision"], "text_overlap");
    assert_eq!(suffix["collision"], "text_overlap");
    let overlap = label["label_bounds_mm"][1][0].as_f64().unwrap()
        - suffix["bounds_mm"][0][0].as_f64().unwrap();
    assert!((overlap - 4.407).abs() < 0.001, "{overlap}");
    let checked = warnings(&cache, &clear, &stressed);
    assert!(checked.iter().any(|row| row["dimension"] == dimension
        && row["note"] == json!(note)
        && row["collision"] == "text_overlap"));
    assert!(warnings(&cache, &stressed, &repaired)
        .iter()
        .all(|row| row["collision"] != "text_overlap"));
    assert!(read(&repaired)[2]["collision"].is_null());
}
