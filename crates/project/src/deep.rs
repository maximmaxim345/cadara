//! JSON of names that nest deeply. The name of a face holds the names of the faces it was made
//! from, so a part whose steps are each built on the last one's faces nests one level deeper with
//! every step.
//!
//! A saved file holds such names as nested JSON, whatever their depth. Reading JSON nested that
//! deep takes more stack than a browser has, so between the file and the app they are *folded*:
//! the outermost `parents` of a name that nests more than [`PLAIN`] levels becomes a text of the
//! JSON it stands for ([`mark`]). Whoever serializes such names folds them, and nothing here
//! recurses into them.

use serde::Serialize;
use serde_json::Value;
use std::borrow::Cow;
use std::ops::Range;

/// How often names may nest in a change made here or received from another peer. A step adds one to
/// three levels, and a part built on its own faces that often takes hours to build.
pub const MAX_NESTED: usize = 1000;

/// How often they may nest in what is read, with room for the names a build makes from others.
pub const MAX_READ: usize = MAX_NESTED + 200;

/// How often they nest before they are folded. Files nested up to it read as they are.
pub const PLAIN: usize = 24;

/// What a folded text starts with.
const MARK: &str = "\u{1}names";

/// How many containers of any kind may lie around the names, or in a name. The JSON reader takes
/// up to 128.
const AROUND: usize = 256;

/// Names or other data nest deeper than is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", texts::untranslated("the data is nested too deeply"))]
pub struct TooDeep;

/// The folded text of `json`, the names in a `parents`.
#[must_use]
pub fn mark(json: &str) -> String {
    format!("{MARK}{json}")
}

/// The JSON a folded `text` stands for, `None` for any other text.
#[must_use]
pub fn marked(text: &str) -> Option<&str> {
    text.strip_prefix(MARK)
}

/// `json` with every deep `parents` folded.
///
/// # Errors
/// Returns [`TooDeep`] when it nests deeper than is read.
pub fn fold(json: &[u8]) -> Result<Cow<'_, [u8]>, TooDeep> {
    if deepest(json) <= 2 * PLAIN {
        return Ok(Cow::Borrowed(json));
    }
    let found = parents(json, MAX_READ)?;
    let mut out = Vec::new();
    let mut copied = 0;
    for Parents { at, nested } in found {
        if nested <= PLAIN {
            continue;
        }
        // What is no text is no JSON either, which the reader says.
        let Ok(text) = std::str::from_utf8(&json[at.clone()]) else {
            return Ok(Cow::Borrowed(json));
        };
        out.extend_from_slice(&json[copied..at.start]);
        let folded = Value::String(mark(text));
        out.extend_from_slice(folded.to_string().as_bytes());
        copied = at.end;
    }
    if copied == 0 {
        return Ok(Cow::Borrowed(json));
    }
    out.extend_from_slice(&json[copied..]);
    Ok(Cow::Owned(out))
}

/// `json` as a file holds it, with the names in place that [`fold`] folds. Any other text stays,
/// also one that only looks folded, since what comes back has to read as the same.
#[must_use]
pub fn unfold(json: Vec<u8>) -> Vec<u8> {
    const KEY: &[u8] = b"\"parents\":";
    const START: &[u8] = b"\"\\u0001names";
    let mut out = Vec::new();
    let mut copied = 0;
    let mut from = 0;
    while let Some(found) = find(&json[from..], START) {
        let start = from + found;
        from = start + START.len();
        // Inside a text its quotes are escaped, so the key can't be part of one.
        if !json[..start].ends_with(KEY) {
            continue;
        }
        let mut texts = serde_json::Deserializer::from_slice(&json[start..]).into_iter::<String>();
        let Some(Ok(text)) = texts.next() else {
            continue;
        };
        let end = start + texts.byte_offset();
        if let Some(names) = marked(&text).filter(|names| folds_whole(names)) {
            out.extend_from_slice(&json[copied..start]);
            out.extend_from_slice(names.as_bytes());
            copied = end;
        }
        from = end;
    }
    if copied == 0 {
        return json;
    }
    out.extend_from_slice(&json[copied..]);
    out
}

/// `value` as JSON as a file holds it.
///
/// # Errors
/// Returns the [`serde_json::Error`] of a value that fails to serialize.
pub fn to_vec(value: &impl Serialize) -> Result<Vec<u8>, serde_json::Error> {
    Ok(unfold(serde_json::to_vec(value)?))
}

/// Whether `a` and `b` are the same value.
///
/// A build from before names were folded ordered the keys of
/// a name in a value by the alphabet, which the text it folds to keeps. It read none that
/// [`plain`] does not put back.
#[must_use]
pub fn is_same(a: &Value, b: &Value) -> bool {
    a == b || plain(a) == plain(b)
}

/// `value` with the folded texts in it put back that nest no deeper than the JSON reader takes.
fn plain(value: &Value) -> Value {
    match value {
        Value::String(text) => marked(text)
            .and_then(|names| serde_json::from_str(names).ok())
            .unwrap_or_else(|| value.clone()),
        Value::Array(items) => items.iter().map(plain).collect(),
        Value::Object(members) => members
            .iter()
            .map(|(key, value)| (key.clone(), plain(value)))
            .collect(),
        _ => value.clone(),
    }
}

/// Whether the names a folded text stands for nest more than [`MAX_NESTED`] levels.
#[must_use]
pub fn is_past_nesting(names: &str) -> bool {
    parents(&as_parents(names), MAX_NESTED).is_err()
}

/// `names` behind the key they stand at.
fn as_parents(names: &str) -> Vec<u8> {
    format!("{{\"parents\":{names}}}").into_bytes()
}

/// Whether [`fold`] folds `names`, standing in a `parents`, to one text.
#[must_use]
pub fn folds_whole(names: &str) -> bool {
    let json = as_parents(names);
    let whole = "{\"parents\":".len()..json.len() - 1;
    let valid = serde_json::from_slice::<serde::de::IgnoredAny>(&json).is_ok();
    valid
        && parents(&json, MAX_READ)
            .is_ok_and(|found| matches!(&found[..], [one] if one.at == whole && one.nested > PLAIN))
}

fn find(json: &[u8], text: &[u8]) -> Option<usize> {
    let first = text[0];
    let mut from = 0;
    while let Some(at) = json[from..].iter().position(|byte| *byte == first) {
        if json[from + at..].starts_with(text) {
            return Some(from + at);
        }
        from += at + 1;
    }
    None
}

/// The end of the text whose opening quote is at `at`, behind its closing one.
fn text_end(json: &[u8], at: usize) -> usize {
    let mut end = at + 1;
    while let Some(byte) = json.get(end) {
        match byte {
            b'"' => return end + 1,
            b'\\' => end += 2,
            _ => end += 1,
        }
    }
    json.len()
}

/// How deep the containers of `json` nest.
fn deepest(json: &[u8]) -> usize {
    let (mut at, mut depth, mut most) = (0, 0_usize, 0);
    while let Some(byte) = json.get(at) {
        match byte {
            b'"' => {
                at = text_end(json, at);
                continue;
            }
            b'[' | b'{' => {
                depth += 1;
                most = most.max(depth);
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        at += 1;
    }
    most
}

/// An array at the key `parents` that lies in no other.
struct Parents {
    at: Range<usize>,
    /// How often arrays at such keys nest in it, itself counted, without empty ones.
    nested: usize,
}

struct Container {
    start: usize,
    is_parents: bool,
    is_empty: bool,
    nested: usize,
}

/// The arrays at a key `parents` that lie in no other, refused past `most` levels of them.
fn parents(json: &[u8], most: usize) -> Result<Vec<Parents>, TooDeep> {
    let mut found = Vec::new();
    let mut open: Vec<Container> = Vec::new();
    let mut parents_open = 0;
    let (mut text, mut key_is_parents) = (0..0, false);
    let mut at = 0;
    while let Some(byte) = json.get(at) {
        match byte {
            b'"' => {
                text = at..text_end(json, at);
                at = text.end;
                continue;
            }
            b':' => key_is_parents = &json[text.clone()] == b"\"parents\"",
            b',' => key_is_parents = false,
            b'[' | b'{' => {
                if let Some(around) = open.last_mut() {
                    around.is_empty = false;
                }
                let is_parents = *byte == b'[' && key_is_parents;
                key_is_parents = false;
                parents_open += usize::from(is_parents);
                if open.len() == 2 * most + AROUND || parents_open > most + 1 {
                    return Err(TooDeep);
                }
                open.push(Container {
                    start: at,
                    is_parents,
                    is_empty: true,
                    nested: 0,
                });
            }
            b']' | b'}' => {
                // The reader refuses a file that closes more than it opened.
                let Some(mut closed) = open.pop() else {
                    return Ok(Vec::new());
                };
                if closed.is_parents {
                    parents_open -= 1;
                    closed.nested += usize::from(!closed.is_empty);
                    if closed.nested > most {
                        return Err(TooDeep);
                    }
                    if parents_open == 0 {
                        found.push(Parents {
                            at: closed.start..at + 1,
                            nested: closed.nested,
                        });
                    }
                }
                if let Some(around) = open.last_mut() {
                    around.nested = around.nested.max(closed.nested);
                }
            }
            _ => {}
        }
        at += 1;
    }
    Ok(found)
}
