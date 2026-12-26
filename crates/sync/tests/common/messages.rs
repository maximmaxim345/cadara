//! Messages as bytes, for peers that keep to no rule.

use project::format::{deflate, inflate};
use project::AttachmentId;
use serde_json::Value;

pub const HELLO: u8 = 0;
pub const REFUSAL: u8 = 1;
pub const WELCOME: u8 = 2;
pub const SUMMARY: u8 = 3;
pub const ENTRIES: u8 = 4;
pub const STATUS: u8 = 5;
pub const WANT: u8 = 6;
pub const ENOUGH: u8 = 7;
pub const PIECE: u8 = 8;
pub const LACKS: u8 = 9;
pub const HAVE: u8 = 10;
pub const UNSAVED: u8 = 11;
pub const GRANT: u8 = 12;

/// A message in one frame.
pub fn message(kind: u8, body: &Value) -> Vec<u8> {
    packed(kind, &serde_json::to_vec(body).unwrap())
}

/// A message in as many frames as it takes.
pub fn frames(kind: u8, body: &Value) -> Vec<Vec<u8>> {
    split(&message(kind, body)[1..])
}

pub fn split(message: &[u8]) -> Vec<Vec<u8>> {
    let parts: Vec<&[u8]> = message.chunks(sync::MAX_FRAME - 1).collect();
    let last = parts.len() - 1;
    let frames = parts.iter().enumerate();
    frames
        .map(|(i, part)| [&[u8::from(i < last)], *part].concat())
        .collect()
}

pub fn packed(kind: u8, json: &[u8]) -> Vec<u8> {
    [vec![0, kind], deflate(json)].concat()
}

/// Bytes of the file `id` in answer to the request `request`.
pub fn piece(id: AttachmentId, request: u64, offset: u64, total: u64, bytes: &[u8]) -> Vec<u8> {
    let head = [request, offset, total].map(u64::to_le_bytes).concat();
    [vec![0, PIECE], id.as_bytes().to_vec(), head, deflate(bytes)].concat()
}

/// The JSON of a message in one frame, unless it is one of the kinds in another form.
pub fn read(frame: &[u8]) -> (u8, Value) {
    let (&[flag, kind], body) = frame.split_first_chunk().unwrap();
    let json = match kind {
        _ if flag != 0 => return (kind, Value::Null),
        PIECE => return (kind, Value::Null),
        HELLO | REFUSAL => body.to_vec(),
        _ => inflate(body).unwrap(),
    };
    (kind, serde_json::from_slice(&json).unwrap())
}

/// The file, the number and the offset of every request among `frames`.
pub fn wants<'a>(frames: impl IntoIterator<Item = &'a Vec<u8>>) -> Vec<(AttachmentId, u64, u64)> {
    let read = frames.into_iter().map(|frame| read(frame));
    let wants = read.filter(|(kind, _)| *kind == WANT);
    wants
        .map(|(_, body)| {
            let id = serde_json::from_value(body["id"].clone()).unwrap();
            let number = |name: &str| body[name].as_u64().unwrap();
            (id, number("request"), number("offset"))
        })
        .collect()
}
