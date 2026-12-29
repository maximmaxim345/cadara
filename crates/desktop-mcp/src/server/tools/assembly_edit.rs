//! Schema of one typed assembly edit, and of a read-only motion query.
use serde_json::{json, Value};
use texts::untranslated;

fn id() -> Value {
    json!({"type":"string","format":"uuid"})
}

fn alias() -> Value {
    json!({"type":"string","pattern":"^[a-zA-Z0-9_]{1,64}$"})
}

fn target() -> Value {
    json!({"oneOf":[id(),{"type":"object","additionalProperties":false,
        "required":["ref"],"properties":{"ref":alias()}}]})
}

fn number() -> Value {
    json!({"type":"number","minimum":-1_000_000,"maximum":1_000_000})
}

fn field() -> Value {
    json!({"enum":["angle_deg","offset_mm","first_across_mm","second_across_mm","tilt_deg","direction_deg"]})
}

fn pair(item: &Value) -> Value {
    json!({"type":"array","minItems":2,"maxItems":2,"uniqueItems":true,"items":item})
}

fn action(name: &str, mut fields: Value, optional: &[&str]) -> Value {
    fields["action"] = json!({"const":name});
    let required = fields
        .as_object()
        .expect("assembly action properties")
        .keys()
        .filter(|key| !optional.contains(&key.as_str()))
        .collect::<Vec<_>>();
    json!({"type":"object","additionalProperties":false,"required":required,"properties":fields})
}

pub(super) fn schema() -> Value {
    let vector = json!({"type":"array","minItems":3,"maxItems":3,"items":number()});
    let axis = json!({"enum":["x","y","z"]});
    let kind = json!({"enum":["rigid","revolute","slider","cylindrical","planar","ball"]});
    let mut moving = action(
        "move",
        json!({"instance":target(),"translation_mm":vector,"rotation_deg":vector}),
        &["translation_mm", "rotation_deg"],
    );
    moving["anyOf"] = json!([{"required":["translation_mm"]},{"required":["rotation_deg"]}]);
    let limit = |name: &str| {
        let mut fields = json!({"joint":target(),"field":{"enum":["angle_deg","offset_mm","first_across_mm","second_across_mm","tilt_deg"]},"bound":{"enum":["min","max"]}});
        if name == "set_limit" {
            fields["value"] = number();
        }
        let mut schema = action(name, fields, &[]);
        schema["if"] = json!({"properties":{"field":{"const":"tilt_deg"}}});
        schema["then"] =
            json!({"properties":{"bound":{"const":"max"},"value":{"minimum":0,"maximum":180}}});
        schema
    };
    let side = json!({"type":"object","additionalProperties":false,"required":["joint","field","per"],
        "properties":{"joint":target(),"field":{"enum":["angle_deg","offset_mm"]},"per":{"type":"number","minimum":0.000_001,"maximum":1_000_000}}});
    let actions = vec![
        action(
            "insert",
            json!({"source_document":target(),"translation_mm":vector,"rotation_deg":vector}),
            &[],
        ),
        moving,
        action(
            "ground",
            json!({"instance":target(),"grounded":{"type":"boolean"}}),
            &[],
        ),
        action("remove_instance", json!({"instance":target()}), &[]),
        action(
            "create_joint",
            json!({"first":target(),"second":target(),"kind":kind,"axis":axis,"flip":{"type":"boolean"}}),
            &[],
        ),
        action(
            "change_joint_kind",
            json!({"joint":target(),"kind":kind}),
            &[],
        ),
        action("set_axis", json!({"joint":target(),"axis":axis}), &[]),
        action("flip_joint", json!({"joint":target()}), &[]),
        limit("set_limit"),
        limit("clear_limit"),
        action(
            "drive_joint",
            json!({"joint":target(),"field":field(),"value":number(),"check_pair":pair(&target())}),
            &["check_pair"],
        ),
        action("remove_joint", json!({"joint":target()}), &[]),
        action(
            "create_link",
            json!({"sides":pair(&side),"reversed":{"type":"boolean"}}),
            &[],
        ),
        action("reverse_link", json!({"link":target()}), &[]),
        action("remove_link", json!({"link":target()}), &[]),
        action("solve_together", json!({"joint":target()}), &[]),
    ];
    json!({"type":"object","additionalProperties":false,"required":["op","document","edit"],
        "description":untranslated("Place whole documents in an Assembly. The first is grounded. Move a free root by absolute XYZ angles then translation. Join two placement origins in order, taking the axis in the second frame. Use field units for value. A pair check concerns only the reached pose."),
        "properties":{"op":{"const":"assembly_edit"},"document":id(),"edit":{"oneOf":actions},"as":alias()}})
}

pub(super) fn sample_schema() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["joint","field","values"],
        "properties":{"joint":id(),"field":field(),"values":{"type":"array","minItems":1,"maxItems":16,"items":number()},
            "check_pair":pair(&id())}})
}
