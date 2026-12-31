//! Frontends can ask for one editor's commands without importing an MCP client.
//!
//! The serde enums define the actual fields, tags and defaults. Shape constraints
//! that can't be inferred from Rust types are added at the fields or variants.
use schemars::{generate::SchemaSettings, JsonSchema, Schema, SchemaGenerator};
use serde_json::{json, Value};
use texts::untranslated;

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
            // One value has one type.
            if fields.get("const").is_some_and(Value::is_string) {
                fields.remove("type");
            }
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

/// A Part is a document or modeled in an Assembly.
fn of_a_part(mut operation: Value) -> Value {
    let mut part = inline::<sketch_edit::Target>();
    part["description"] = json!(untranslated(
        "A part modeled in this Assembly, from inspect assembly, or the name an earlier operation of this batch gave it."
    ));
    operation["properties"]["inline_part"] = part;
    operation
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

/// Share a definition for the repeated parts of a complete operation schema.
///
/// These are UUID-or-alias fields, picks and lists of them, axes, the inputs of a step a number
/// goes to, what a sketch pattern or corner takes when it is made and edited, and the numbers of
/// sketch shapes.
///
/// Call this after selecting the desired actions or relations. A part that
/// stands there only once stays inline, which is shorter for a single edit,
/// and so do the width and height of one.
pub fn share_targets(schema: &mut Value) {
    let Some(edit) = schema.pointer_mut("/properties/edit") else {
        return;
    };
    let shapes = |kind: &str| {
        let kind = json!({"const":kind});
        Value::from(picks(kind, (1, part_edit::MAX_PICKS), (0, 0)))
    };
    let one = |kind: &str| Value::from(pick(json!({"const":kind})));
    let target = inline::<sketch_edit::Target>();
    let picks = json!({"type":"array","items":&target,"minItems":1,
        "maxItems":sketch_edit::MAX_PICKS,"uniqueItems":true});
    let xy = json!({"type":"array","minItems":2,"maxItems":2,
        "items":{"type":"number","minimum":-1_000_000,"maximum":1_000_000}});
    let mut shared = serde_json::Map::new();
    // The larger parts go first, as they hold targets themselves.
    for (name, part, least) in [
        ("layout", inline::<sketch_edit::Layout>(), 2),
        ("corner", inline::<sketch_edit::Corner>(), 2),
        ("axis", inline::<part_edit::AxisPick>(), 2),
        ("field", inline::<part_edit::Field>(), 2),
        ("faces", shapes("face"), 2),
        ("edges", shapes("edge"), 2),
        ("face", one("face"), 2),
        ("edge", one("edge"), 2),
        ("picks", picks, 2),
        ("target", target, 2),
        ("coordinate", inline::<sketch_edit::Coordinate>(), 3),
        ("length", inline::<sketch_edit::Length>(), 3),
        ("xy", xy, 3),
    ] {
        let mut fields = Vec::new();
        find_repeated(edit, &part, &mut fields);
        for larger in shared.values_mut() {
            find_repeated(larger, &part, &mut fields);
        }
        if fields.len() >= least {
            for field in fields {
                *field = json!({ "$ref": format!("#/$defs/{name}") });
            }
            shared.insert(name.into(), part);
        }
    }
    if !shared.is_empty() {
        schema["$defs"] = shared.into();
    }
}

fn find_repeated<'a>(node: &'a mut Value, part: &Value, fields: &mut Vec<&'a mut Value>) {
    if node == part {
        fields.push(node);
        return;
    }
    match node {
        Value::Array(values) => values
            .iter_mut()
            .for_each(|v| find_repeated(v, part, fields)),
        Value::Object(map) => map
            .values_mut()
            .for_each(|v| find_repeated(v, part, fields)),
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
    of_a_part(operation::<sketch_edit::Edit>(
        "sketch_edit",
        &reserved!(sketch_edit),
    ))
}

#[must_use]
pub fn part() -> Value {
    of_a_part(operation::<part_edit::Edit>(
        "part_edit",
        &reserved!(part_edit),
    ))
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
pub fn geometry_filter() -> Value {
    inline::<crate::GeometryFilter>()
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
pub(super) fn edges_and_faces(_: &mut SchemaGenerator) -> Schema {
    let kinds = json!({"enum":["edge","face"]});
    picks(kinds, (1, part_edit::MAX_PICKS), (0, 0))
}
fn pick(kind: Value) -> Schema {
    let mut one = Value::from(picks(kind, (1, 1), (0, 0)));
    Schema::try_from(one["items"].take()).expect("a selection is a schema object")
}
pub(super) fn face(_: &mut SchemaGenerator) -> Schema {
    pick(json!({"const":"face"}))
}
pub(super) fn datum_pick(_: &mut SchemaGenerator) -> Schema {
    pick(json!({"enum":["face","edge","vertex"]}))
}
pub(super) fn edge(_: &mut SchemaGenerator) -> Schema {
    pick(json!({"const":"edge"}))
}
pub(super) fn shape(_: &mut SchemaGenerator) -> Schema {
    pick(json!({"enum":["face","edge"]}))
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
pub(super) fn turns(schema: &mut Schema) {
    schema.insert(
        "items".into(),
        json!({"type":"number","minimum":-360,"maximum":360}),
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
pub(super) fn cut_line(schema: &mut Schema) {
    schema.insert(
        "items".into(),
        json!({"type":"array","minItems":2,"maxItems":2,
        "items":{"type":"number","minimum":-100_000,"maximum":100_000}}),
    );
}
pub(super) fn ratio(schema: &mut Schema) {
    schema.insert(
        "items".into(),
        json!({"type":"integer","minimum":1,"maximum":1000}),
    );
}
pub(super) fn not_empty(schema: &mut Schema) {
    schema.insert("minProperties".into(), json!(1));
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
/// A length or an angle of either sign, but not nothing.
pub(super) fn nonzero(schema: &mut Schema) {
    signed_angle(schema);
}
fn any_of(schema: &mut Schema, fields: &[&str]) {
    let one: Vec<Value> = fields
        .iter()
        .map(|field| json!({"required":[field]}))
        .collect();
    schema.insert("anyOf".into(), json!(one));
}
pub(super) fn pattern_change(schema: &mut Schema) {
    any_of(schema, &["curves", "layout"]);
}
pub(super) fn corner_change(schema: &mut Schema) {
    any_of(schema, &["corners", "shape"]);
}
pub(super) fn transform_change(schema: &mut Schema) {
    any_of(schema, &["move_mm", "angle_deg", "scale"]);
}
pub(super) fn text_change(schema: &mut Schema) {
    let fields = ["content", "height_mm", "font", "align", "stands", "turned"];
    any_of(schema, &fields);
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
pub(super) fn flat_pattern(schema: &mut Schema) {
    schema.insert(
        "anyOf".into(),
        json!([{"required":["k_factor"]},{"required":["base"]}]),
    );
}
pub(super) fn material_change(schema: &mut Schema) {
    let fields = ["name", "color", "metalness", "roughness", "density_kg_m3"];
    any_of(schema, &fields);
}
pub(super) fn image_change(schema: &mut Schema) {
    let numbers = ["x_mm", "y_mm", "width_mm"];
    let fields = [
        "rotation_deg",
        "opacity_percent",
        "flipped",
        "plane",
        "calibrate",
    ];
    any_of(schema, &[&numbers[..], &fields].concat());
    // The two points of a calibration say these.
    let one = numbers.map(|field| json!({"required":[field]}));
    let other = json!({"required":["calibrate"],"anyOf":one});
    schema.insert("not".into(), other);
}
pub(super) fn linked_side(schema: &mut Schema) {
    schema.insert(
        "anyOf".into(),
        json!([{"required":["field"]},{"required":["per"]}]),
    );
}
pub(super) fn pattern(schema: &mut Schema) {
    let fields = ["items", "axis", "count", "spacing_mm", "angle_deg"];
    let any = fields.map(|field| json!({"required":[field]}));
    schema.insert("anyOf".into(), json!(any));
}
pub(super) fn dimension(schema: &mut Schema) {
    schema.insert(
        "not".into(),
        json!({"required":["kind"],"properties":{"picks":{"type":"object"}}}),
    );
}
