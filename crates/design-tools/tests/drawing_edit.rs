#![cfg(not(target_arch = "wasm32"))]

use design_tools::commands as wire;
use design_tools::drawing_edit;
use wire::drawing_edit as drawing_input;

use design_tools::PlanError as Error;
use drawing_edit::{plan, Plan};
use drawing_input::Edit;
use drawing_module::{Drawing, DrawingModule, Finite, LengthUnit, ProjectionAngle, Scale, Shows};
use model_cache::ModelCache;
use project::{Change, ChangeBuilder, Project, ProjectView};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

// The debug driver drew a 100 x 60 x 20 mm box at half scale and dimensioned
// Front. It then increased the extrusion to 32 mm and saved the project.
struct Fixture {
    project: Project,
    cache: ModelCache,
    document: Uuid,
    source: Uuid,
    sheet: Uuid,
    view: Uuid,
    dimension: Uuid,
    note: Uuid,
}

impl Fixture {
    fn open() -> Self {
        let reg = modules::registry();
        let project = Project::from_bytes(
            include_bytes!("../../cadara/tests/data/assistant-drawing/box"),
            &reg,
        )
        .unwrap();
        let view = project.create_view(&reg).unwrap();
        let (document, drawing) = view
            .documents()
            .find_map(|doc| {
                Some((
                    doc.id.uuid(),
                    view.open_data_by_id::<DrawingModule>(doc.primary())?
                        .persistent,
                ))
            })
            .unwrap();
        let sheet = &drawing.sheets()[0];
        let source = view
            .documents()
            .find(|doc| doc.id.uuid() != document)
            .unwrap()
            .id
            .uuid();
        Self {
            project,
            cache: ModelCache::new(modules::kinds()),
            document,
            source,
            sheet: sheet.id,
            view: sheet.views()[0].id,
            dimension: sheet.dimensions()[0].id,
            note: sheet.notes()[0].id,
        }
    }

    fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&modules::registry()).unwrap())
    }

    fn read(&self) -> Drawing {
        let view = self.view();
        let data = view
            .open_document(project::DocumentId::from_uuid(self.document))
            .unwrap()
            .primary();
        view.open_data_by_id::<DrawingModule>(data)
            .unwrap()
            .persistent
            .clone()
    }

    fn prepare(&self, mut input: Value) -> Result<Plan, Error> {
        if input.get("sheet").is_none() && input["action"] != "start_sheet" {
            input["sheet"] = json!(self.sheet);
        }
        let edit: Edit = serde_json::from_value(input).map_err(|_| Error::Invalid)?;
        plan(
            &self.view(),
            &self.cache,
            self.document,
            &edit,
            Uuid::new_v4(),
        )
    }

    fn apply(&mut self, input: Value) -> Plan {
        let plan = self.prepare(input).unwrap();
        let view = self.view();
        let mut cb = ChangeBuilder::from(view.as_ref());
        for tx in &plan.writes {
            cb.push(Change::new_transaction::<DrawingModule>(
                plan.data,
                tx.clone(),
            ));
        }
        self.project
            .apply_changes(cb, &modules::registry())
            .unwrap();
        plan
    }

    fn reopen(&mut self) {
        let reg = modules::registry();
        self.project = Project::from_bytes(&self.project.to_bytes(&reg).unwrap(), &reg).unwrap();
        self.cache = ModelCache::new(modules::kinds());
    }
}

#[test]
fn edits_keep_the_revised_box_and_dimension_associations_after_reopen() {
    let mut f = Fixture::open();
    let original = f.read();
    let old = original.dimension(f.dimension).unwrap();
    let note=f.apply(json!({"action":"edit_note","note":f.note,"text":"Gauge\n\nAfter bending","at_mm":[40.127,78.0]}));
    assert_eq!(note.writes.len(), 2);
    f.apply(json!({"action":"edit_dimension","dimension":f.dimension,"decimals":3,"at_mm":[190.0,126.0]}));
    f.apply(json!({"action":"set_title","field":"number","text":"EB-02"}));
    f.apply(
        json!({"action":"set_sheet","scale":[1,4],"projection_angle":"third","length_unit":"inch"}),
    );
    f.reopen();
    let drawing = f.read();
    let sheet = drawing.sheet(f.sheet).unwrap();
    assert_eq!(drawing.angle(), ProjectionAngle::Third);
    assert_eq!(drawing.length(), LengthUnit::Inches);
    assert_eq!(drawing.scale_of(f.view), Scale::new(1, 4));
    assert_eq!(sheet.title.number, "EB-02");
    let note = drawing.note(f.note).unwrap();
    assert_eq!(note.at.map(Finite::get), [40.13, 78.0]);
    assert_eq!(note.text, "Gauge\n\nAfter bending");
    let dimension = drawing.dimension(f.dimension).unwrap();
    assert_eq!(dimension.measures, old.measures);
    assert_eq!(dimension.decimals, Some(3));
    assert_eq!(dimension.at.map(Finite::get), [11.5, 10.0]);
}

#[test]
fn invalid_edits_do_not_produce_writes() {
    let f = Fixture::open();
    let before = f.read();
    for input in [
        json!({"action":"edit_note","note":f.dimension,"text":"wrong kind"}),
        json!({"action":"edit_note","note":f.note,"sheet":Uuid::new_v4(),"text":"foreign"}),
        json!({"action":"edit_note","note":f.note,"at_mm":[0,211]}),
        json!({"action":"add_note","text":"   "}),
        json!({"action":"add_note","text":"a\nb\nc\nd\ne\nf\ng\nh\ni"}),
        json!({"action":"edit_dimension","dimension":f.dimension,"decimals":5}),
        json!({"action":"edit_dimension","dimension":f.dimension,"decimals":null}),
        json!({"action":"edit_dimension","dimension":f.dimension,"value_mm":20}),
        json!({"action":"edit_dimension","dimension":f.dimension,"kind":"diameter"}),
        json!({"action":"confirm_dimension","dimension":f.dimension}),
        json!({"action":"set_sheet","paper":{"width_mm":49,"height_mm":100}}),
        json!({"action":"set_sheet","scale":[0,1]}),
        json!({"action":"set_sheet","scale":[1,1001]}),
        json!({"action":"set_sheet","scale":[1,2]}),
        json!({"action":"set_title","field":"author","text":"a".repeat(101)}),
        json!({"action":"edit_view","view":f.view,"gap_mm":10}),
        json!({"action":"edit_view","view":f.view,"direction":"iso","hidden":true}),
        json!({"action":"start_sheet","source_document":f.source,"direction":"front"}),
        json!({"action":"add_base","source_document":f.document,"direction":"front","at_mm":[50,60]}),
    ] {
        assert!(f.prepare(input.clone()).is_err(), "{input}");
    }
    assert_eq!(f.read(), before);
}

#[test]
fn first_sheet_uses_the_editor_defaults_and_replays_identical_writes() {
    let mut f = Fixture::open();
    let view = f.view();
    let mut cb = ChangeBuilder::from(view.as_ref());
    f.document = view
        .create_document::<DrawingModule>(&mut cb, "/New drawing".try_into().unwrap())
        .id
        .uuid();
    f.project.apply_changes(cb, &modules::registry()).unwrap();
    let edit: Edit = serde_json::from_value(
        json!({"action":"start_sheet","source_document":f.source,"direction":"front"}),
    )
    .unwrap();
    let sheet = Uuid::new_v4();
    let prepare = || plan(&f.view(), &f.cache, f.document, &edit, sheet).unwrap();
    let first = prepare();
    assert_eq!(prepare().writes, first.writes);
    let mut cb = ChangeBuilder::from(f.view().as_ref());
    for tx in first.writes {
        cb.push(Change::new_transaction::<DrawingModule>(first.data, tx));
    }
    f.project.apply_changes(cb, &modules::registry()).unwrap();
    f.sheet = sheet;
    f.reopen();
    let drawing = f.read();
    let sheet = drawing.sheet(sheet).unwrap();
    assert_eq!(sheet.size(), [297.0, 210.0]);
    assert_eq!(sheet.scale, Scale::FULL);
    let base = &sheet.views()[0];
    assert_eq!(json!(base.id), first.result["view"]);
    let Shows::Model { at, .. } = base.shows else {
        panic!()
    };
    assert_eq!(at.map(Finite::get), [153.5, 116.0]);
    let side = f.apply(json!({"action":"add_side","parent":base.id,"side":"right"}));
    f.apply(json!({"action":"edit_view","view":base.id,"hidden":true,"tangent":true,"centers":false,"center_lines":true,"scale":[1,2]}));
    f.reopen();
    let drawing = f.read();
    assert_eq!(drawing.scale_of(side.id), Scale::new(1, 2));
    let child = drawing.view(side.id).unwrap().1;
    assert!(!child.hidden && !child.smooth && child.centers && !child.axes);
    assert!(drawing.view(base.id).unwrap().1.axes);
    let Shows::Side { of, gap, .. } = child.shows else {
        panic!()
    };
    assert_eq!(of, base.id);
    assert_eq!(gap.get(), 20.0);
    f.apply(json!({"action":"edit_view","view":side.id,"gap_mm":16,"side":"above","scale":[1,1]}));
    f.apply(json!({"action":"edit_view","view":side.id,"scale":"inherit"}));
    assert_eq!(f.read().scale_of(side.id), Scale::new(1, 2));
}

#[test]
fn resize_moves_notes_and_bases_and_deleting_a_base_cascades() {
    let mut f = Fixture::open();
    let original = f.read();
    let sheet = original.sheet(f.sheet).unwrap();
    let side = sheet.views()[1].id;
    let new = f.apply(json!({"action":"set_sheet","paper":"a3","landscape":false}));
    assert!(new.changed_ids.contains(&f.note));
    assert!(new.changed_ids.contains(&f.view));
    let d = f.read();
    let resized = d.sheet(f.sheet).unwrap();
    assert_eq!(resized.size(), [297., 420.]);
    let Shows::Model { at, .. } = resized.views()[0].shows else {
        panic!()
    };
    assert_eq!(at.map(Finite::get), resized.room().middle());
    assert_eq!(resized.views()[1].shows, sheet.views()[1].shows);
    let added = f.apply(json!({"action":"add_note","text":"First\nLast"}));
    let removed = f.apply(json!({"action":"delete_view","view":f.view}));
    assert_eq!(removed.changed_ids.len(), 4);
    assert!(removed.changed_ids.contains(&side));
    assert!(removed.changed_ids.contains(&f.dimension));
    f.reopen();
    let d = f.read();
    assert!(d.note(f.note).is_some());
    assert!(d.note(added.id).is_some());
    assert!(d.view(side).is_none());
    assert!(d.dimension(f.dimension).is_none());
    f.apply(json!({"action":"delete_note","note":added.id}));
    assert!(f.read().note(added.id).is_none());
    assert!(matches!(
        f.prepare(json!({"action":"delete_note","note":added.id})),
        Err(Error::Stale)
    ));
}

#[test]
fn earlier_references_are_resolved_then_checked_against_the_sheet() {
    let f = Fixture::open();
    let mut edit: Edit = serde_json::from_value(
        json!({"action":"edit_note","sheet":{"ref":"paper"},"note":{"ref":"n"},"text":"Changed"}),
    )
    .unwrap();
    assert!(edit.valid());
    let check = |edit: &Edit| plan(&f.view(), &f.cache, f.document, edit, Uuid::new_v4());
    assert!(check(&edit).is_err());
    assert!(!edit.clone().resolve(|_| None));
    let mut wrong = edit.clone();
    assert!(wrong.resolve(|name| Some(if name == "paper" { f.sheet } else { f.view })));
    assert!(matches!(check(&wrong), Err(Error::Stale)));
    assert!(edit.resolve(|name| Some(if name == "paper" { f.sheet } else { f.note })));
    assert_eq!(check(&edit).unwrap().id, f.note);
}

impl Fixture {
    fn page(&self, offset: usize) -> Value {
        drawing_edit::read(&self.view(), &self.cache, self.document, offset).unwrap()
    }
}

#[test]
fn the_reopened_sheet_reports_effective_positions_and_unrounded_values() {
    let mut f = Fixture::open();
    let page = f.page(0);
    let rows = page["items"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[1]["at_mm"], json!([153.5, 116.0]));
    assert_eq!(
        rows[1]["bounds_mm"],
        json!([[128.5, 108.0], [178.5, 124.0]])
    );
    assert_eq!(rows[2]["at_mm"], json!([93.5, 116.0]));
    assert_eq!(rows[3]["dimension"], json!(f.dimension));
    assert_eq!(rows[3]["value_mm"], 32.0);
    assert_eq!(rows[4]["value_mm"], 100.0);
    assert_eq!(rows[4]["trust"], "sure");
    assert_eq!(rows[5]["note"], json!(f.note));
    f.apply(json!({"action":"set_sheet","length_unit":"inch","projection_angle":"third"}));
    f.reopen();
    let page = f.page(0);
    let rows = page["items"].as_array().unwrap();
    assert_eq!(rows[2]["at_mm"], json!([213.5, 116.0]));
    assert_eq!(rows[3]["label"], "1.260");
    assert_eq!(rows[3]["value_mm"], 32.0);
    assert_eq!(rows[3]["display_unit"], "inch");
    assert_eq!(rows[3]["trust"], "sure");
}

#[test]
fn a_multipage_sheet_bounds_old_note_text_and_keeps_stable_offsets() {
    let mut f = Fixture::open();
    for i in 0..28 {
        f.apply(json!({"action":"add_note","text":format!("Note {i}")}));
    }
    let id = f
        .apply(json!({"action":"add_note","text":"H".repeat(4096)}))
        .id;
    let first = f.page(0);
    assert_eq!(first["items"].as_array().unwrap().len(), 32);
    assert_eq!(first["next_offset"], 32);
    let last = f.page(32);
    assert_eq!(last["items"].as_array().unwrap().len(), 3);
    let note = &last["items"][2];
    assert_eq!(note["note"], json!(id));
    assert_eq!(note["text"].as_str().unwrap().len(), 1024);
    assert_eq!(note["truncated"], true);
    assert!(last["next_offset"].is_null());
}

#[test]
fn the_drilled_plate_requires_confirmation_only_for_the_replaced_hole() {
    let reg = modules::registry();
    let plate = Project::from_bytes(
        include_bytes!("../../cadara/tests/data/assistant-drawing/plate"),
        &reg,
    )
    .unwrap();
    let cache = ModelCache::new(modules::kinds());
    let history = plate.history(&reg).unwrap();
    let at = |position| {
        let key = history.entry(position).unwrap().key;
        let copy = plate
            .read_only_at(&reg, Some(key), project::UserStateAt::Present)
            .unwrap();
        Arc::new(copy.create_view(&reg).unwrap())
    };
    let confirmed = at(14);
    let doc = confirmed
        .documents()
        .find(|doc| {
            confirmed
                .open_data_by_id::<DrawingModule>(doc.primary())
                .is_some()
        })
        .unwrap();
    let document = doc.id.uuid();
    let data = doc.primary();
    let before = at(11);
    let lost = at(12);
    let replaced = at(13);
    let rows = |view| drawing_edit::read(view, &cache, document, 0).unwrap()["items"].clone();
    let sure = rows(&before);
    let id = sure[2]["dimension"].clone();
    assert_eq!(sure[2]["trust"], "sure");
    assert_eq!(sure[2]["value_mm"], 8.0);
    let missing = rows(&lost);
    assert_eq!(missing[2]["trust"], "lost");
    assert_eq!(missing[2]["reason"], "gone");
    assert!(missing[2]["value_mm"].is_null());
    assert_eq!(missing[2]["export"], "omitted");
    assert_eq!(missing[3]["trust"], "sure");
    let repaired = rows(&replaced);
    assert_eq!(repaired[2]["trust"], "repaired");
    assert_eq!(repaired[2]["export"], "warning");
    assert_eq!(repaired[3]["trust"], "sure");
    let diagonal = repaired[4]["value_mm"].as_f64().unwrap();
    assert!(20.0f64.mul_add(-2.0_f64.sqrt(), diagonal).abs() < 1e-8);
    let edit: Edit = serde_json::from_value(
        json!({"action":"confirm_dimension","sheet":sure[0]["sheet"],"dimension":id}),
    )
    .unwrap();
    let check = |view| plan(view, &cache, document, &edit, Uuid::new_v4());
    assert!(matches!(check(&before), Err(Error::Unchanged(_))));
    assert!(matches!(check(&lost), Err(Error::Input(_))));
    let repair = check(&replaced).unwrap();
    assert_eq!(repair.writes.len(), 1);
    let mut drawing = replaced
        .open_data_by_id::<DrawingModule>(data)
        .unwrap()
        .persistent
        .clone();
    let saved = confirmed
        .open_data_by_id::<DrawingModule>(data)
        .unwrap()
        .persistent;
    let hole = &drawing.sheets()[0].dimensions()[0];
    let projection = drawing_edit::projection(&replaced, &cache, document, hole.view).unwrap();
    let pick = model_io::dimension::confirmed(
        &projection.model,
        &projection.looking,
        hole.measures.items().next().unwrap(),
    )
    .unwrap();
    let mut expected = saved.clone();
    let drawing_module::Measures::Diameter(reference) = &saved.dimension(hole.id).unwrap().measures
    else {
        panic!("the plate marks the diameter of the first hole");
    };
    // A rebuild can round a circle's length or center differently across platforms.
    // Check that fingerprint geometrically and every other field exactly.
    let mut local = reference.clone();
    assert!(local.on.fingerprint.matches(&pick.on.fingerprint));
    local.on.fingerprint = pick.on.fingerprint;
    assert_eq!(local, pick);
    module::DataSection::apply(
        &mut expected,
        drawing_module::DrawingTransaction::EditDimension {
            id: hole.id,
            change: drawing_module::DimensionChange::SetMeasures(Box::new(
                drawing_module::Measures::Diameter(local),
            )),
        },
    );
    module::DataSection::apply(&mut drawing, repair.writes[0].clone());
    assert_eq!(drawing, expected);
    assert_eq!(rows(&confirmed)[2]["trust"], "sure");
}

impl Fixture {
    fn candidates(&self, snapshot: Uuid) -> Vec<Value> {
        drawing_edit::candidates(&self.view(), &self.cache, self.document, snapshot, 0).unwrap()
            ["items"]
            .as_array()
            .unwrap()
            .clone()
    }
    fn dimension_row(&self, id: Uuid) -> Value {
        self.page(0)["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["dimension"] == json!(id))
            .unwrap()
            .clone()
    }
}

#[test]
fn scoped_projection_picks_add_and_repick_associative_dimensions() {
    let mut f = Fixture::open();
    let snapshot = Uuid::new_v4();
    let candidates = f.candidates(snapshot);
    let pick = |bounds: Value| {
        candidates
            .iter()
            .find(|item| item["bounds_mm"] == bounds)
            .unwrap_or_else(|| panic!("{bounds} {candidates:?}"))["selection"]
            .clone()
    };
    let vertical = pick(json!([[178.5, 108.0], [178.5, 124.0]]));
    let upper = pick(json!([[128.5, 124.0], [178.5, 124.0]]));
    let side = pick(json!([[78.5, 124.0], [108.5, 124.0]]));
    let add = json!({"action":"add_dimension","sheet":f.sheet,"view":f.view,"picks":[vertical],"at_mm":[195.0,116.0],"decimals":4});
    let edit = serde_json::from_value(add.clone()).unwrap();
    drawing_edit::validate_picks(&f.view(), &f.cache, f.document, &edit).unwrap();
    let mut bad = add.clone();
    bad["picks"] = json!([vertical, side]);
    assert!(matches!(f.prepare(bad), Err(Error::Stale)));
    for (field, other) in [
        ("snapshot", json!(Uuid::new_v4())),
        ("id", json!(Uuid::new_v4())),
        ("path", json!([Uuid::new_v4()])),
        ("document", json!(f.source)),
        ("kind", json!("step")),
    ] {
        let mut bad = add.clone();
        bad["picks"][0][field] = other;
        assert!(f.prepare(bad).is_err());
    }
    let id = f.apply(add.clone()).id;
    let row = f.dimension_row(id);
    assert_eq!(row["value_mm"], 32.);
    assert_eq!(row["at_mm"], json!([195.0, 116.0]));
    f.apply(json!({"action":"repick_dimension","dimension":id,"picks":[upper],"kind":"aligned"}));
    let angle=f.apply(json!({"action":"add_dimension","view":f.view,"picks":[vertical,upper],"kind":"angle","at_mm":[165,110]})).id;
    f.reopen();
    let row = f.dimension_row(id);
    assert_eq!(row["value_mm"], 100.);
    assert_eq!(row["decimals"], 4);
    assert_eq!(row["trust"], "sure");
    assert_eq!(f.dimension_row(angle)["value_deg"], 90.);
    f.apply(json!({"action":"edit_view","view":f.view,"hidden":true}));
    assert!(matches!(f.prepare(add), Err(Error::Stale)));
    f.apply(json!({"action":"delete_dimension","dimension":id}));
    assert!(f.read().dimension(id).is_none());
}

#[test]
fn same_size_holes_have_distinct_picks_and_a_source_edit_invalidates_both() {
    let reg = modules::registry();
    let plate = Project::from_bytes(
        include_bytes!("../../cadara/tests/data/assistant-drawing/plate"),
        &reg,
    )
    .unwrap();
    let cache = ModelCache::new(modules::kinds());
    let history = plate.history(&reg).unwrap();
    let at = |position| {
        let key = history.entry(position).unwrap().key;
        let copy = plate
            .read_only_at(&reg, Some(key), project::UserStateAt::Present)
            .unwrap();
        Arc::new(copy.create_view(&reg).unwrap())
    };
    let before = at(11);
    let doc = before
        .documents()
        .find(|doc| {
            before
                .open_data_by_id::<DrawingModule>(doc.primary())
                .is_some()
        })
        .unwrap();
    let document = doc.id.uuid();
    let token = Uuid::new_v4();
    let page = drawing_edit::candidates(&before, &cache, document, token, 0).unwrap();
    let mut holes: Vec<_> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            row["single_kinds"]
                .as_array()
                .unwrap()
                .contains(&json!("diameter"))
        })
        .collect();
    holes.sort_by(|a, b| {
        a["bounds_mm"][0][0]
            .as_f64()
            .unwrap()
            .total_cmp(&b["bounds_mm"][0][0].as_f64().unwrap())
    });
    assert!(holes.len() >= 2, "{page}");
    assert_ne!(holes[0]["selection"], holes.last().unwrap()["selection"]);
    for row in [holes[0], holes.last().unwrap()] {
        let edit:Edit=serde_json::from_value(json!({"action":"add_dimension","sheet":row["sheet"],"view":row["view"],"picks":[row["selection"]],"kind":"diameter"})).unwrap();
        drawing_edit::validate_picks(&before, &cache, document, &edit).unwrap();
        let id = Uuid::new_v4();
        let first = plan(&before, &cache, document, &edit, id).unwrap();
        assert_eq!(
            first.writes,
            plan(
                &before,
                &ModelCache::new(modules::kinds()),
                document,
                &edit,
                id
            )
            .unwrap()
            .writes
        );
        assert!(matches!(
            plan(&at(13), &cache, document, &edit, id),
            Err(Error::Stale)
        ));
    }
}

#[test]
fn a_dimension_gets_a_tolerance_and_text_and_loses_them_again() {
    let mut f = Fixture::open();
    let id = f.dimension;
    let edit = |f: &mut Fixture, fields: Value| {
        let mut command = json!({"action":"edit_dimension","dimension":id});
        let all = command.as_object_mut().unwrap();
        all.extend(fields.as_object().unwrap().clone());
        f.apply(command);
        f.dimension_row(id)
    };
    let number = f.dimension_row(id)["label"].as_str().unwrap().to_owned();
    assert!(f.dimension_row(id).get("measured_label").is_none());
    for (tolerance, reads) in [
        (json!({"symmetric_mm":0.1}), "±0.1"),
        (json!({"upper_mm":0.2,"lower_mm":-0.1}), "+0.2/-0.1"),
        (json!({"fit":"H7"}), "H7"),
    ] {
        let row = edit(&mut f, json!({"tolerance":tolerance}));
        assert_eq!(row["label"], format!("{number} {reads}"));
        assert_eq!(row["measured_label"], number.as_str());
        assert_eq!(row["tolerance"], tolerance);
    }
    let row = edit(&mut f, json!({"text":{"before":"2x "}}));
    assert_eq!(row["label"], format!("2x {number} H7"));
    assert_eq!(row["text"], json!({"before":"2x ","after":""}));

    // A text in place of the number takes the tolerance with it and keeps the value readable.
    let value = row["value_mm"].clone();
    let row = edit(&mut f, json!({"text":{"instead":"see note"}}));
    assert_eq!(row["label"], "see note");
    assert_eq!(row["measured_label"], number.as_str());
    assert_eq!(row["value_mm"], value);
    assert!(row.get("tolerance").is_none(), "{row}");
    let refused = f.prepare(json!({
        "action":"edit_dimension","dimension":id,"tolerance":{"fit":"H7"},
    }));
    assert!(matches!(refused, Err(Error::Design(_))));
    let row = edit(
        &mut f,
        json!({"text":"measured","tolerance":{"symmetric_mm":0.5}}),
    );
    assert_eq!(row["label"], format!("{number} ±0.5"));
    let row = edit(&mut f, json!({"tolerance":"none"}));
    assert_eq!(row["label"], number.as_str());

    let refuse = |fields: Value| {
        let mut command = json!({"action":"edit_dimension","dimension":id});
        let all = command.as_object_mut().unwrap();
        all.extend(fields.as_object().unwrap().clone());
        f.prepare(command).err().expect("it can't have it")
    };
    let says = |error| match error {
        Error::Design(why) => why,
        other => panic!("{other:?}"),
    };
    let fit = says(refuse(json!({"tolerance":{"fit":"Q7"}})));
    assert_eq!(fit, "Type a fit like H7, g6 or H7/g6.");
    // Degrees for a length.
    let degrees = refuse(json!({"tolerance":{"symmetric_deg":1}}));
    assert!(matches!(degrees, Error::Input(_)));
}

#[test]
fn a_new_dimension_comes_with_its_tolerance_and_text() {
    let mut f = Fixture::open();
    let id = f
        .apply(json!({
            "action":"add_dimension","view":f.view,"picks":{"overall":"width"},
            "tolerance":{"upper_mm":0,"lower_mm":-0.3},"text":{"after":" typ."},
        }))
        .id;
    let row = f.dimension_row(id);
    assert_eq!(row["label"], "100 0/-0.3 typ.");
    assert_eq!(row["value_mm"], 100.);
    assert_eq!(row["trust"], "sure");
}
