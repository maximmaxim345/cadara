//! Reads saved logs of today's crate as prototype entries without the new fields.

use super::entry::{Entry, Key, Op, Payload, Value};
use project::{ModuleRegistry, Project};
use serde_json::Value as Json;

/// The field the transactions of the minimal test module set.
pub const NUM: &str = "num";
/// The field that records the transactions of every other module.
pub const TX: &str = "tx";
/// The user field that records the user transactions of a user.
pub const USER_TX: &str = "user tx";
/// The module of `crate::minimal_test_module::MinimalTestModule`.
const MINIMAL: &str = "fbf7651c-6152-4068-8df5-15e41052a8f1";

fn text(v: &Json) -> String {
    v.as_str().expect("an id is a string").to_string()
}

fn op(change: &Json) -> Option<Op> {
    let (kind, body) = change
        .as_object()
        .and_then(|o| o.iter().next())
        .expect("a change is a one key object");
    Some(match kind.as_str() {
        // Files and folders lie beside the documents, which the prototype replays alone.
        "AddAttachment" | "CreateFolder" => return None,
        "CreateDocument" => Op::CreateDocument {
            doc: text(&body["id"]),
            path: text(&body["path"]),
            primary: text(&body["primary"]),
        },
        "DeleteDocument" => Op::DeleteDocument(text(body)),
        "RenameDocument" => Op::RenameDocument {
            doc: text(&body["id"]),
            name: text(&body["new_name"]),
        },
        "CreateData" => Op::CreateData {
            id: text(&body["id"]),
            module: text(&body["module"]),
            owner: body["owner"].as_str().map(str::to_string),
        },
        "DeleteData" => Op::DeleteData(text(body)),
        "Transaction" if body["args"]["module"] == MINIMAL => Op::Set {
            data: text(&body["id"]),
            field: NUM.to_string(),
            value: Value::Num(body["args"]["data"].as_i64().expect("a number")),
        },
        "Transaction" => Op::Record {
            data: text(&body["id"]),
            field: TX.to_string(),
            text: body["args"]["data"].to_string(),
        },
        "UserTransaction" => Op::Record {
            data: text(&body["id"]),
            field: USER_TX.to_string(),
            text: body["args"]["data"].to_string(),
        },
        other => panic!("the prototype reads no {other} change"),
    })
}

fn changes(body: &Json) -> Vec<Op> {
    body.as_array()
        .expect("a list")
        .iter()
        .filter_map(op)
        .collect()
}

/// The entries of a saved body (the JSON inside the project file), each as an entry written
/// before the seen field.
pub fn entries_of_body(json: &[u8]) -> Vec<Entry> {
    let body: Json = serde_json::from_slice(json).expect("the body is JSON");
    body["log"]
        .as_array()
        .expect("a log")
        .iter()
        .map(|e| {
            let payload = match &e["payload"] {
                Json::String(s) if s == "Undo" => Payload::Undo,
                Json::String(s) if s == "Redo" => Payload::Redo,
                Json::Object(o) => {
                    let (kind, body) = o.iter().next().expect("a one key object");
                    match kind.as_str() {
                        "NewSession" => Payload::NewSession {
                            user: text(&body["user"]),
                            branch: text(&body["branch"]),
                            root: None,
                        },
                        "Changes" => Payload::Changes(changes(body)),
                        "UserState" => Payload::UserState(changes(body)),
                        "MergeBranch" => Payload::Merge {
                            from: text(&body["from"]),
                            into: text(&body["into"]),
                            taken: None,
                        },
                        // `Checkpoint` is never written by the app
                        // (`crates/cadara/tests/every_change.rs`, `NEVER_WRITTEN`).
                        other => panic!("the prototype reads no {other} entry"),
                    }
                }
                other => panic!("unexpected payload {other}"),
            };
            Entry {
                key: Key {
                    clock: e["lamport"].as_u64().expect("a clock"),
                    session: text(&e["session"]),
                },
                scope: e.get("scope").and_then(Json::as_str).map(str::to_string),
                seen: None,
                payload,
            }
        })
        .collect()
}

/// The saved log of `project`, each entry as an entry written before the seen field.
pub fn entries(project: &Project, reg: &ModuleRegistry) -> Vec<Entry> {
    let json = project::format::decode(&project.to_bytes(reg).expect("saves")).expect("decodes");
    entries_of_body(&json)
}
