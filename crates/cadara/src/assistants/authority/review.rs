//! What the answer to a batch says of the request, so it shows by itself what the batch does and
//! what it posts, also to someone who never saw the request.

use super::Tool;
use serde_json::{json, Map, Value};

/// The most bytes of edits a preview repeats. Beyond them it names the actions alone.
const MAX_VALUES: usize = 64 * 1024;

/// Adds `sent`, the operations of `tool` as the client sent them, to the row of each in `result`,
/// and the replies in full. A trial repeats the values for whoever decides on it, a saved batch
/// names what it did and where.
pub(super) fn describe(result: &mut Value, sent: &[Value], tool: &Tool) {
    let Value::Object(result) = result else {
        return;
    };
    let whole = !tool.writes() && {
        let bytes: usize = sent.iter().map(|op| op.to_string().len()).sum();
        bytes <= MAX_VALUES
    };
    let rows = result.get_mut("operations").and_then(Value::as_array_mut);
    for (row, op) in rows.into_iter().flatten().zip(sent) {
        if let Value::Object(row) = row {
            let request = if whole { op.clone() } else { named(op) };
            row.insert("request".to_owned(), request);
        }
    }
    if !tool.writes() && !whole {
        result.insert("values_left_out".to_owned(), json!(true));
    }
    if !tool.replies().is_empty() {
        let texts = tool.replies().iter();
        let texts = texts.map(|r| json!({"document":r.document,"thread":r.thread,"text":r.text}));
        result.insert("reply_texts".to_owned(), texts.collect());
    }
}

/// The command of `op` and the data it edits.
fn named(op: &Value) -> Value {
    let mut request = Map::new();
    for key in ["op", "document", "inline_part"] {
        if let Some(value) = op.get(key) {
            request.insert(key.to_owned(), value.clone());
        }
    }
    if let Some(action) = op.pointer("/edit/action") {
        request.insert("edit".to_owned(), json!({"action":action}));
    }
    Value::Object(request)
}
