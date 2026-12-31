//! Frontends can ask for one editor's commands without importing an MCP client.
//!
//! The serde enums define the actual fields, tags and defaults. Shape constraints
//! that can't be inferred from Rust types are added at the fields or variants.
use schemars::{generate::SchemaSettings, JsonSchema, Schema, SchemaGenerator};
use serde_json::{json, Value};

use crate::{assembly_edit, drawing_edit, part_edit, sketch_edit};

fn inline<T: JsonSchema>() -> Value {
    let mut settings = SchemaSettings::draft2020_12();
    settings.inline_subschemas = true;
    let schema = settings.into_generator().subschema_for::<T>();
    let mut value = Value::from(schema);
    concise(&mut value);
    value
}

// The default values of optional Rust fields (in particular null for Option<T>)
// need not be valid inputs. Omit these annotations from the input schema.
fn concise(node: &mut Value) {
    match node {
        Value::Array(values) => values.iter_mut().for_each(concise),
        Value::Object(fields) => {
            fields.remove("default");
            if fields.get("format").is_some_and(|s| s == "double") {
                fields.remove("format");
            }
            fields.values_mut().for_each(concise);
        }
        _ => {}
    }
}

fn operation<T: JsonSchema>(op: &str, reserved: &[String]) -> Value {
    let mut edit = inline::<T>();
    without(&mut edit, reserved);
    json!({"type":"object","additionalProperties":false,"required":["op","document","edit"],
        "properties":{"op":{"const":op},"document":{"type":"string","format":"uuid"},
        "as":{"type":"string","pattern":"^[a-zA-Z0-9_]{1,64}$"},"edit":edit}})
}

/// Leave the named actions out of the schema of an edit.
pub fn without(edit: &mut Value, actions: &[String]) {
    if let Some(variants) = edit["oneOf"].as_array_mut() {
        variants.retain(|variant| {
            let name = variant["properties"]["action"]["const"].as_str();
            name.is_some_and(|name| !actions.iter().any(|action| action == name))
        });
    }
}

/// Share a definition for repeated UUID-or-alias fields in a complete operation schema.
///
/// Call this after selecting the desired actions or relations. A schema
/// with only one target stays inline, which is shorter for a single edit.
pub fn share_targets(schema: &mut Value) {
    let Some(edit) = schema.pointer_mut("/properties/edit") else {
        return;
    };
    let target = inline::<sketch_edit::Target>();
    let mut fields = Vec::new();
    find_targets(edit, &target, &mut fields);
    if fields.len() > 1 {
        for field in fields {
            *field = json!({"$ref":"#/$defs/target"});
        }
        schema["$defs"]["target"] = target;
    }
}

fn find_targets<'a>(node: &'a mut Value, target: &Value, fields: &mut Vec<&'a mut Value>) {
    if node == target {
        fields.push(node);
        return;
    }
    match node {
        Value::Array(values) => values
            .iter_mut()
            .for_each(|v| find_targets(v, target, fields)),
        Value::Object(map) => map
            .values_mut()
            .for_each(|v| find_targets(v, target, fields)),
        _ => {}
    }
}

macro_rules! reserved {
    ($commands:ident) => {
        $commands::Action::ALL
            .iter()
            .filter(|action| !action.exposure().is_open())
            .map(|action| action.name())
            .collect::<Vec<_>>()
    };
}

#[must_use]
pub fn sketch() -> Value {
    operation::<sketch_edit::Edit>("sketch_edit", &reserved!(sketch_edit))
}

#[must_use]
pub fn part() -> Value {
    operation::<part_edit::Edit>("part_edit", &reserved!(part_edit))
}

#[must_use]
pub fn drawing() -> Value {
    operation::<drawing_edit::Edit>("drawing_edit", &reserved!(drawing_edit))
}

#[must_use]
pub fn assembly() -> Value {
    operation::<assembly_edit::Edit>("assembly_edit", &reserved!(assembly_edit))
}

#[must_use]
pub fn sample_motion() -> Value {
    inline::<assembly_edit::Sample>()
}

fn picks(kind: Value, count: (usize, usize), path: (usize, usize)) -> Schema {
    let mut schema = inline::<Vec<crate::Selection>>();
    schema["minItems"] = json!(count.0);
    schema["maxItems"] = json!(count.1);
    schema["uniqueItems"] = json!(true);
    let properties = &mut schema["items"]["properties"];
    properties["kind"] = kind;
    properties["path"]["minItems"] = json!(path.0);
    properties["path"]["maxItems"] = json!(path.1);
    Schema::try_from(schema).expect("a selection list is a schema object")
}

pub(super) fn regions(_: &mut SchemaGenerator) -> Schema {
    picks(json!({"const":"region"}), (1, part_edit::MAX_PICKS), (0, 0))
}
pub(super) fn edges(_: &mut SchemaGenerator) -> Schema {
    picks(json!({"const":"edge"}), (1, part_edit::MAX_PICKS), (0, 0))
}
pub(super) fn faces(_: &mut SchemaGenerator) -> Schema {
    picks(json!({"const":"face"}), (1, part_edit::MAX_PICKS), (0, 0))
}
pub(super) fn joint_picks(_: &mut SchemaGenerator) -> Schema {
    picks(json!({"enum":["face","edge"]}), (0, 2), (1, 1))
}
pub(super) fn snap(_: &mut SchemaGenerator) -> Schema {
    picks(json!({"enum":["face","edge"]}), (0, 1), (1, 1))
}
pub(super) fn drawing_items(_: &mut SchemaGenerator) -> Schema {
    picks(json!({"const":"drawing_item"}), (1, 2), (0, 64))
}

pub(super) fn coordinates(schema: &mut Schema) {
    schema.insert(
        "items".into(),
        json!({"type":"number","minimum":-1_000_000,"maximum":1_000_000}),
    );
}
pub(super) fn centers(schema: &mut Schema) {
    schema.insert(
        "items".into(),
        json!({"type":"array","minItems":2,"maxItems":2,
        "items":{"type":"number","minimum":-1_000_000,"maximum":1_000_000}}),
    );
}
pub(super) fn page_point(schema: &mut Schema) {
    schema.insert(
        "items".into(),
        json!({"type":"number","minimum":0,"maximum":5000}),
    );
}
pub(super) fn ratio(schema: &mut Schema) {
    schema.insert(
        "items".into(),
        json!({"type":"integer","minimum":1,"maximum":1000}),
    );
}
pub(super) fn note(schema: &mut Schema) {
    schema.insert("pattern".into(), json!(r"^[^\n]*(\n[^\n]*){0,7}$"));
}
pub(super) fn pair(schema: &mut Schema) {
    schema.insert("uniqueItems".into(), json!(true));
}
pub(super) fn taper(schema: &mut Schema) {
    schema.insert("exclusiveMinimum".into(), json!(-90));
    schema.insert("exclusiveMaximum".into(), json!(90));
}
pub(super) fn linked_field(_: &mut SchemaGenerator) -> Schema {
    schemars::json_schema!({"enum":["angle_deg","offset_mm"]})
}
pub(super) fn limit_field(_: &mut SchemaGenerator) -> Schema {
    schemars::json_schema!({"enum":["angle_deg","offset_mm","first_across_mm","second_across_mm","tilt_deg"]})
}
pub(super) fn signed_angle(schema: &mut Schema) {
    schema.insert(
        "anyOf".into(),
        json!([{"maximum":-0.001},{"minimum":0.001}]),
    );
}

pub(super) fn angle(schema: &mut Schema) {
    schema.insert("if".into(), json!({"properties":{"unit":{"const":"deg"}}}));
    schema.insert(
        "then".into(),
        json!({"properties":{"value":{"maximum":180}}}),
    );
}

pub(super) fn drive(schema: &mut Schema) {
    tilt(schema, &json!({"value":{"minimum":0,"maximum":180}}));
}

pub(super) fn samples(schema: &mut Schema) {
    tilt(
        schema,
        &json!({"values":{"items":{"minimum":0,"maximum":180}}}),
    );
}

pub(super) fn limit(schema: &mut Schema) {
    tilt(
        schema,
        &json!({"bound":{"const":"max"},"value":{"minimum":0,"maximum":180}}),
    );
}

fn tilt(schema: &mut Schema, properties: &Value) {
    schema.insert(
        "if".into(),
        json!({"properties":{"field":{"const":"tilt_deg"}}}),
    );
    schema.insert("then".into(), json!({"properties":properties}));
}
pub(super) fn movement(schema: &mut Schema) {
    schema.insert(
        "anyOf".into(),
        json!([{"required":["translation_mm"]},{"required":["rotation_deg"]}]),
    );
}
pub(super) fn dimension(schema: &mut Schema) {
    schema.insert(
        "not".into(),
        json!({"required":["kind"],"properties":{"picks":{"type":"object"}}}),
    );
}
