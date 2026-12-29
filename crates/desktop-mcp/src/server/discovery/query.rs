//! Validate the shape of a capabilities request before looking up a public name.

use serde_json::Value;

#[derive(Debug, PartialEq, Eq)]
pub enum Query {
    Overview,
    Group { group: String, offset: usize },
    Tool(String),
    Guide(String),
}

pub fn parse(arguments: Value) -> Option<Query> {
    let Value::Object(mut fields) = arguments else {
        return None;
    };
    if fields.is_empty() {
        return Some(Query::Overview);
    }

    let offset = fields.remove("offset");
    if fields.len() != 1 {
        return None;
    }
    let (field, Value::String(name)) = fields.into_iter().next()? else {
        return None;
    };
    let mut bytes = name.bytes();
    if name.len() > 64
        || !bytes.next()?.is_ascii_lowercase()
        || !bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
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
