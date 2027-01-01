//! Names the field of a refused call that does not fit its schema. The window decides alone, and
//! says no more than that the call is invalid. This reads nothing but the call and the schemas
//! every client can ask for.

use design_commands::{hidden, quoted};
use desktop_mcp::policy::{
    render::{DEFAULT_HEIGHT_PX, DEFAULT_WIDTH_PX, MAX_PIXELS},
    Operation,
};
use rmcp::model::Tool;
use serde_json::Value;
use texts::untranslated;
use uuid::Uuid;

/// The longest value of the call a sentence repeats.
const SHOWN: usize = 60;
/// The limit of the names whose bytes count.
const LONG: u64 = 1024;
/// How many choices a sentence lists.
const LISTED: usize = 24;
/// The pattern of the names a batch gives its outputs.
const NAMES: &str = "^[a-zA-Z0-9_]{1,64}$";

/// What is wrong with the arguments of a call to `tool`, `None` when they fit its schema.
pub fn name(tool: &Tool, arguments: &Value) -> Option<String> {
    let schema = Value::Object(tool.input_schema.as_ref().clone());
    let operations = arguments["operations"].as_array();
    // The tool lists each action with its fields only, so an operation is
    // checked against the schema of its own action first.
    let edits = operations.into_iter().flatten().enumerate();
    let mut edits = edits.filter_map(|(i, op)| operation(&format!("operations[{i}]"), op));
    edits
        .next()
        .or_else(|| fault("", &schema, arguments))
        .or_else(|| pixels(tool, arguments))
}

/// A picture whose sides fit one by one and not together.
fn pixels(tool: &Tool, arguments: &Value) -> Option<String> {
    if !matches!(tool.name.as_ref(), "render" | "render_sheet") {
        return None;
    }
    let side =
        |name: &str, default: u32| arguments[name].as_u64().unwrap_or_else(|| default.into());
    let count = side("width_px", DEFAULT_WIDTH_PX) * side("height_px", DEFAULT_HEIGHT_PX);
    (count > MAX_PIXELS.into()).then(|| {
        let (have, most) = (
            untranslated("width_px times height_px is"),
            untranslated("and may be at most"),
        );
        format!("{have} {count} {most} {MAX_PIXELS}.")
    })
}

fn operation(at: &str, op: &Value) -> Option<String> {
    let guide = match op["op"].as_str() {
        Some("sketch_edit") => "sketch",
        Some("part_edit") => "part",
        Some("assembly_edit") => "assembly",
        Some("drawing_edit") => "drawing",
        _ => return None,
    };
    let schema = super::tools::operation_schema(guide)?;
    if let Some(found) = fault(at, &schema, op) {
        return Some(found);
    }
    let action = op["edit"]["action"].as_str().unwrap_or_default();
    match serde_json::from_value::<Operation>(op.clone()) {
        Ok(op) if op.valid() => None,
        _ => Some([at, ".edit: ", together(action)].concat()),
    }
}

/// The rules between fields that a schema does not say.
fn together(action: &str) -> &'static str {
    match action {
        "extrude" => untranslated("Give either depth_mm or end. symmetric and taper_deg go with depth_mm only, and a symmetric depth is above 0 without a taper."),
        "revolve" => untranslated("Give either axis or around. symmetric and second_angle_deg exclude each other, and both sides together turn 360 degrees at most."),
        "circular_pattern" => untranslated("Give either axis or around."),
        "linear_pattern" => untranslated("All copies together may reach 1000000 mm at most."),
        "mirror" => untranslated("Give either plane or across."),
        "edit_reference_image" => untranslated("Give at least one field to change. calibrate says position and size, so x_mm, y_mm and width_mm go without it."),
        "move" => untranslated("Shift or turn by more than 0, and name each body once."),
        "combine" => untranslated("Name each body once, and the target not among the tools."),
        "create" | "plane" => untranslated("Give either plane or datum."),
        _ => untranslated("Every field fits on its own, but not together. An ID may not repeat in a list, all picks come from the same snapshot, fields that replace each other may not both be given, and no name is blank."),
    }
}

/// The first place where `value`, at `at` in the call, does not fit `schema`.
fn fault(at: &str, schema: &Value, value: &Value) -> Option<String> {
    let whole = if at.is_empty() {
        untranslated("The call")
    } else {
        at
    };
    let say = |what: &str| Some(format!("{whole} {what}"));
    if let Some(choices) = schema.get("oneOf").or_else(|| schema.get("anyOf")) {
        let choices = choices.as_array()?;
        // `anyOf` also says which fields go together, beside the fields.
        if schema.get("properties").is_none() {
            return choice(at, choices, value);
        }
        if !choices.iter().any(|c| fault(at, c, value).is_none()) {
            let fields = choices.iter().flat_map(|c| strings(&c["required"]));
            let fields = fields.collect::<Vec<_>>().join(", ");
            return say(&format!("{} {fields}.", untranslated("needs one of")));
        }
    }
    if let Some(expected) = schema.get("const") {
        if value != expected {
            return say(&format!("{} {expected}.", untranslated("has to be")));
        }
    }
    if let Some(known) = schema["enum"].as_array() {
        if !known.contains(value) {
            let listed: Vec<String> = known.iter().take(LISTED).map(Value::to_string).collect();
            return say(&format!(
                "{} {}.",
                untranslated("has to be one of"),
                listed.join(", ")
            ));
        }
    }
    if schema["not"].get("const") == Some(value) {
        return say(&format!("{} {}.", untranslated("may not be"), short(value)));
    }
    if schema["type"] == "integer" && value.is_number() && !of_type(&schema["type"], value) {
        return say(untranslated(
            "has to be a whole number, written without a decimal point.",
        ));
    }
    if !of_type(&schema["type"], value) {
        let wanted = &schema["type"];
        let wanted = wanted
            .as_str()
            .map_or_else(|| wanted.to_string(), str::to_owned);
        return say(&format!("{} {wanted}.", untranslated("has to be of type")));
    }
    match value {
        Value::Number(_) => number(schema, value).and_then(|what| say(&what)),
        Value::String(text) => string(at, schema, text).and_then(|what| say(&what)),
        Value::Array(items) => size(schema, "minItems", "maxItems", items.len())
            .and_then(|what| say(&format!("{what} {}", untranslated("entries."))))
            .or_else(|| {
                let entry = |(i, item)| fault(&format!("{at}[{i}]"), &schema["items"], item);
                items.iter().enumerate().find_map(entry)
            }),
        Value::Object(fields) => {
            let field = |name: &str| {
                if at.is_empty() {
                    name.to_owned()
                } else {
                    format!("{at}.{name}")
                }
            };
            let missing = strings(&schema["required"]).find(|name| !fields.contains_key(*name));
            if let Some(name) = missing {
                return Some(format!("{} {}", field(name), untranslated("is missing.")));
            }
            let known = schema["properties"].as_object();
            fields.iter().find_map(
                |(name, value)| match known.and_then(|known| known.get(name)) {
                    Some(schema) => fault(&field(name), schema, value),
                    None if schema["additionalProperties"] == false => {
                        let names = known.into_iter().flatten().map(|(name, _)| name.as_str());
                        let names: Vec<&str> = names.take(LISTED).collect();
                        Some(format!(
                            "{} {} {}.",
                            quoted(&field(name)),
                            untranslated("is no field here. The fields are"),
                            names.join(", "),
                        ))
                    }
                    None => None,
                },
            )
        }
        Value::Null | Value::Bool(_) => None,
    }
}

/// The fault of `value` in the form of `choices` its fixed fields name, like an action.
fn choice(at: &str, choices: &[Value], value: &Value) -> Option<String> {
    if choices.iter().any(|c| fault(at, c, value).is_none()) {
        return None;
    }
    // A number of either sign that is not nothing.
    if let ([below, above], true) = (choices, value.is_number()) {
        if below.get("maximum").is_some() {
            if let Some(least) = above.get("minimum") {
                return Some(format!(
                    "{at} {} {least} {}",
                    untranslated("has to be at least"),
                    untranslated("above or below 0. Leave an optional field out for none."),
                ));
            }
        }
    }
    let fixed = |choice: &Value| {
        let fields = choice["properties"].as_object();
        let mut named = fields
            .into_iter()
            .flatten()
            .filter_map(|(name, field)| Some((name.clone(), field.get("const")?.clone())));
        named.next()
    };
    let named = |choice: &&Value| fixed(choice).is_some_and(|(name, is)| value[&name] == is);
    if let Some(form) = choices.iter().find(named) {
        return fault(at, form, value);
    }
    let tags: Vec<(String, Value)> = choices.iter().filter_map(fixed).collect();
    let tag = tags
        .first()
        .filter(|_| tags.len() == choices.len() && value.is_object());
    let Some((name, _)) = tag else {
        let form = choices.iter().find(|c| of_type(&c["type"], value));
        return form.map_or_else(
            || {
                Some(format!(
                    "{at} {}",
                    untranslated("does not have one of the forms its schema lists.")
                ))
            },
            |form| fault(at, form, value),
        );
    };
    let known: Vec<String> = tags
        .iter()
        .take(LISTED)
        .map(|(_, is)| is.to_string())
        .collect();
    let place = if at.is_empty() {
        name.clone()
    } else {
        format!("{at}.{name}")
    };
    Some(format!(
        "{place} {} {}.",
        untranslated("has to be one of"),
        known.join(", ")
    ))
}

/// The keyword of a limit, whether a value keeps it, and the words of a refusal.
type Limit = (&'static str, fn(f64, f64) -> bool, &'static str);

fn number(schema: &Value, value: &Value) -> Option<String> {
    let value = value.as_f64()?;
    let rules: [Limit; 4] = [
        (
            "minimum",
            |v, limit| v >= limit,
            untranslated("has to be at least"),
        ),
        (
            "maximum",
            |v, limit| v <= limit,
            untranslated("has to be at most"),
        ),
        (
            "exclusiveMinimum",
            |v, limit| v > limit,
            untranslated("has to be more than"),
        ),
        (
            "exclusiveMaximum",
            |v, limit| v < limit,
            untranslated("has to be less than"),
        ),
    ];
    rules.into_iter().find_map(|(rule, holds, says)| {
        let limit = schema.get(rule)?;
        (!holds(value, limit.as_f64()?)).then(|| format!("{says} {limit}."))
    })
}

fn string(at: &str, schema: &Value, text: &str) -> Option<String> {
    if schema["format"] == "uuid" {
        return match text.parse::<Uuid>() {
            // The original main branch has the nil UUID.
            Ok(id) if !id.is_nil() || at == "branch" => None,
            Ok(_) => Some(untranslated("may not be all zeros.").to_owned()),
            Err(_) => {
                Some(untranslated("has to be a UUID, as an earlier answer gave it.").to_owned())
            }
        };
    }
    let letters = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if schema["pattern"] == NAMES && !(text.chars().all(letters) && (1..=64).contains(&text.len()))
    {
        return Some(untranslated("takes 1 to 64 letters, digits and underscores.").to_owned());
    }
    if let Some(what) = size(schema, "minLength", "maxLength", text.chars().count()) {
        return Some(format!("{what} {}", untranslated("characters.")));
    }
    // A long name of an item is counted in bytes, a comment in characters.
    let most = schema["maxLength"].as_u64().filter(|most| *most == LONG);
    if at.starts_with("operations[") && most.is_some_and(|most| text.len() as u64 > most) {
        return Some(format!(
            "{} {LONG} {} {}.",
            untranslated("takes at most"),
            untranslated("bytes of UTF-8, where most letters beyond English take 2 to 4. This has"),
            text.len()
        ));
    }
    // A schema does not say these. Only a note and a comment have lines.
    let lines = at.ends_with("text");
    if text
        .chars()
        .any(|c| hidden(c) && !(lines && matches!(c, '\n' | '\t')))
    {
        let refused = if lines {
            untranslated("may not have a character that does not show.")
        } else {
            untranslated("may not have a line break or a character that does not show.")
        };
        return Some(refused.to_owned());
    }
    let blank = schema["minLength"].as_u64().is_some_and(|least| least > 0);
    (blank && text.trim().is_empty()).then(|| untranslated("may not be blank.").to_owned())
}

/// What is wrong with `count` entries or characters.
fn size(schema: &Value, least: &str, most: &str, count: usize) -> Option<String> {
    let limit = |rule: &str| schema[rule].as_u64().and_then(|n| usize::try_from(n).ok());
    if let Some(least) = limit(least).filter(|least| count < *least) {
        return Some(format!("{} {least}", untranslated("needs at least")));
    }
    let most = limit(most).filter(|most| count > *most)?;
    Some(format!("{} {most}", untranslated("takes at most")))
}

fn of_type(wanted: &Value, value: &Value) -> bool {
    let is = |name: &str| match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "number" => value.is_number(),
        // 1.0 is none for the window.
        "integer" => value.is_i64() || value.is_u64(),
        _ => true,
    };
    match wanted {
        Value::String(name) => is(name),
        Value::Array(names) => names.iter().filter_map(Value::as_str).any(is),
        _ => true,
    }
}

fn strings(list: &Value) -> impl Iterator<Item = &str> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn short(value: &Value) -> String {
    if let Value::String(text) = value {
        return quoted(text);
    }
    let text = value.to_string();
    let mut chars = text.chars();
    let mut start: String = chars.by_ref().take(SHOWN).collect();
    if chars.next().is_some() {
        start.push('\u{2026}');
    }
    start
}
