//! Validate the shape of a capabilities request before looking up a public name.

use serde_json::{json, Value};

pub(super) const SKETCH: &str = "sketch";
pub(super) const CONSTRAIN: &str = "constrain";

#[derive(Debug, PartialEq, Eq)]
pub enum Query {
    Overview,
    Group { group: String, offset: usize },
    Tool(String),
    Guide(String),
    Action { guide: String, action: String },
    Relation(String),
}

/// What a request may hold. Without relations there is no `constrain` to ask
/// about.
pub fn input(groups: &[&str], relations: Option<&[Value]>) -> Value {
    let mut input = json!({
        "type":"object", "additionalProperties": false,
        "properties":{
            "group":{"type":"string","enum":groups},
            "offset":{"type":"integer","minimum":0,"maximum":1_000_000},
            "guide":{"type":"string","enum":groups},
            "action":{"type":"string","pattern":"^[a-z][a-z0-9_]*$","maxLength":64},
            "tool":{"type":"string","pattern":"^[a-z][a-z0-9_]*$","maxLength":64}
        }
    });
    let mut choices = vec![
        json!({"maxProperties":0}),
        json!({"required":["group"],"propertyNames":{"enum":["group","offset"]}}),
        json!({"required":["guide"],"maxProperties":1}),
        json!({"required":["guide","action"],"maxProperties":2}),
        json!({"required":["tool"],"maxProperties":1}),
    ];
    if let Some(kinds) = relations {
        input["properties"]["relation"] = json!({"type":"string","enum":kinds});
        choices.push(
            json!({"required":["guide","action","relation"],"maxProperties":3,
            "properties":{"guide":{"const":SKETCH},"action":{"const":CONSTRAIN}}}),
        );
    }
    input["oneOf"] = json!(choices);
    input
}

fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 64
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub fn parse(arguments: Value) -> Option<Query> {
    let Value::Object(mut fields) = arguments else {
        return None;
    };
    if fields.is_empty() {
        return Some(Query::Overview);
    }

    if let Some(action) = fields.remove("action") {
        let action = action.as_str()?;
        let guide = fields.remove("guide")?;
        let guide = guide.as_str()?;
        if let Some(relation) = fields.remove("relation") {
            let relation = relation.as_str()?;
            return (fields.is_empty()
                && guide == SKETCH
                && action == CONSTRAIN
                && identifier(relation))
            .then(|| Query::Relation(relation.to_owned()));
        }
        return (fields.is_empty() && identifier(action) && identifier(guide)).then(|| {
            Query::Action {
                guide: guide.to_owned(),
                action: action.to_owned(),
            }
        });
    }
    let offset = fields.remove("offset");
    if fields.len() != 1 {
        return None;
    }
    let (field, Value::String(name)) = fields.into_iter().next()? else {
        return None;
    };
    if !identifier(&name) {
        return None;
    }

    match (field.as_str(), offset) {
        ("group", offset) => {
            let offset = match offset {
                None => 0,
                Some(value) => usize::try_from(value.as_u64()?).ok()?,
            };
            (offset <= 1_000_000).then_some(Query::Group {
                group: name,
                offset,
            })
        }
        ("tool", None) => Some(Query::Tool(name)),
        ("guide", None) => Some(Query::Guide(name)),
        _ => None,
    }
}
