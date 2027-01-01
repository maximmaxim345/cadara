#![cfg(not(target_arch = "wasm32"))]

#[path = "../src/server/discovery/query.rs"]
pub mod query;

use std::collections::BTreeSet;

use design_commands::{
    assembly_edit::MAX_STEP_INSTANCES,
    part_edit::{MAX_PATTERN_COUNT, MAX_SOLID_INPUTS},
    schema,
};
use desktop_mcp::policy::{Call, Error, Operation};
use serde_json::{json, Value};
use uuid::Uuid;

#[test]
fn editor_schemas_are_closed_and_tagged() {
    for (op, schema, actions) in [
        ("sketch_edit", schema::sketch(), 37),
        ("part_edit", schema::part(), 57),
        ("drawing_edit", schema::drawing(), 23),
        ("assembly_edit", schema::assembly(), 59),
    ] {
        assert_eq!(schema["properties"]["op"]["const"], op);
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["required"], json!(["op", "document", "edit"]));
        let guide = op.strip_suffix("_edit").unwrap();
        let mut names = BTreeSet::new();
        for variant in schema["properties"]["edit"]["oneOf"].as_array().unwrap() {
            assert_eq!(variant["additionalProperties"], false);
            assert!(variant["required"]
                .as_array()
                .unwrap()
                .contains(&json!("action")));
            let action = variant["properties"]["action"]["const"].as_str().unwrap();
            assert!(names.insert(action));
            assert_eq!(
                query::parse(json!({"guide":guide,"action":action})),
                Some(query::Query::Action {
                    guide: guide.into(),
                    action: action.into()
                }),
            );
        }
        assert_eq!(names.len(), actions, "{op}");
    }
}

// Exercise the shared command parser and both routes into the desktop with
// the same operation. Reference resolution and model checks happen later.
fn check_operation(operation: &Value, valid: bool) {
    let typed = serde_json::from_value::<Operation>(operation.clone());
    assert_eq!(
        typed.as_ref().is_ok_and(Operation::valid),
        valid,
        "{operation}: {typed:?}"
    );
    let mut args = json!({"grant":Uuid::new_v4(),"revision":Uuid::new_v4(),
        "request_id":Uuid::new_v4(),"operations":[operation]});
    for tool in ["batch", "stage_chunk"] {
        if tool == "stage_chunk" {
            args["index"] = json!(0);
        }
        let call = Call::parse(tool, args.clone());
        if valid {
            assert!(call.is_ok(), "{tool} {operation}: {call:?}");
        } else {
            assert_eq!(call, Err(Error::Invalid), "{tool} {operation}");
        }
    }
}

/// The commands of a Part take one modeled in an Assembly, all others only a document.
#[test]
fn only_commands_on_a_part_name_one_modeled_in_an_assembly() {
    let id = Uuid::new_v4();
    let edits = [
        (
            schema::sketch(),
            json!({"action":"point","sketch":id,"xy_mm":[1,2]}),
            true,
        ),
        (
            schema::part(),
            json!({"action":"rename","step":id,"name":"Rib"}),
            true,
        ),
        (
            schema::assembly(),
            json!({"action":"rename_instance","instance":id,"name":"Rib"}),
            false,
        ),
        (
            schema::drawing(),
            json!({"action":"delete_note","sheet":id,"note":id}),
            false,
        ),
    ];
    for (schema, edit, takes) in edits {
        let part = &schema["properties"]["inline_part"];
        assert_eq!(part.is_object(), takes);
        let op = schema["properties"]["op"]["const"].clone();
        let mut command = json!({"op":op,"document":id,"edit":edit});
        check_operation(&command, true);
        command["inline_part"] = json!(Uuid::new_v4());
        check_operation(&command, takes);
        command["inline_part"] = json!({"ref":"leg"});
        check_operation(&command, takes);
        for wrong in [
            json!(null),
            json!(Uuid::nil()),
            json!("Leg"),
            json!([id]),
            json!({"ref":"no name"}),
        ] {
            command["inline_part"] = wrong;
            check_operation(&command, false);
        }
    }
}

#[test]
fn operation_and_action_names_do_not_depend_on_enum_order() {
    let command = json!({"op":"sketch_edit", "document":Uuid::new_v4(),
        "edit":{"action":"create", "plane":"xy", "name":"Bracket"}});
    check_operation(&command, true);
    for wrong in [json!(0), json!({"create":null}), json!(["create"])] {
        let mut numeric = command.clone();
        numeric["edit"]["action"] = wrong;
        check_operation(&numeric, false);
    }
    let mut numeric = command.clone();
    numeric["op"] = json!(3);
    check_operation(&numeric, false);

    let mut relation = command;
    relation["edit"] = json!({"action":"constrain","sketch":Uuid::new_v4(),
        "relation":{"kind":"horizontal", "line":Uuid::new_v4()}});
    check_operation(&relation, true);
    relation["edit"]["relation"]["kind"] = json!(0);
    check_operation(&relation, false);
}

#[test]
fn the_public_deserializer_and_the_trait_both_enforce_string_tags() {
    use design_commands::{part_edit::SweepProfile, sketch_edit::Edit};
    use serde::Deserialize;

    let create = json!({"action":"create","name":"Panel","plane":"xy"});
    assert_eq!(
        Edit::deserialize(create.clone()).unwrap(),
        serde_json::from_value::<Edit>(create).unwrap(),
    );
    let invalid = json!({"action":0,"name":"Panel","plane":"xy"});
    assert!(serde_json::from_value::<Edit>(invalid.clone()).is_err());
    assert!(Edit::deserialize(invalid).is_err());
    let positional = json!(["round", 8, 1]);
    assert!(serde_json::from_value::<SweepProfile>(positional.clone()).is_err());
    assert!(SweepProfile::deserialize(positional).is_err());
}

#[test]
fn the_command_tag_may_come_last_but_cannot_be_repeated() {
    let edit = r#"{"name":"Bracket","plane":"xy","action":"create"}"#;
    let input = format!(
        r#"{{"document":"{}","edit":{edit},"op":"sketch_edit"}}"#,
        Uuid::new_v4()
    );
    assert!(serde_json::from_str::<Operation>(&input).unwrap().valid());
    for name in ["op", "action", "name"] {
        let repeated = input.replace(
            &format!(r#""{name}":"#),
            &format!(r#""{name}":"other","{name}":"#),
        );
        assert!(serde_json::from_str::<Operation>(&repeated).is_err());
    }
}

struct Sample<'a> {
    fields: &'a Value,
    operation: Value,
}

impl<'a> Sample<'a> {
    // Each example supplies exactly the mandatory fields in the action guide.
    fn new(schema: &'a Value, edit: Value) -> Self {
        Self::instead(schema, edit, &[])
    }

    // `chosen` are fields another field can replace, so the schema can't require them.
    fn instead(schema: &'a Value, edit: Value, chosen: &[&str]) -> Self {
        let variant = schema["properties"]["edit"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["properties"]["action"]["const"] == edit["action"])
            .unwrap_or_else(|| panic!("missing schema for {edit}"));
        let required = variant["required"].as_array().unwrap();
        let example = edit.as_object().unwrap();
        assert_eq!(required.len() + chosen.len(), example.len(), "{edit}");
        let op = schema["properties"]["op"]["const"].as_str().unwrap();
        let sample = Self {
            fields: &variant["properties"],
            operation: json!({"op":op,"document":Uuid::new_v4(),"as":"result","edit":edit}),
        };
        check_operation(&sample.operation, true);
        let mut unnamed = sample.operation.clone();
        unnamed.as_object_mut().unwrap().remove("as");
        check_operation(&unnamed, true);
        for (field, value) in example {
            assert_ne!(
                required.contains(&json!(field)),
                chosen.contains(&field.as_str()),
                "{field} in {edit}"
            );
            assert!(sample.fields.get(field).is_some(), "{field} in {edit}");
            let mut missing = sample.operation.clone();
            missing["edit"].as_object_mut().unwrap().remove(field);
            check_operation(&missing, false);
            sample.check_field(field, Value::Null, false);
            if value.get("ref").is_some() {
                sample.target(field);
            } else if let Some(flag) = value.as_bool() {
                assert_eq!(sample.fields[field]["type"], "boolean");
                sample.check_field(field, json!(!flag), true);
                sample.check_field(field, json!(0), false);
            } else if field == "name" {
                sample.name(1024);
            }
        }
        let tag = edit["action"].as_str().unwrap();
        sample.check_field("action", json!({(tag):null}), false);
        let mut op_tag = sample.operation.clone();
        op_tag["op"] = json!({(op):null});
        check_operation(&op_tag, false);
        sample.reject_extra("transaction", json!({}));
        sample
    }

    fn check_field(&self, field: &str, value: Value, valid: bool) {
        let mut operation = self.operation.clone();
        operation["edit"][field] = value;
        check_operation(&operation, valid);
    }

    fn reject_extra(&self, field: &str, value: Value) {
        assert!(self.fields.get(field).is_none());
        self.check_field(field, value, false);
    }

    fn target(&self, field: &str) {
        target_schema(&self.fields[field]);
        self.check_field(field, json!(Uuid::new_v4()), true);
        self.check_field(field, json!({"ref":"a".repeat(64)}), true);
        for bad in [
            json!(Uuid::nil()),
            json!(vec![1; 16]),
            json!({"ref":"a".repeat(65)}),
            json!({"ref":"bad.name"}),
            json!({"ref":"name","document":Uuid::new_v4()}),
            json!({"document":self.operation["document"],"id":Uuid::new_v4(),
                "snapshot":Uuid::new_v4(),"kind":"step","path":[]}),
        ] {
            self.check_field(field, bad, false);
        }
    }

    fn name(&self, limit: usize) {
        let name = &self.fields["name"];
        assert_eq!(name["type"], "string");
        assert_eq!(name["minLength"], 1);
        assert_eq!(name["maxLength"], limit);
        self.check_field("name", json!("a".repeat(limit)), true);
        for bad in [
            json!(""),
            json!(" "),
            json!("x\ny"),
            json!("x\u{202e}y"),
            json!("a".repeat(limit + 1)),
            Value::Null,
        ] {
            self.check_field("name", bad, false);
        }
    }

    fn choices(&self, field: &str, count: usize) {
        let choice = &self.fields[field];
        assert_eq!(choice["type"], "string");
        let choices = choice["enum"].as_array().unwrap();
        let names = choices
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect::<BTreeSet<_>>();
        assert_eq!(names.len(), count);
        assert_eq!(choices.len(), count);
        assert!(choices.contains(&self.operation["edit"][field]));
        for name in names {
            self.check_field(field, json!(name), true);
            // Serde also accepts a unit enum as a single-key map by default.
            self.check_field(field, json!({(name):null}), false);
        }
        self.check_field(field, json!("invalid"), false);
    }

    fn positive_number(&self, field: &str, max: f64) {
        let number = &self.fields[field];
        assert_eq!(number["type"], "number");
        assert_eq!(number["minimum"].as_f64(), Some(0.001));
        assert_eq!(number["maximum"].as_f64(), Some(max));
        for value in [0.001, max] {
            self.check_field(field, json!(value), true);
        }
        for bad in [
            json!(-1),
            json!(0),
            json!(0.0009),
            json!(max + 0.001),
            json!("2"),
        ] {
            self.check_field(field, bad, false);
        }
    }

    fn targets(&self, field: &str, min: usize, max: usize) {
        let list = &self.fields[field];
        assert_eq!(list["type"], "array");
        assert_eq!(list["minItems"], min);
        assert_eq!(list["maxItems"], max);
        assert_eq!(list["uniqueItems"], true);
        target_schema(&list["items"]);
        let ids = (0..=max).map(|_| Uuid::new_v4()).collect::<Vec<_>>();
        for (size, valid) in [(min - 1, false), (min, true), (max, true), (max + 1, false)] {
            self.check_field(field, json!(&ids[..size]), valid);
        }
        let list = |a: Value, b: Value| {
            let mut list = vec![a, b];
            list.extend(ids[2..min.max(2)].iter().map(|id| json!(id)));
            Value::Array(list)
        };
        self.check_field(field, list(json!(ids[0]), json!({"ref":"another"})), true);
        for bad in [
            list(json!(ids[0]), json!(ids[0])),
            list(json!({"ref":"a"}), json!({"ref":"a"})),
            list(json!(ids[0]), json!(Uuid::nil())),
            list(json!(ids[0]), json!({"ref":""})),
        ] {
            self.check_field(field, bad, false);
        }
    }

    fn vector(&self, field: &str, size: usize) {
        let vector = &self.fields[field];
        assert_eq!(vector["type"], "array");
        assert_eq!(vector["minItems"], size);
        assert_eq!(vector["maxItems"], size);
        assert_eq!(
            vector["items"],
            json!({"type":"number","minimum":-1_000_000,"maximum":1_000_000})
        );
        self.check_field(field, json!(vec!["1"; size]), false);
        for count in [size - 1, size + 1] {
            self.check_field(field, json!(vec![1; count]), false);
        }
        for axis in 0..size {
            let mut coords = vec![0_i32; size];
            for value in [-1_000_001, -1_000_000, 1_000_000, 1_000_001] {
                coords[axis] = value;
                self.check_field(field, json!(coords), value.abs() <= 1_000_000);
            }
        }
    }
}

fn target_schema(field: &Value) {
    let variants = field["anyOf"].as_array().unwrap();
    assert_eq!(variants.len(), 2);
    assert!(
        variants.contains(&json!({"type":"string","format":"uuid"})),
        "{field}"
    );
    let named = json!({"type":"object","additionalProperties":false,"required":["ref"],
        "properties":{"ref":{"type":"string","pattern":"^[a-zA-Z0-9_]{1,64}$"}}});
    assert!(variants.contains(&named), "{field}");
}

#[test]
fn round_profiles_and_coordinates_accept_signed_positions_and_positive_radii() {
    let sketch = schema::sketch();
    let circle = Sample::new(
        &sketch,
        json!({"action":"round_profile","sketch":{"ref":"profile"},
            "x_mm":"-span / 2","y_mm":0,"radius_mm":"span / 4"}),
    );
    let offset = Sample::new(
        &sketch,
        json!({"action":"set_coordinate","sketch":{"ref":"profile"},
            "constraint":{"ref":"horizontal"},"offset_mm":-8}),
    );
    for (sample, field) in [
        (&circle, "x_mm"),
        (&circle, "y_mm"),
        (&offset, "offset_mm"),
        (&circle, "radius_mm"),
    ] {
        let prop = &sample.fields[field];
        let choices = prop["anyOf"].as_array().unwrap_or_else(|| panic!("{prop}"));
        assert_eq!(choices.len(), 2);
        let number = choices.iter().find(|s| s["type"] == "number").unwrap();
        assert!(
            choices.contains(&json!({"type":"string","minLength":1,"maxLength":1024})),
            "{prop}"
        );
        let (min, max) = if field == "radius_mm" {
            (0.001, 500_000.)
        } else {
            (-1_000_000., 1_000_000.)
        };
        assert_eq!(number["minimum"].as_f64(), Some(min), "{prop}");
        // The radius also has a tighter limit outside the number/string union.
        let upper = number["maximum"].as_f64().unwrap();
        assert_eq!(
            prop["maximum"].as_f64().map_or(upper, |m| m.min(upper)),
            max,
            "{prop}"
        );
        for valid in [
            json!(min),
            json!(max),
            json!("span / 2"),
            json!("a".repeat(1024)),
        ] {
            sample.check_field(field, valid, true);
        }
        for bad in [
            json!(min - 0.001),
            json!(max + 0.001),
            json!(""),
            json!("a".repeat(1025)),
            json!(true),
        ] {
            sample.check_field(field, bad, false);
        }
    }
    assert_eq!(offset.fields["replace_expression"]["type"], "boolean");
    offset.check_field("replace_expression", json!(true), true);
    offset.check_field("replace_expression", Value::Null, false);
}

#[test]
fn profiles_and_fit_points_use_the_same_bounds_in_both_edit_paths() {
    let schema = schema::sketch();
    let polygon = Sample::new(
        &schema,
        json!({"action":"regular_polygon","sketch":{"ref":"plate"},"x_mm":0,"y_mm":"inset",
          "sides":6,"radius_mm":"across_flats / 2","fit":"circumscribed"}),
    );
    polygon.choices("fit", 2);
    assert_eq!(polygon.fields["sides"]["minimum"], 3);
    assert_eq!(polygon.fields["sides"]["maximum"], 32);
    for (count, ok) in [(2, false), (3, true), (32, true), (33, false)] {
        polygon.check_field("sides", json!(count), ok);
    }
    polygon.check_field("radius_mm", json!(500_000), true);
    polygon.check_field("radius_mm", json!(500_001), false);
    let slot = Sample::new(
        &schema,
        json!({"action":"slot","sketch":{"ref":"slot"},"x_mm":"-pitch/2","y_mm":3,
          "width_mm":6,"spacing_mm":"pitch"}),
    );
    for key in ["spacing_mm", "width_mm"] {
        slot.check_field(key, json!(0), false);
        slot.check_field(key, json!("  "), false);
        slot.check_field(key, json!(1_000_001), false);
        slot.check_field(key, json!(1_000_000), true);
    }
    slot.check_field("vertical", json!(true), true);
    slot.check_field("vertical", json!(1), false);
    let spline = Sample::new(
        &schema,
        json!({"action":"spline","sketch":{"ref":"path"},"through":[{"ref":"a"},{"ref":"b"},{"ref":"c"}]}),
    );
    spline.targets("through", 3, 16);
    spline.check_field("closed", json!(true), true);
    spline.check_field("closed", json!(null), false);
}

#[test]
fn a_sweep_names_an_ordered_path_and_one_unambiguous_profile() {
    let part = schema::part();
    let sweep = Sample::new(
        &part,
        json!({"action":"sweep","name":"Tubing","mode":"new_body","path_sketch":{"ref":"rail"},
        "path":[{"ref":"spline"}],"profile":{"kind":"round","diameter_mm":10}}),
    );
    sweep.choices("mode", 3);
    sweep.targets("path", 1, MAX_SOLID_INPUTS);
    let cases = sweep.fields["profile"]["oneOf"].as_array().unwrap();
    assert_eq!(cases.len(), 2);
    for case in cases {
        assert_eq!(case["additionalProperties"], false);
        let fields = &case["properties"];
        match fields["kind"]["const"].as_str().unwrap() {
            "round" => {
                assert_eq!(fields["wall_mm"]["type"], "number");
                assert_eq!(fields["wall_mm"]["exclusiveMaximum"], 500_000);
                assert!(!case["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("wall_mm")));
            }
            "sketch" => target_schema(&fields["sketch"]),
            other => panic!("unexpected profile {other}"),
        }
    }
    sweep.check_field(
        "profile",
        json!({"kind":"round","diameter_mm":10,"wall_mm":2}),
        true,
    );
    sweep.check_field(
        "profile",
        json!({"kind":"sketch","sketch":{"ref":"cross_section"}}),
        true,
    );
    for bad in [
        json!({"kind":"sketch","sketch":{"ref":"rail"}}),
        json!({"kind":"sketch","sketch":Uuid::nil()}),
        json!({"kind":"round","diameter_mm":10,"wall_mm":5}),
        json!({"kind":"round","diameter_mm":10,"wall_mm":null}),
        json!({"kind":"round","diameter_mm":0}),
        json!({"kind":"round","diameter_mm":10,"sketch":{"ref":"extra"}}),
        json!({"kind":"sketch","sketch":{"ref":"profile"},"diameter_mm":10}),
        json!({"kind":{"round":null},"diameter_mm":10}),
    ] {
        sweep.check_field("profile", bad, false);
    }
}

#[test]
fn moving_a_point_and_releasing_a_fix_address_different_targets() {
    let sketch = schema::sketch();
    let point = Sample::new(
        &sketch,
        json!({"action":"move_point","sketch":{"ref":"s"},
            "point":{"ref":"p"},"xy_mm":[-2,4]}),
    );
    point.vector("xy_mm", 2);
    point.reject_extra("fixed", json!(false));
    let release = Sample::new(
        &sketch,
        json!({"action":"release_fix","sketch":{"ref":"s"},
            "geometry":{"ref":"p"}}),
    );
    release.reject_extra("point", json!({"ref":"p"}));
}

#[test]
fn loft_and_combine_require_distinct_inputs_and_different_modes() {
    let part = schema::part();
    let loft = Sample::new(
        &part,
        json!({"action":"loft","name":"Reducer",
            "sections":[{"ref":"lower"},{"ref":"upper"}],"mode":"new_body"}),
    );
    loft.targets("sections", 2, MAX_SOLID_INPUTS);
    loft.choices("mode", 3);
    loft.check_field("mode", json!("intersect"), false);
    let combine = Sample::new(
        &part,
        json!({"action":"combine","name":"Pocket",
            "target_step":{"ref":"plate"},"tool_steps":[{"ref":"cutter"}],"mode":"subtract","keep_tools":false}),
    );
    combine.targets("tool_steps", 1, MAX_SOLID_INPUTS);
    combine.choices("mode", 3);
    combine.check_field("mode", json!("new_body"), false);
    combine.check_field("tool_steps", json!([{"ref":"plate"}]), false);
}

#[test]
fn moving_and_scaling_bodies_require_a_change() {
    let part = schema::part();
    let shift = Sample::instead(
        &part,
        json!({"action":"move","name":"Shift",
            "body_step":{"ref":"plate"},"translation_mm":[3,0,0]}),
        &["translation_mm"],
    );
    shift.vector("translation_mm", 3);
    shift.check_field("translation_mm", json!([0, 0, -0.001]), true);
    shift.check_field("translation_mm", json!([0, 0, 0]), false);
    shift.check_field("translation_mm", json!([0.0009, 0.0009, 0.0009]), false);
    shift.check_field("rotation_deg", json!([0, 0, 360]), true);
    shift.check_field("rotation_deg", json!([0, 0, 361]), false);
    shift.check_field("more_body_steps", json!([{"ref":"lid"}]), true);
    shift.check_field("more_body_steps", json!([{"ref":"plate"}]), false);
    shift.check_field("pivot", json!({"kind":"origin"}), true);
    shift.check_field("pivot", json!({"kind":"point","at_mm":[1,2,3]}), true);
    shift.check_field("pivot", json!({"kind":"point"}), false);
    shift.check_field("pivot", json!({"kind":"origin","at_mm":[1,2,3]}), false);
    let turn = json!({"action":"move","name":"Turn","body_step":{"ref":"plate"},
        "translation_mm":[0,0,0],"rotation_deg":[0,0,45]});
    check_operation(
        &json!({"op":"part_edit","document":Uuid::new_v4(),"edit":turn}),
        true,
    );
    let scale = Sample::new(
        &part,
        json!({"action":"scale","name":"Shrink",
            "body_steps":[{"ref":"plate"}],"factor":0.8,"center":"bodies"}),
    );
    scale.targets("body_steps", 1, MAX_SOLID_INPUTS);
    scale.choices("center", 2);
    scale.positive_number("factor", 1000.);
    assert_eq!(scale.fields["factor"]["not"], json!({"const":1}));
    scale.check_field("factor", json!(1.), false);
}

#[test]
fn patterns_and_mirrors_use_one_step_and_a_world_axis_or_plane() {
    let part = schema::part();
    let linear = Sample::new(
        &part,
        json!({"action":"linear_pattern","name":"Array","source":"body",
            "step":{"ref":"boss"},"axis":"x","count":2,"spacing_mm":30}),
    );
    let circular = Sample::instead(
        &part,
        json!({"action":"circular_pattern","name":"Ring","source":"feature",
            "step":{"ref":"bore"},"axis":"z","count":4,"angle_deg":360}),
        &["axis"],
    );
    let mirror = Sample::instead(
        &part,
        json!({"action":"mirror","name":"Pair","source":"body","step":{"ref":"boss"},"plane":"yz"}),
        &["plane"],
    );
    for edit in [&linear, &circular, &mirror] {
        edit.choices("source", 2);
        assert_eq!(edit.fields["source"], linear.fields["source"]);
        edit.check_field("source", json!("bodies"), false);
        edit.check_field("step", json!([{"ref":"boss"}]), false);
        edit.reject_extra("steps", json!([{"ref":"boss"}]));
        edit.reject_extra("new_body", json!(false));
    }
    mirror.choices("plane", 3);
    mirror.check_field("plane", json!("z"), false);
    mirror.reject_extra("axis", json!("x"));
    mirror.reject_extra("count", json!(2));
    for edit in [&linear, &circular] {
        edit.choices("axis", 3);
        edit.check_field("axis", json!("xy"), false);
        edit.check_field("axis", json!([0, 0, 1]), false);
        edit.reject_extra("plane", json!("xy"));
        edit.reject_extra("reverse", json!(true));
        edit.reject_extra("second_count", json!(2));
        let count = &edit.fields["count"];
        assert_eq!(count["type"], "integer");
        assert_eq!(count["minimum"], 2);
        assert_eq!(count["maximum"], MAX_PATTERN_COUNT);
        for value in [2, MAX_PATTERN_COUNT] {
            edit.check_field("count", json!(value), true);
        }
        for bad in [
            json!(-1),
            json!(0),
            json!(1),
            json!(MAX_PATTERN_COUNT + 1),
            json!(2.5),
            json!("3"),
            json!(u64::MAX),
        ] {
            edit.check_field("count", bad, false);
        }
    }
    circular.positive_number("angle_deg", 360.);
    circular.reject_extra("spacing_mm", json!(2));
    linear.positive_number("spacing_mm", 1_000_000.);
    linear.reject_extra("angle_deg", json!(90));

    // The count includes the source, so three instances span two gaps.
    let mut span = linear.operation.clone();
    span["edit"]["count"] = json!(3);
    span["edit"]["spacing_mm"] = json!(500_000);
    check_operation(&span, true);
    span["edit"]["spacing_mm"] = json!(500_000.001);
    check_operation(&span, false);
}

#[test]
fn exploded_view_steps_bound_distinct_instances_and_the_whole_translation() {
    let assembly = schema::assembly();
    let explosion = json!({"ref":"apart"});
    let step = json!({"ref":"side"});
    for mut edit in [
        json!({"action":"create_explosion","name":"Lid off"}),
        json!({"action":"add_step","explosion":explosion}),
        json!({"action":"edit_step","explosion":explosion,"step":step}),
    ] {
        edit["instances"] = json!([{"ref":"lid"}]);
        edit["translation_mm"] = json!([0, 0, 20]);
        let motion = Sample::new(&assembly, edit);
        motion.targets("instances", 1, MAX_STEP_INSTANCES);
        motion.vector("translation_mm", 3);
        assert_eq!(
            motion.fields["translation_mm"]["not"],
            json!({"const":[0,0,0]})
        );
        motion.check_field("translation_mm", json!([0, 0, 0]), false);
        motion.check_field("translation_mm", json!([0, 0, 0.001]), true);
        // The parser also checks the length of the vector, even when every
        // component is individually in the advertised range.
        motion.check_field("translation_mm", json!([0.0008, 0.0008, 0]), true);
        motion.check_field("translation_mm", json!([0, 0, 0.0009]), false);
        motion.check_field("translation_mm", json!([1_000_000, 1_000_000, 0]), false);
    }
    let remove = Sample::new(
        &assembly,
        json!({"action":"remove_step","explosion":explosion,"step":step}),
    );
    remove.reject_extra("instances", json!([{"ref":"lid"}]));
    Sample::new(
        &assembly,
        json!({"action":"rename_explosion","explosion":explosion,"name":"Cover off"}),
    );
    let trails = Sample::new(
        &assembly,
        json!({"action":"set_trails","explosion":explosion,"trails":false}),
    );
    trails.reject_extra("step", step);
}

#[test]
fn drawing_sources_and_explosions_cannot_use_cross_document_aliases() {
    let drawing = schema::drawing();
    let source = Uuid::new_v4();
    let sheet = Sample::new(
        &drawing,
        json!({"action":"add_sheet","source_document":source,"direction":"iso"}),
    );
    sheet.name(100);
    sheet.check_field("name", json!("図".repeat(100)), true);
    sheet.check_field("name", json!("図".repeat(101)), false);
    sheet.choices("direction", 7);
    sheet.reject_extra("sheet", json!(Uuid::new_v4()));
    sheet.reject_extra("explosion", json!(Uuid::new_v4()));
    let show = Sample::new(
        &drawing,
        json!({"action":"set_explosion","sheet":{"ref":"page"},
            "view":{"ref":"base"},"source_document":source,"explosion":"assembled"}),
    );
    let uuid = json!({"type":"string","format":"uuid"});
    for edit in [&sheet, &show] {
        assert_eq!(edit.fields["source_document"], uuid);
        edit.check_field("source_document", json!({"ref":"assembly"}), false);
        edit.check_field("source_document", json!(Uuid::nil()), false);
        edit.check_field("source_document", json!(vec![1; 16]), false);
    }
    let variants = show.fields["explosion"]["anyOf"].as_array().unwrap();
    assert_eq!(variants.len(), 2);
    assert!(variants.contains(&uuid));
    assert!(
        variants.contains(&json!({"type":"string","enum":["assembled"]})),
        "{variants:?}"
    );
    show.reject_extra("direction", json!("iso"));
    show.check_field("explosion", json!(Uuid::new_v4()), true);
    for bad in [
        json!({"ref":"apart"}),
        json!(Uuid::nil()),
        json!("clear"),
        json!(vec![1; 16]),
        json!({"assembled":null}),
    ] {
        show.check_field("explosion", bad, false);
    }
}

#[test]
fn an_edge_selection_requires_named_fields_and_a_string_kind() {
    let document = Uuid::new_v4();
    let snapshot = Uuid::new_v4();
    let edge = Uuid::new_v4();
    let fillet = |pick: Value| {
        json!({"op":"part_edit","document":document,"edit":{
            "action":"fillet","name":"Rim","radius_mm":2,"edges":[pick]}})
    };
    let mut pick = json!({"kind":"edge","id":edge,"snapshot":snapshot,
                         "path":[], "document":document});
    check_operation(&fillet(pick.clone()), true);
    check_operation(
        &fillet(json!([snapshot, document, "edge", edge, []])),
        false,
    );
    pick["kind"] = json!({"edge":null});
    check_operation(&fillet(pick), false);
}

#[test]
fn extrude_and_revolve_can_use_the_regions_of_one_snapshot() {
    let schema = schema::part();
    let document = Uuid::new_v4();
    let snapshot = Uuid::new_v4();
    let sketch = Uuid::new_v4();
    let pick = || {
        json!({"snapshot":snapshot, "document":document, "kind":"region",
                         "path":[], "id":Uuid::new_v4()})
    };
    let first = pick();
    for edit in [
        json!({"action":"extrude","name":"Flange","mode":"new_body","depth_mm":10,"sketch":sketch}),
        json!({"action":"revolve","name":"Collar","mode":"new_body","axis":"x","angle_deg":360,"sketch":sketch}),
    ] {
        let operation = json!({"op":"part_edit","document":document,"edit":edit});
        check_operation(&operation, true);
        let with_regions = |list: Value, valid| {
            let mut selected = operation.clone();
            selected["edit"]["regions"] = list;
            check_operation(&selected, valid);
        };
        with_regions(json!([first]), true);
        let mut picks = (0..design_commands::part_edit::MAX_PICKS)
            .map(|_| pick())
            .collect::<Vec<_>>();
        with_regions(json!(picks), true);
        picks.push(pick());
        with_regions(json!(picks), false);
        for bad in [
            Value::Null,
            json!([]),
            json!([first, first]),
            first.clone(),
            json!([first["id"]]),
            json!([[snapshot, document, "region", first["id"], []]]),
            json!([{"ref":"annulus"}]),
        ] {
            with_regions(bad, false);
        }
        for (field, bad) in [
            ("path", json!([Uuid::new_v4()])),
            ("snapshot", json!(Uuid::new_v4())),
            ("document", json!(Uuid::new_v4())),
            ("id", json!(Uuid::nil())),
            ("kind", json!("face")),
            ("kind", json!({"region":null})),
            ("probe_sketch_mm", json!([2, 0])),
        ] {
            let mut other = pick();
            other[field] = bad;
            with_regions(json!([first, other]), false);
        }
        let variant = schema["properties"]["edit"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["properties"]["action"]["const"] == edit["action"])
            .unwrap();
        assert!(!variant["required"]
            .as_array()
            .unwrap()
            .contains(&json!("regions")));
        let field = &variant["properties"]["regions"];
        assert_eq!(field["type"], "array");
        assert_eq!(field["minItems"], 1);
        assert_eq!(field["maxItems"], design_commands::part_edit::MAX_PICKS);
        assert_eq!(field["uniqueItems"], true);
        assert_eq!(field["items"]["properties"]["kind"]["const"], "region");
        assert_eq!(field["items"]["properties"]["path"]["maxItems"], 0);
        assert_eq!(field["items"]["additionalProperties"], false);
    }
}

/// An edit of a sketch with an example of each field it may leave out.
fn optional(edit: Value, fields: &[(&str, Value)]) {
    let sketch = schema::sketch();
    let sample = Sample::new(&sketch, edit);
    for (field, value) in fields {
        assert!(sample.fields.get(field).is_some(), "{field}");
        sample.check_field(field, value.clone(), true);
        sample.check_field(field, Value::Null, false);
    }
}

#[test]
fn deleting_and_resizing_name_geometry_of_one_sketch() {
    let sketch = schema::sketch();
    let delete = Sample::new(
        &sketch,
        json!({"action":"delete","sketch":{"ref":"profile"},"geometry":[{"ref":"edge"}]}),
    );
    delete.targets("geometry", 1, 64);
    let resize = Sample::new(
        &sketch,
        json!({"action":"resize","sketch":{"ref":"profile"},"entity":{"ref":"bore"},"radius_mm":4}),
    );
    resize.positive_number("radius_mm", 1_000_000.);
    let release =
        json!({"action":"release_corner","sketch":{"ref":"profile"},"fillet":{"ref":"f"}});
    Sample::new(&sketch, release);
}

#[test]
fn sketch_patterns_bound_their_copies_and_name_every_field() {
    let sketch = schema::sketch();
    let line = json!({"ref":"rail"});
    let pattern = Sample::new(
        &sketch,
        json!({"action":"pattern","sketch":{"ref":"profile"},"curves":[{"ref":"slot"}],
            "layout":{"kind":"mirror","line":line}}),
    );
    pattern.targets("curves", 1, 64);
    let row = |count: u32, second: Value| json!({"kind":"linear","line":line,"count":count,"spacing_mm":-8,"second":second});
    let second = |count: u32| json!({"line":line,"count":count,"spacing_mm":4});
    for (layout, valid) in [
        (json!({"kind":"offset","distance_mm":-3}), true),
        (json!({"kind":"offset","distance_mm":0}), false),
        (json!({"kind":"offset","distance_mm":1_000_001}), false),
        (json!({"kind":"offset","distance_mm":3,"line":line}), false),
        (
            json!({"kind":"linear","line":line,"count":2,"spacing_mm":8}),
            true,
        ),
        (
            json!({"kind":"linear","line":line,"count":1,"spacing_mm":8}),
            false,
        ),
        (
            json!({"kind":"linear","line":line,"count":2.5,"spacing_mm":8}),
            false,
        ),
        (row(20, second(25)), true),
        (row(20, second(26)), false),
        (row(2, Value::Null), false),
        (row(2, json!([line, 2, 4])), false),
        (
            json!({"kind":"circular","center":line,"count":6,"angle_deg":360}),
            true,
        ),
        (
            json!({"kind":"circular","center":line,"count":6,"angle_deg":-60,"per_copy":true}),
            true,
        ),
        (
            json!({"kind":"circular","center":line,"count":6,"angle_deg":361}),
            false,
        ),
        (
            json!({"kind":"circular","center":line,"count":6,"angle_deg":0}),
            false,
        ),
        (json!({"line":line}), false),
        (json!({"kind":"spiral"}), false),
    ] {
        pattern.check_field("layout", layout, valid);
    }
}

#[test]
fn edits_of_patterns_corners_and_texts_need_a_change() {
    for (edit, field, value) in [
        (
            json!({"action":"edit_pattern","sketch":{"ref":"s"},"pattern":{"ref":"p"}}),
            "layout",
            json!({"kind":"offset","distance_mm":2}),
        ),
        (
            json!({"action":"edit_pattern","sketch":{"ref":"s"},"pattern":{"ref":"p"}}),
            "curves",
            json!([{"ref":"c"}]),
        ),
        (
            json!({"action":"edit_corner","sketch":{"ref":"s"},"fillet":{"ref":"f"}}),
            "shape",
            json!({"kind":"fillet","radius_mm":2}),
        ),
        (
            json!({"action":"edit_text","sketch":{"ref":"s"},"text":{"ref":"t"}}),
            "content",
            json!("Lid"),
        ),
        (
            json!({"action":"edit_text","sketch":{"ref":"s"},"text":{"ref":"t"}}),
            "turned",
            json!(false),
        ),
        (
            json!({"action":"edit_text","sketch":{"ref":"s"},"text":{"ref":"t"}}),
            "font",
            json!("mono"),
        ),
    ] {
        let mut operation =
            json!({"op":"sketch_edit","document":Uuid::new_v4(),"as":"result","edit":edit});
        check_operation(&operation, false);
        operation["edit"][field] = Value::Null;
        check_operation(&operation, false);
        operation["edit"][field] = value;
        check_operation(&operation, true);
    }
}

#[test]
fn corners_take_a_fillet_or_one_of_three_chamfers() {
    let sketch = schema::sketch();
    let corner = Sample::new(
        &sketch,
        json!({"action":"corner","sketch":{"ref":"s"},"corners":[{"ref":"a"}],
            "shape":{"kind":"fillet","radius_mm":3}}),
    );
    corner.targets("corners", 1, 64);
    for (shape, valid) in [
        (json!({"kind":"fillet","radius_mm":0}), false),
        (json!({"kind":"fillet","radius_mm":3,"flip":true}), false),
        (json!({"kind":"chamfer","distance_mm":3}), true),
        (
            json!({"kind":"chamfer_distances","first_mm":3,"second_mm":4}),
            true,
        ),
        (json!({"kind":"chamfer_distances","first_mm":3}), false),
        (
            json!({"kind":"chamfer_angle","distance_mm":3,"angle_deg":30,"flip":true}),
            true,
        ),
        (
            json!({"kind":"chamfer_angle","distance_mm":3,"angle_deg":180}),
            false,
        ),
        (
            json!({"kind":"chamfer_angle","distance_mm":3,"angle_deg":0}),
            false,
        ),
    ] {
        corner.check_field("shape", shape, valid);
    }
}

#[test]
fn a_transform_moves_turns_or_scales() {
    let base = json!({"op":"sketch_edit","document":Uuid::new_v4(),"as":"result",
        "edit":{"action":"transform","sketch":{"ref":"s"},"geometry":[{"ref":"c"}]}});
    let check = |fields: Value, valid: bool| {
        let mut operation = base.clone();
        for (field, value) in fields.as_object().unwrap() {
            operation["edit"][field] = value.clone();
        }
        check_operation(&operation, valid);
    };
    for (fields, valid) in [
        (json!({}), false),
        (json!({"copy":true}), false),
        (json!({"move_mm":[0,0],"angle_deg":0,"scale":1}), false),
        (json!({"move_mm":[0,2]}), true),
        (json!({"move_mm":[0,2,1]}), false),
        (json!({"move_mm":[0,1_000_001]}), false),
        (
            json!({"angle_deg":-45,"about":{"ref":"p"},"copy":true}),
            true,
        ),
        (json!({"angle_deg":361}), false),
        (json!({"scale":2,"about":null}), false),
        (json!({"scale":0}), false),
        (json!({"scale":-1}), false),
        (json!({"scale":1001}), false),
    ] {
        check(fields, valid);
    }
}

#[test]
fn driven_dimensions_name_what_they_measure() {
    let sketch = schema::sketch();
    let driven = Sample::new(
        &sketch,
        json!({"action":"driven_dimension","sketch":{"ref":"s"},
            "measure":{"kind":"radius","entity":{"ref":"bore"}}}),
    );
    let (a, b) = (json!({"ref":"a"}), json!({"ref":"b"}));
    for (measure, valid) in [
        (
            json!({"kind":"distance","a":a,"b":b,"axis":"aligned"}),
            true,
        ),
        (json!({"kind":"distance","a":a,"b":b}), false),
        (
            json!({"kind":"distance","a":a,"b":b,"axis":"aligned","distance_mm":3}),
            false,
        ),
        (
            json!({"kind":"point_line_distance","point":a,"line":b}),
            true,
        ),
        (json!({"kind":"angle","a":a,"b":b,"reversed":false}), true),
        (json!({"kind":"radius","a":a}), false),
    ] {
        driven.check_field("measure", measure, valid);
    }
}

#[test]
fn texts_have_printable_letters_and_named_fonts() {
    let edit = json!({"action":"text","sketch":{"ref":"s"},"curve":{"ref":"line"},"content":"CADara",
        "height_mm":8});
    let sketch = schema::sketch();
    let text = Sample::new(&sketch, edit.clone());
    text.positive_number("height_mm", 1_000_000.);
    for (content, valid) in [
        (json!("\u{e4}\u{2603}"), true),
        (json!("a".repeat(200)), true),
        (json!("a".repeat(201)), false),
        (json!(" "), false),
        (json!("a\nb"), false),
        (json!("a\u{202e}b"), false),
    ] {
        text.check_field("content", content, valid);
    }
    text.check_field("font", json!({"mono":null}), false);
    text.check_field("font", json!("comic"), false);
    optional(
        edit,
        &[
            ("font", json!("stencil")),
            ("align", json!("center")),
            ("stands", json!("under")),
            ("turned", json!(true)),
        ],
    );
}

#[test]
fn a_reference_image_takes_any_of_its_fields() {
    let (document, step) = (Uuid::new_v4(), Uuid::new_v4());
    let check = |more: Value, valid: bool| {
        let mut edit = json!({"action":"edit_reference_image","step":step});
        let more = more.as_object().unwrap().clone();
        edit.as_object_mut().unwrap().extend(more);
        let operation = json!({"op":"part_edit","document":document,"edit":edit});
        check_operation(&operation, valid);
    };
    let points = |second: Value, distance: f64| json!({"first_px":[0,12.5],"second_px":second,"distance_mm":distance});
    let calibrate = points(json!([4000, 3000]), 120.);
    for more in [
        json!({"x_mm":-3}),
        json!({"y_mm":0}),
        json!({"rotation_deg":-360}),
        json!({"width_mm":0.001}),
        json!({"opacity_percent":0}),
        json!({"flipped":false}),
        json!({"plane":{"kind":"origin","plane":"yz"}}),
        json!({"plane":{"kind":"datum","step":{"ref":"back"}}}),
        json!({"calibrate":calibrate}),
        json!({"calibrate":calibrate,"rotation_deg":4,"flipped":true,"replace_expression":true}),
    ] {
        check(more, true);
    }
    for more in [
        json!({}),
        json!({"replace_expression":true}),
        json!({"x_mm":null}),
        json!({"x_mm":2e6}),
        json!({"rotation_deg":361}),
        json!({"width_mm":0}),
        json!({"opacity_percent":100.5}),
        json!({"flipped":1}),
        json!({"plane":"xy"}),
        json!({"calibrate":calibrate,"x_mm":1}),
        json!({"calibrate":calibrate,"y_mm":1}),
        json!({"calibrate":calibrate,"width_mm":1}),
        json!({"calibrate":points(json!([-1, 0]), 120.)}),
        json!({"calibrate":points(json!([1]), 120.)}),
        json!({"calibrate":points(json!([1, 0]), 0.)}),
        json!({"image":"photo.png"}),
        json!({"pixels":[10,10]}),
        json!({"path":"/photo.png"}),
    ] {
        check(more, false);
    }
}

#[test]
fn a_datum_takes_the_inputs_and_the_number_of_its_kind() {
    let (document, snapshot, step) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let pick = |kind: &str| {
        json!({"kind":"pick","pick":{"kind":kind,"id":Uuid::new_v4(),"snapshot":snapshot,
            "document":document,"path":[]}})
    };
    let plane = || json!({"kind":"plane","plane":"xy"});
    let axis = || json!({"kind":"axis","axis":"x"});
    let datum = || json!({"kind":"datum","step":{"ref":"base"}});
    let item = || json!({"kind":"sketch_item","sketch":step,"item":{"ref":"corner"}});
    let check = |kind: &str, inputs: Value, more: Value, new: bool, changed: bool| {
        for (action, valid) in [("datum", new), ("edit_datum", changed)] {
            let mut edit = json!({"action":action,"kind":kind,"inputs":inputs});
            if action == "datum" {
                edit["name"] = json!("Guide");
            } else {
                edit["step"] = json!(step);
            }
            let more = more.as_object().unwrap().clone();
            edit.as_object_mut().unwrap().extend(more);
            check_operation(
                &json!({"op":"part_edit","document":document,"edit":edit}),
                valid,
            );
        }
    };
    let none = || json!({});
    for (kind, inputs, more) in [
        (
            "offset_plane",
            json!([pick("face")]),
            json!({"offset_mm":0}),
        ),
        (
            "angle_plane",
            json!([plane(), pick("edge")]),
            json!({"angle_deg":-360}),
        ),
        ("midway_plane", json!([datum(), plane()]), none()),
        (
            "points_plane",
            json!([pick("vertex"), pick("edge"), item()]),
            json!({"flip":true}),
        ),
        (
            "line_and_point_plane",
            json!([axis(), datum()]),
            json!({"flip":true}),
        ),
        (
            "tangent_plane",
            json!([pick("face")]),
            json!({"angle_deg":0,"flip":true}),
        ),
        (
            "tangent_plane",
            json!([pick("face"), plane()]),
            json!({"angle_deg":90}),
        ),
        ("line_axis", json!([item()]), json!({"flip":true})),
        ("points_axis", json!([datum(), item()]), none()),
        (
            "planes_axis",
            json!([plane(), pick("face")]),
            json!({"flip":true}),
        ),
        ("point", json!([pick("edge")]), none()),
        ("lines_point", json!([axis(), pick("face")]), none()),
        ("line_and_plane_point", json!([axis(), plane()]), none()),
    ] {
        check(kind, inputs, more, true, true);
    }
    // Only a datum that is there has a number to keep.
    check("offset_plane", json!([plane()]), none(), false, true);
    for (kind, inputs, more) in [
        ("offset_plane", json!([axis()]), json!({"offset_mm":1})),
        ("offset_plane", json!([plane()]), json!({"offset_mm":null})),
        (
            "offset_plane",
            json!([plane()]),
            json!({"offset_mm":1_000_001}),
        ),
        (
            "offset_plane",
            json!([plane()]),
            json!({"offset_mm":1,"angle_deg":1}),
        ),
        (
            "offset_plane",
            json!([plane()]),
            json!({"offset_mm":1,"flip":true}),
        ),
        ("offset_plane", json!([]), json!({"offset_mm":1})),
        (
            "angle_plane",
            json!([axis(), plane()]),
            json!({"angle_deg":1}),
        ),
        (
            "angle_plane",
            json!([plane(), axis()]),
            json!({"angle_deg":361}),
        ),
        ("tangent_plane", json!([plane()]), json!({"angle_deg":0})),
        ("point", json!([pick("face")]), none()),
        ("point", json!([pick("body")]), none()),
        ("point", json!([plane()]), none()),
        ("points_axis", json!([item()]), none()),
        ("points_axis", json!([item(), item(), item()]), none()),
        ("circle", json!([item()]), none()),
    ] {
        check(kind, inputs, more, false, false);
    }
    // Picks of one moment only.
    let mut other = pick("vertex");
    other["pick"]["snapshot"] = json!(Uuid::new_v4());
    check(
        "points_axis",
        json!([pick("vertex"), other]),
        none(),
        false,
        false,
    );
}

fn selection(kind: &str, snapshot: Uuid, document: Uuid) -> Value {
    json!({"snapshot":snapshot,"document":document,"id":Uuid::new_v4(),"kind":kind,"path":[]})
}

#[test]
fn a_hole_takes_one_place_shape_and_end_with_picks_of_one_reading() {
    let part = schema::part();
    let (snapshot, document) = (Uuid::new_v4(), Uuid::new_v4());
    let pick = |kind| selection(kind, snapshot, document);
    let hole = Sample::new(
        &part,
        json!({"action":"hole","name":"Bore","place":{"kind":"face","face":pick("face"),
            "at_mm":[1,2,3],"from_edges":[{"edge":pick("edge"),"distance_mm":4}]},
            "shape":{"kind":"round","diameter_mm":5},"end":{"kind":"through"}}),
    );
    for (field, value, valid) in [
        ("place", json!({"kind":"edge","edge":pick("edge")}), true),
        ("place", json!({"kind":"edge","edge":pick("face")}), false),
        ("place", json!({"kind":"face","face":pick("face")}), false),
        (
            "place",
            json!({"kind":"points","sketch":{"ref":"plate"},"points":[{"ref":"a"},{"ref":"b"}]}),
            true,
        ),
        (
            "place",
            json!({"kind":"points","sketch":{"ref":"plate"},"points":[{"ref":"a"},{"ref":"a"}]}),
            false,
        ),
        (
            "place",
            json!({"kind":"points","sketch":{"ref":"plate"},"points":[]}),
            false,
        ),
        (
            "shape",
            json!({"kind":"sized","standard":"metric_screw","size":"M5","fit":"tapped"}),
            true,
        ),
        (
            "shape",
            json!({"kind":"sized","standard":"wood_screw","size":"4 mm","fit":"tapped"}),
            false,
        ),
        (
            "shape",
            json!({"kind":"sized","standard":"hex_nut","size":"M3","fit":null}),
            false,
        ),
        ("head", json!({"kind":"counterbore"}), true),
        ("head", json!({"kind":"countersink","angle_deg":90}), true),
        ("head", json!({"kind":"countersink","depth_mm":1}), false),
        ("head", Value::Null, false),
        (
            "end",
            json!({"kind":"blind","depth_mm":3,"flat":true}),
            true,
        ),
        ("end", json!({"kind":"face","face":pick("face")}), true),
        (
            "end",
            json!({"kind":"face","face":selection("face", Uuid::new_v4(), document)}),
            false,
        ),
        ("end", json!({"kind":"datum","step":{"ref":"plane"}}), true),
    ] {
        hole.check_field(field, value, valid);
    }
}

#[test]
fn a_face_step_takes_faces_with_a_plane_or_an_axis() {
    let part = schema::part();
    let (snapshot, document) = (Uuid::new_v4(), Uuid::new_v4());
    let pick = |kind| selection(kind, snapshot, document);
    let moved = Sample::new(
        &part,
        json!({"action":"move_face","name":"Shift","faces":[pick("face")],
            "movement":{"kind":"along","distance_mm":-3}}),
    );
    for (field, value, valid) in [
        ("connected", json!(true), true),
        ("faces", json!([]), false),
        ("faces", json!([pick("edge")]), false),
        (
            "movement",
            json!({"kind":"along","distance_mm":1,"direction":{"kind":"edge","edge":pick("edge")}}),
            true,
        ),
        (
            "movement",
            json!({"kind":"along","distance_mm":1,"direction":null}),
            false,
        ),
        (
            "movement",
            json!({"kind":"along","distance_mm":1,"direction":{"kind":"edge",
                "edge":selection("edge", Uuid::new_v4(), document)}}),
            false,
        ),
        (
            "movement",
            json!({"kind":"turn","angle_deg":10,"axis":{"kind":"line","sketch":{"ref":"a"},"line":{"ref":"b"}}}),
            true,
        ),
        ("movement", json!({"kind":"turn","angle_deg":10}), false),
        (
            "movement",
            json!({"kind":"turn","angle_deg":10,"axis":{"kind":"origin","axis":"w"}}),
            false,
        ),
    ] {
        moved.check_field(field, value, valid);
    }
    let drafted = Sample::new(
        &part,
        json!({"action":"draft","name":"Taper","faces":[pick("face")],
            "neutral":{"kind":"origin","plane":"xy"},"angle_deg":3}),
    );
    for (value, valid) in [
        (json!({"kind":"face","face":pick("face")}), true),
        (json!({"kind":"face","face":pick("edge")}), false),
        (json!({"kind":"datum","step":{"ref":"plane"}}), true),
        (json!({"kind":"datum"}), false),
        (Value::Null, false),
    ] {
        drafted.check_field("neutral", value, valid);
    }
}

#[test]
fn a_step_with_a_form_of_its_own_takes_that_form() {
    let part = schema::part();
    let (snapshot, document) = (Uuid::new_v4(), Uuid::new_v4());
    let pick = |kind| selection(kind, snapshot, document);
    let origin = json!({"kind":"origin","axis":"z"});
    for (command, fields) in [
        (
            json!({"action":"split","name":"Halves","body_steps":[{"ref":"block"}],
                "by":{"kind":"origin","plane":"yz"}}),
            vec![
                ("by", json!({"kind":"face","face":pick("face")}), true),
                ("by", json!({"kind":"face","face":pick("edge")}), false),
                ("body_steps", json!([]), false),
            ],
        ),
        (
            json!({"action":"rib","name":"Web","sketch":{"ref":"s"},"curve":{"ref":"c"}}),
            vec![
                ("thickness_mm", json!(4), true),
                ("thickness_mm", Value::Null, false),
                ("side", json!("one"), true),
                ("side", json!("left"), false),
            ],
        ),
        (
            json!({"action":"coil","name":"Spring","mode":"new_body","axis":origin,
                "section":{"kind":"circle","diameter_mm":2},"revolutions":5,
                "rise":{"kind":"pitch","pitch_mm":4}}),
            vec![
                ("rise", json!({"kind":"height","height_mm":20}), true),
                ("rise", json!({"kind":"height","pitch_mm":20}), false),
                (
                    "section",
                    json!({"kind":"square","side_mm":2,"coil_diameter_mm":20}),
                    true,
                ),
                (
                    "section",
                    json!({"kind":"sketch","sketch":{"ref":"s"}}),
                    true,
                ),
                ("section", json!({"kind":"sketch"}), false),
                ("axis", json!({"kind":"face","face":pick("face")}), true),
            ],
        ),
        (
            json!({"action":"thread","name":"Turns","faces":[pick("face")]}),
            vec![
                ("form", json!({"kind":"screw","size":"M10"}), true),
                ("form", json!({"kind":"custom","diameter_mm":9}), false),
                ("form", json!({"kind":"jar_lid"}), true),
                ("run", json!({"kind":"distance","length_mm":8}), true),
                ("run", json!({"kind":"distance"}), false),
                ("faces", json!([pick("edge")]), false),
            ],
        ),
        (
            json!({"action":"gear","name":"Wheel","center":{"kind":"origin"},
                "form":{"kind":"outside"},"teeth":20,"module_mm":1,"width_mm":5}),
            vec![
                (
                    "center",
                    json!({"kind":"point","sketch":{"ref":"s"},"point":{"ref":"p"}}),
                    true,
                ),
                ("center", json!({"kind":"edge","edge":pick("edge")}), true),
                ("center", json!({"kind":"edge","edge":pick("face")}), false),
                ("form", json!({"kind":"ring","rim_mm":4}), true),
                ("form", json!({"kind":"rack","rim_mm":4}), false),
                ("teeth", json!(20.5), false),
            ],
        ),
        (
            json!({"action":"lid","name":"Cover","rim":pick("face")}),
            vec![
                ("rim", pick("edge"), true),
                ("rim", pick("body"), false),
                ("snap_mm", json!(0.4), true),
                ("snap_mm", Value::Null, false),
            ],
        ),
    ] {
        let sample = Sample::new(&part, command);
        for (field, value, valid) in fields {
            sample.check_field(field, value, valid);
        }
    }
}

#[test]
fn a_sheet_metal_step_takes_its_edges_and_sizes() {
    let part = schema::part();
    let (snapshot, document) = (Uuid::new_v4(), Uuid::new_v4());
    let pick = |kind| selection(kind, snapshot, document);
    let far = selection("edge", Uuid::new_v4(), document);
    for (command, fields) in [
        (
            json!({"action":"contour_flange","name":"Strip","mode":"new_body",
                "sketch":{"ref":"s"},"curve":{"ref":"c"},"width_mm":20}),
            vec![
                ("side", json!("symmetric"), true),
                ("side", json!("both"), false),
                ("bend_radius_mm", json!(3), true),
                ("mode", json!("cut"), false),
            ],
        ),
        (
            json!({"action":"flange","name":"Wall","edges":[pick("edge")],"length_mm":20}),
            vec![
                ("edges", json!([]), false),
                ("edges", json!([pick("face")]), false),
                ("position", json!("flush"), true),
                ("relief", json!({"kind":"none"}), true),
                (
                    "relief",
                    json!({"kind":"round","width_mm":2,"depth_mm":3}),
                    true,
                ),
                ("relief", json!({"kind":"none","width_mm":2}), false),
                ("start_inset_mm", json!(0), true),
            ],
        ),
        (
            json!({"action":"convert_to_sheet","name":"Sheet","face":pick("face")}),
            vec![
                ("bends", json!([pick("edge")]), true),
                ("bends", json!([pick("face")]), false),
                ("bends", json!([far]), false),
                ("bends", Value::Null, false),
                ("face", pick("edge"), false),
            ],
        ),
    ] {
        let sample = Sample::new(&part, command);
        for (field, value, valid) in fields {
            sample.check_field(field, value, valid);
        }
    }
}

#[test]
fn an_extrude_ends_somewhere_and_a_turn_or_mirror_has_one_axis_or_plane() {
    let (snapshot, document) = (Uuid::new_v4(), Uuid::new_v4());
    let face = selection("face", snapshot, document);
    let region = selection("region", snapshot, document);
    let other = selection("region", Uuid::new_v4(), document);
    let sketch = json!({"ref":"s"});
    let extrude = json!({"action":"extrude","name":"Post","mode":"add","sketch":sketch});
    let revolve =
        json!({"action":"revolve","name":"Collar","mode":"add","sketch":sketch,"angle_deg":90});
    let ring = json!({"action":"circular_pattern","name":"Ring","source":"body","step":sketch,
        "count":4,"angle_deg":360});
    let pair = json!({"action":"mirror","name":"Pair","source":"body","step":sketch});
    let line = json!({"kind":"line","sketch":sketch,"line":{"ref":"l"}});
    let to_face = json!({"kind":"face","face":face});
    for (edit, fields, valid) in [
        (&extrude, json!({"depth_mm":5}), true),
        (&extrude, json!({"end":{"kind":"through"}}), true),
        (&extrude, json!({"end":{"kind":"next","flip":true}}), true),
        (
            &extrude,
            json!({"end":{"kind":"datum","step":{"ref":"top"}}}),
            true,
        ),
        (&extrude, json!({"end":to_face,"regions":[region]}), true),
        (&extrude, json!({"end":to_face,"regions":[other]}), false),
        (&extrude, json!({}), false),
        (
            &extrude,
            json!({"depth_mm":5,"end":{"kind":"through"}}),
            false,
        ),
        // Refused later, with the reason.
        (
            &extrude,
            json!({"end":{"kind":"through"},"symmetric":true}),
            true,
        ),
        (
            &extrude,
            json!({"end":{"kind":"through"},"taper_deg":3}),
            true,
        ),
        (
            &extrude,
            json!({"depth_mm":null,"end":{"kind":"through"}}),
            false,
        ),
        (&revolve, json!({"axis":"x"}), true),
        (&revolve, json!({"around":line}), true),
        (&revolve, json!({"axis":"x","second_angle_deg":30}), true),
        (
            &revolve,
            json!({"axis":"x","second_angle_deg":30,"symmetric":true}),
            false,
        ),
        (&revolve, json!({"axis":"x","around":line}), false),
        (&revolve, json!({}), false),
        (&ring, json!({"around":line}), true),
        (&ring, json!({"axis":"z","around":line}), false),
        (&pair, json!({"across":{"kind":"face","face":face}}), true),
        (
            &pair,
            json!({"across":{"kind":"datum","step":{"ref":"middle"}}}),
            true,
        ),
        (
            &pair,
            json!({"plane":"xy","across":{"kind":"face","face":face}}),
            false,
        ),
        (&pair, json!({}), false),
    ] {
        let mut edit = edit.clone();
        for (field, value) in fields.as_object().unwrap() {
            edit[field] = value.clone();
        }
        check_operation(
            &json!({"op":"part_edit","document":document,"edit":edit}),
            valid,
        );
    }
}

#[test]
fn a_fillet_takes_more_radii_and_a_chamfer_a_second_size() {
    let part = schema::part();
    let (snapshot, document) = (Uuid::new_v4(), Uuid::new_v4());
    let pick = || selection("edge", snapshot, document);
    let first = pick();
    let fillet = Sample::new(
        &part,
        json!({"action":"fillet","name":"Rim","edges":[first],"radius_mm":2}),
    );
    let set = |edges: Value| json!({"edges":edges,"radius_mm":3});
    for (sets, valid) in [
        (json!([]), true),
        (json!([set(json!([pick()]))]), true),
        (json!([set(json!([]))]), false),
        (json!([set(json!([first]))]), false),
        (json!([{"edges":[pick()]}]), false),
        (Value::from(vec![set(json!([pick()])); 9]), false),
    ] {
        fillet.check_field("more_sets", sets, valid);
    }
    let chamfer = Sample::new(
        &part,
        json!({"action":"chamfer","name":"Rim","edges":[first],"distance_mm":2}),
    );
    for (second, valid) in [
        (json!({"kind":"distance","distance_mm":3}), true),
        (json!({"kind":"angle","angle_deg":30}), true),
        (json!({"kind":"angle","distance_mm":3}), false),
        (Value::Null, false),
    ] {
        chamfer.check_field("second", second, valid);
    }
    chamfer.check_field("flip", json!(true), false);
}
