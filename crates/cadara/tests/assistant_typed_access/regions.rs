//! Region selections are temporary. Only the exact checked feature can
//! enter the project, where History must still recognize it after reopening.
#[path = "region_history.rs"]
mod history;

use super::{
    id, receipts::refuse_marked, revert, tamper, Create, Error, Feature, Fixture, ModelingChange,
    ModelingModule, Point2D, Rename, Role, Sketch, SketchEntity, SketchPoint, Tx, UserId, Window,
};
use crate::bare::bare;
use modeling_module::{
    operation::{
        extrude::{ExtrudeChange, ExtrudeExtent, RegionSelection},
        revolve::{RevolveChange, RevolveExtent},
    },
    profile::build_profile,
};
use module::DataSection;
use project::{Change, DataId, LogPayload};
use serde_json::{json, Value};
use uuid::Uuid;

fn circles() -> Sketch {
    let mut sketch = Sketch::default();
    for (n, x) in [(10, 4.), (20, 10.), (30, 16.)] {
        sketch.points.push((
            id(n),
            SketchPoint {
                pos: Point2D::new(x, 2.),
                fixed: true,
            },
        ));
        sketch.entities.push((
            id(n + 1),
            SketchEntity::Circle {
                center: id(n),
                radius: 1.,
            },
        ));
    }
    sketch
}

fn fixture() -> (Fixture, Uuid, DataId) {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    for n in [1, 2] {
        f.step(data, n, Feature::Sketch(circles()));
    }
    (f, doc.uuid(), data)
}

fn picks(w: &mut Window, doc: Uuid) -> Value {
    let page = w
        .call(
            "geometry",
            json!({"query":"regions","document":doc,"sketch":id(1)}),
        )
        .unwrap();
    let rows = page["result"]["items"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    json!([rows[2]["selection"], rows[0]["selection"]])
}

fn command(doc: Uuid, action: &str, picks: Option<&Value>) -> Value {
    let mut edit = json!({"action":action,"name":"Rings","mode":"new_body","sketch":id(1)});
    if let Some(selected) = picks {
        edit["regions"] = selected.clone();
    }
    if action == "extrude" {
        edit["depth_mm"] = json!(4.);
    } else {
        edit["axis"] = json!("y");
        edit["angle_deg"] = json!(90.);
    }
    json!({"op":"part_edit","document":doc,"edit":edit})
}

fn canonical() -> RegionSelection {
    let sketch = circles();
    let profile = build_profile(id(1), &sketch);
    let picks = [2, 0].map(|i| {
        let area = &profile.regions[i];
        profile.pick(area, area.probe)
    });
    RegionSelection::Regions(sketch.region_picks(id(1), picks.into()))
}

fn regions(feature: &Feature) -> &RegionSelection {
    match feature {
        Feature::Extrude(e) => &e.regions,
        Feature::Revolve(r) => &r.regions,
        _ => panic!(),
    }
}

fn corrupt(c: &mut Create, marker: &str) {
    let (sketch, regions) = match &mut c.operation {
        Feature::Extrude(e) => {
            if marker == "region_extent" {
                e.extent = ExtrudeExtent::Symmetric { depth: 4. };
            }
            (&mut e.sketch_id, &mut e.regions)
        }
        Feature::Revolve(r) => {
            if marker == "region_extent" {
                r.extent = RevolveExtent::Symmetric;
            }
            (&mut r.sketch_id, &mut r.regions)
        }
        _ => panic!(),
    };
    match marker {
        "region_extent" => (),
        "region_target" => *sketch = id(2),
        "region_subset" => *regions = canonical(),
        "region_all" => *regions = RegionSelection::All,
        "region_number" => c.part_number = Some(2),
        "region_input" => match &mut c.operation {
            Feature::Extrude(e) => e.taper = 89.5_f64.to_radians(),
            Feature::Revolve(r) => r.axis.as_mut().unwrap().flip = true,
            _ => panic!(),
        },
        _ => {
            let RegionSelection::Regions(items) = regions else {
                panic!()
            };
            match marker {
                "region_probe" => items[0].probe.x += 0.1,
                "region_metadata" => items[0].whole_sketch = true,
                "region_order" => items.reverse(),
                "region_duplicate" => items[1] = items[0].clone(),
                "region_empty" => items.clear(),
                _ => panic!(),
            }
        }
    }
}

pub(in super::super) fn alter(marker: &str, change: &Change) -> Change {
    let (data, Tx::Create(c)) = change.transaction::<ModelingModule>().unwrap() else {
        panic!()
    };
    let mut changed = c.clone();
    corrupt(&mut changed, marker);
    Change::new_transaction::<ModelingModule>(data, Tx::Create(changed))
}

#[test]
fn the_authority_reconstructs_both_selected_and_whole_sketch_creates() {
    let (f, doc, data) = fixture();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let selected = picks(&mut w, doc);
    for action in ["extrude", "revolve"] {
        let ops = json!([command(doc, action, Some(&selected))]);
        for what in ["order", "probe", "metadata", "target", "extent", "all"] {
            tamper(&mut w, doc, &ops, 0, &format!("tamper_region_{what}"));
        }
        let all = json!([command(doc, action, None)]);
        tamper(&mut w, doc, &all, 0, "tamper_region_subset");
        let mut original = Window::new(f.project().fork_replica(UserId::new()));
        original.batch(doc, &all, false, Uuid::new_v4()).unwrap();
        let key = original.project.log().last().unwrap().key();
        original.reopen();
        let now = original.view();
        let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
        assert_eq!(
            regions(&part.persistent.steps()[2].operation),
            &RegionSelection::All
        );
        original.undo_batch(key).unwrap();
    }
}

#[test]
fn region_handles_require_the_original_grant_snapshot_and_sketch() {
    let (mut f, doc, _) = fixture();
    let (second, data) = f.document::<ModelingModule>();
    f.step(data, 1, Feature::Sketch(circles()));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let selected = picks(&mut w, doc);
    let op = command(doc, "extrude", Some(&selected));
    let len = w.project.log_len();
    let mut other = op.clone();
    other["edit"]["sketch"] = json!(id(2));
    assert_eq!(
        w.batch(doc, &json!([other]), false, Uuid::new_v4()),
        Err(Error::Stale.at(0))
    );
    let redirected = command(second.uuid(), "extrude", Some(&selected));
    assert_eq!(
        w.batch(doc, &json!([redirected]), false, Uuid::new_v4()),
        Err(Error::Stale.at(0))
    );
    let point = json!({"op":"sketch_edit","document":doc,"edit":{
        "action":"point","sketch":id(1),"xy_mm":[22,2]}});
    assert_eq!(
        w.batch(doc, &json!([point, op]), false, Uuid::new_v4())
            .map_err(bare),
        Err(Error::Stale.at(1))
    );
    let mut independent = point;
    independent["document"] = json!(second);
    w.batch(doc, &json!([independent, op]), true, Uuid::new_v4())
        .unwrap();
    assert_eq!(w.project.log_len(), len);

    let mut viewer = Window::with_role(f.project().fork_replica(UserId::new()), Role::View);
    let fresh = picks(&mut viewer, doc);
    let mut stolen = selected;
    for pick in stolen.as_array_mut().unwrap() {
        pick["snapshot"] = fresh[0]["snapshot"].clone();
    }
    let stolen = json!([command(doc, "extrude", Some(&stolen))]);
    assert_eq!(
        viewer.batch(doc, &stolen, true, Uuid::new_v4()),
        Err(Error::Stale.at(0))
    );
    let valid = json!([command(doc, "extrude", Some(&fresh))]);
    viewer.batch(doc, &valid, true, Uuid::new_v4()).unwrap();
    assert_eq!(
        viewer.batch(doc, &valid, false, Uuid::new_v4()),
        Err(Error::ReadOnly)
    );
}

#[test]
fn checked_picks_replay_without_handles_and_revert_preserves_a_manual_name() {
    let (f, doc, data) = fixture();
    let before = f.view();
    let original = before.open_data_by_id::<ModelingModule>(data).unwrap();
    for (action, field, unit) in [("extrude", "depth", "mm"), ("revolve", "angle", "deg")] {
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let selection = picks(&mut w, doc);
        let mut create = command(doc, action, Some(&selection));
        create["as"] = json!("rings");
        let ops = json!([create, {"op":"part_edit","document":doc,"edit":{
            "action":"number","step":{"ref":"rings"},"field":field,"unit":unit,"value":12}}]);
        let request = Uuid::new_v4();
        w.batch(doc, &ops, false, request).unwrap();
        let key = w.project.log().last().unwrap().key();
        w.reopen();
        assert!(revert::committed(&w.project, request));
        assert_eq!(
            w.batch(doc, &ops, true, Uuid::new_v4()),
            Err(Error::Stale.at(0))
        );
        let now = w.view();
        let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
        assert_eq!(regions(&part.persistent.steps()[2].operation), &canonical());
        assert_eq!(part.persistent.build().body_count(), 2);
        let rename = Tx::Rename(Rename {
            id: id(1),
            new_name: "Later".into(),
        });
        let mut expected = original.persistent.clone();
        expected.apply(rename.clone());
        w.manual(&part, rename);
        w.undo_batch(key).unwrap();
        w.check_manual_undo(&original, &expected);
    }
}

#[test]
fn a_history_marker_cannot_supply_repaired_picks_or_wrong_create_metadata() {
    let (f, doc, data) = fixture();
    for action in ["extrude", "revolve"] {
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let selection = picks(&mut w, doc);
        let ops = json!([command(doc, action, Some(&selection))]);
        w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
        let LogPayload::Changes(changes) = w.project.log().last().unwrap().payload() else {
            panic!()
        };
        let (_, Tx::Create(c)) = changes[0].transaction::<ModelingModule>().unwrap() else {
            panic!()
        };
        for what in [
            "probe",
            "metadata",
            "duplicate",
            "empty",
            "target",
            "number",
            "input",
        ] {
            let mut altered = c.clone();
            corrupt(&mut altered, &format!("region_{what}"));
            refuse_marked(&f, data, Tx::Create(altered));
        }
    }
}

#[test]
fn a_pending_repick_on_an_older_feature_keeps_the_sketch_change_across_sessions() {
    use modeling_module::operation::{
        extrude::Extrude,
        pattern::{Axis, WorldAxis},
        revolve::Revolve,
    };
    for feature in [
        Feature::Extrude(Extrude {
            sketch_id: id(1),
            regions: canonical(),
            extent: ExtrudeExtent::Blind { depth: 4. },
            ..Extrude::default()
        }),
        Feature::Revolve(Revolve {
            sketch_id: id(1),
            regions: canonical(),
            axis: Some(Axis::world(WorldAxis::Y)),
            ..Revolve::default()
        }),
    ] {
        let repick = |picks| Tx::Edit {
            step_id: id(3),
            change: match feature {
                Feature::Extrude(_) => ModelingChange::Extrude(ExtrudeChange::SetRegions(picks)),
                _ => ModelingChange::Revolve(RevolveChange::SetRegions(picks)),
            },
        };
        let (mut f, doc, data) = fixture();
        f.step(data, 3, feature.clone());
        // A designer may repick. A marked assistant receipt may not.
        refuse_marked(&f, data, repick(RegionSelection::All));
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let add = json!([{"op":"sketch_edit","document":doc,"edit":{
            "action":"round_profile","sketch":id(1),"x_mm":22,"y_mm":2,"radius_mm":1}}]);
        w.batch(doc, &add, false, Uuid::new_v4()).unwrap();
        let key = w.project.log().last().unwrap().key();
        let now = w.view();
        let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
        let Feature::Sketch(sketch) = &part.persistent.steps()[0].operation else {
            panic!()
        };
        let profile = build_profile(id(1), sketch);
        let area = profile.regions.iter().find(|r| r.probe.x > 20.).unwrap();
        let picks = RegionSelection::Regions(vec![profile.pick(area, area.probe)]);
        w.manual(&part, repick(picks.clone()));
        w.project.undo();

        let rename = Tx::Rename(Rename {
            id: id(2),
            new_name: "Later".into(),
        });
        let mut other = Window::new(w.project.fork_replica(UserId::new()));
        other.manual(&part, rename.clone());
        let len = other.project.log_len();
        assert_eq!(other.undo_batch(key), Err(Error::Stale));
        assert_eq!(other.project.log_len(), len);

        w.project.redo();
        let redone = w.view();
        let part = redone.open_data_by_id::<ModelingModule>(data).unwrap();
        assert_eq!(regions(&part.persistent.steps()[2].operation), &picks);
        assert!(part.persistent.build().errors.is_empty());
        // A replacement on the same stack really does discard its Redo.
        w.project.undo();
        w.manual(&part, rename);
        w.undo_batch(key).unwrap();
    }
}

#[test]
fn redo_of_a_region_formed_by_an_expression_still_needs_that_parameter() {
    use modeling_module::{expression::Parameter, operation::extrude::Extrude};
    let (mut f, doc, data) = fixture();
    let offset = Parameter::new("offset", "22 mm");
    let pitch = Parameter::new("pitch", "3 mm");
    f.part_change(data, Tx::SetParameter(offset.clone()));
    f.part_change(data, Tx::SetParameter(pitch.clone()));
    f.step(
        data,
        3,
        Feature::Extrude(Extrude {
            sketch_id: id(1),
            extent: ExtrudeExtent::Blind { depth: 4. },
            ..Extrude::default()
        }),
    );
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let circle = json!([{"op":"sketch_edit","document":doc,"edit":{
        "action":"round_profile","sketch":id(1),"x_mm":"offset","y_mm":2,"radius_mm":1}}]);
    w.batch(doc, &circle, false, Uuid::new_v4()).unwrap();
    // Two circles overlap only at the new offset. A designer picks their intersection.
    let resize = |w: &mut Window, parameter: Uuid| {
        let edit = json!([{"op":"part_edit","document":doc,"edit":{
            "action":"edit_parameter","parameter":parameter,"expression":"17 mm"}}]);
        w.batch(doc, &edit, false, Uuid::new_v4()).unwrap();
        w.project.log().last().unwrap().key()
    };
    let key = resize(&mut w, offset.id);
    let unrelated = resize(&mut w, pitch.id);
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let model = part.persistent.build();
    let profile = build_profile(id(1), &model.sketches[0].1);
    let area = profile
        .regions
        .iter()
        .find(|r| {
            [16., 17.]
                .into_iter()
                .all(|x| r.probe.distance(Point2D::new(x, 2.)) < 1.)
        })
        .unwrap();
    let picks = RegionSelection::Regions(vec![profile.pick(area, area.probe)]);
    w.manual(
        &part,
        Tx::Edit {
            step_id: id(3),
            change: ModelingChange::Extrude(ExtrudeChange::SetRegions(picks)),
        },
    );
    w.project.undo();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    w.undo_batch(unrelated).unwrap();
    w.project.redo();
    let redone = w.view();
    let part = redone.open_data_by_id::<ModelingModule>(data).unwrap();
    assert!(part.persistent.build().lost_picks.is_empty());
}

#[test]
fn reverting_a_seat_keeps_two_independent_resizes_of_the_flange() {
    use modeling_module::expression::{Expression, Parameter, Units};

    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let doc = doc.uuid();
    let bore = Parameter::new("bore", "3 mm");
    let outer = Parameter::new("outer", "10 mm");
    f.part_change(data, Tx::SetParameter(bore.clone()));
    f.part_change(data, Tx::SetParameter(outer.clone()));
    f.step(data, 1, Feature::Sketch(Sketch::default()));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let circle = |radius| {
        json!({"op":"sketch_edit","document":doc,"edit":{
        "action":"round_profile","sketch":id(1),"x_mm":0,"y_mm":0,"radius_mm":radius}})
    };
    let circles = json!([circle("outer"), circle("bore + 2 mm"), circle("bore")]);
    w.batch(doc, &circles, false, Uuid::new_v4()).unwrap();

    let append = |w: &mut Window, seat: bool| {
        let page = w
            .call(
                "geometry",
                json!({"query":"regions","document":doc,"sketch":id(1)}),
            )
            .unwrap();
        let rows = page["result"]["items"].as_array().unwrap();
        let rings = rows
            .iter()
            .filter(|r| r["holes"] == 1)
            .map(|r| r["selection"].clone())
            .collect::<Vec<_>>();
        assert_eq!(rings.len(), 2);
        let issued = if seat {
            json!([rings[0]])
        } else {
            json!(rings)
        };
        let mode = if seat { "add" } else { "new_body" };
        let mut op = command(doc, "extrude", Some(&issued));
        op["edit"]["mode"] = json!(mode);
        op["edit"]["depth_mm"] = json!(if seat { 8 } else { 4 });
        w.batch(doc, &json!([op]), false, Uuid::new_v4()).unwrap();
        w.project.log().last().unwrap().key()
    };
    append(&mut w, false);
    let before = w.view();
    let mut expected = before
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent
        .clone();
    let key = append(&mut w, true);
    for (parameter, value) in [(bore, "4 mm"), (outer, "11 mm")] {
        // Each session can undo its own dimension independently.
        w = Window::new(w.project.fork_replica(UserId::new()));
        let view = w.view();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let edit = Tx::SetParameter(Parameter {
            expression: Expression::new(value, Units::default()),
            ..parameter
        });
        w.manual(&part, edit.clone());
        expected.apply(edit);
    }
    w.reopen();
    w.undo_batch(key).unwrap();
    let result = w.view();
    let part = result.open_data_by_id::<ModelingModule>(data).unwrap();
    assert_eq!(*part.persistent, expected);
    assert!(part.persistent.build().errors.is_empty());
}

#[test]
fn pending_holes_need_the_height_of_stock_created_after_the_batch() {
    use modeling_module::{
        expression::{Expression, Parameter, Units},
        number::{Input, Number},
        operation::extrude::{Extrude, ExtrudeMode},
    };

    let mut cube = Fixture::new();
    let (_, source) = cube.part(0.);
    let view = cube.view();
    let steps = view
        .open_data_by_id::<ModelingModule>(source)
        .unwrap()
        .persistent
        .steps();
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let (side, _, both) = history::side_holes();
    f.step(data, 1, steps[0].operation.clone());
    f.step(data, 3, Feature::Sketch(side));
    let height = Parameter::new("height", "0.5 mm");
    let spare = Parameter::new("spare", "0.5 mm");
    f.part_change(data, Tx::SetParameter(height.clone()));
    f.part_change(data, Tx::SetParameter(spare.clone()));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let raise = |w: &mut Window, p: Parameter| {
        let ops = json!([{"op":"part_edit","document":doc.uuid(),"edit":{
            "action":"edit_parameter","parameter":p.id,"expression":"1 mm"}}]);
        w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
        w.project.log().last().unwrap().key()
    };
    let key = raise(&mut w, height);
    let unrelated = raise(&mut w, spare);
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let add = |step, operation| {
        Tx::Create(Create {
            id: id(step),
            name: "Extrude".into(),
            before: None,
            operation,
            part_number: None,
            joins_touching: false,
            folder: None,
        })
    };
    w.manual(&part, add(2, steps[1].operation.clone()));
    w.manual(
        &part,
        Tx::SetExpression {
            step_id: id(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("height", Units::default())),
            settled: None,
        },
    );
    w.manual(
        &part,
        add(
            4,
            Feature::Extrude(Extrude {
                sketch_id: id(3),
                picked_mode: Some(ExtrudeMode::Subtract),
                regions: both,
                ..Extrude::default()
            }),
        ),
    );
    let now = w.view();
    let model = now
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent
        .build();
    design_tools::part_edit::check_profile_result(&now, data, &model, id(4)).unwrap();
    w.project.undo();
    let mut other = Window::new(w.project.fork_replica(UserId::new()));
    let len = other.project.log_len();
    assert_eq!(other.undo_batch(key), Err(Error::Stale));
    assert_eq!(other.project.log_len(), len);
    other.undo_batch(unrelated).unwrap();
}
