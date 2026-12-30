//! Validate the shape of a capabilities request before looking up a public name.

use serde_json::Value;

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
