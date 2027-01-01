//! Exercise the real binary as both generations of stdio client, with a scratch window peer.
#![cfg(all(unix, debug_assertions))]

#[path = "stdio/compact.rs"]
mod compact;
#[path = "stdio/faults.rs"]
mod faults;
#[path = "stdio/private.rs"]
mod private;
#[path = "stdio/read_policy.rs"]
mod read_policy;
#[path = "stdio/relation.rs"]
mod relation;

use desktop_mcp::transport::{Listener, Request};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(8);

struct Client {
    child: Child,
    replies: mpsc::Receiver<Value>,
    meta: Value,
    request_id: u64,
}

impl Client {
    fn new(dir: &std::path::Path, inline: bool) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_hinagata-mcp"))
            .env("CADARA_MCP_DIR", dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (sender, replies) = mpsc::channel();
        let output = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                sender
                    .send(serde_json::from_str(&line.unwrap()).unwrap())
                    .unwrap();
            }
        });
        let info = json!({"name":"Example","version":"1"});
        let mut client = Self {
            child,
            replies,
            meta: Value::Null,
            request_id: 0,
        };
        if inline {
            client.meta = json!({
                "io.modelcontextprotocol/protocolVersion":"2026-07-28",
                "io.modelcontextprotocol/clientInfo":info,
                "io.modelcontextprotocol/clientCapabilities":{}
            });
            client.call("server/discover", json!({}));
        } else {
            client.call(
                "initialize",
                json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":info}),
            );
        }
        client
    }

    fn send(&mut self, message: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn call(&mut self, method: &str, mut params: Value) {
        if !self.meta.is_null() {
            params["_meta"] = self.meta.clone();
        }
        self.request_id += 1;
        self.send(json!({"jsonrpc":"2.0","id":self.request_id,"method":method,"params":params}));
    }

    /// The next call of the helper. Fails when the helper ends or stays silent instead.
    fn request(&mut self, window: &mut Listener) -> Request {
        let until = Instant::now() + WAIT;
        loop {
            if let Some(request) = window.poll().pop() {
                return request;
            }
            if let Some(status) = self.child.try_wait().unwrap() {
                panic!("the helper ended before its call: {status}");
            }
            assert!(Instant::now() < until, "timed out waiting for a call");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Waits for the helper to end. Fails when it keeps running.
    fn ended(&mut self) {
        let until = Instant::now() + WAIT;
        while self.child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < until, "the helper keeps running");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn receive(&self, window: &mut Listener) -> Value {
        self.receive_with(window, |request| {
            match request.value["name"].as_str().unwrap() {
                "status" => json!({"result":{"label":request.channel.label,"approved":false}}),
                "documents" => json!({"error":"Check status."}),
                _ => panic!("unexpected call"),
            }
        })
    }

    fn receive_with(&self, window: &mut Listener, respond: impl Fn(&Request) -> Value) -> Value {
        let until = Instant::now() + WAIT;
        loop {
            assert!(
                Instant::now() < until,
                "timed out waiting for the stdio response"
            );
            for request in window.poll() {
                assert_eq!(request.value["client"], "Example");
                let reply = respond(&request);
                assert!(window.respond(request.channel.id, reply));
            }
            match self.replies.recv_timeout(Duration::from_millis(5)) {
                Ok(value) => {
                    assert_eq!(value["id"], self.request_id, "{value}");
                    return value;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => panic!("stdio closed"),
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn exercise(inline: bool) {
    let dir = std::path::PathBuf::from("/tmp").join(format!("mcp-{}", Uuid::new_v4()));
    let mut window = Listener::start_in(&dir).unwrap();
    let mut client = Client::new(&dir, inline);
    let response = client.receive(&mut window);
    assert!(response["result"].is_object(), "{response}");
    if !inline {
        assert_eq!(response["result"]["protocolVersion"], "2025-11-25");
        let instructions = response["result"]["instructions"].as_str().unwrap();
        assert!(instructions.contains("the card in Hinagata"));
        client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    }
    client.call("tools/list", json!({}));
    let list = client.receive(&mut window);
    assert!(
        list.to_string().len() < 65_536,
        "tools/list exceeds the discovery budget"
    );
    let tools = list["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("{list}"));
    assert!(tools.iter().any(|tool| tool["name"] == "inspect"));
    read_policy::check(tools);
    catalog(&mut client, &mut window, tools);
    let change = tools
        .iter()
        .find(|t| t["name"] == "change_parameter")
        .unwrap();
    assert!(change["inputSchema"]["required"]
        .as_array()
        .unwrap()
        .contains(&json!("revision")));
    for (name, write) in [("preview_extrude", false), ("change_extrude", true)] {
        let tool = tools.iter().find(|t| t["name"] == name).unwrap();
        let required = tool["inputSchema"]["required"].as_array().unwrap();
        for field in ["grant", "document", "step", "distance_mm"] {
            assert!(required.contains(&json!(field)));
        }
        for field in ["revision", "request_id"] {
            assert_eq!(required.contains(&json!(field)), write);
        }
        assert_eq!(tool["annotations"]["readOnlyHint"], !write);
    }
    client.call("tools/call", json!({"name":"status"}));
    let status = client.receive(&mut window);
    assert_eq!(
        status["result"]["structuredContent"]["label"],
        window.channels()[0].label,
        "{status}"
    );
    client.call("tools/call", json!({"name":"documents","arguments":{}}));
    let denied = client.receive(&mut window);
    assert_eq!(denied["result"]["isError"], true, "{denied}");
    client.call("tools/call", json!({"name":"unknown"}));
    assert!(client.receive(&mut window)["error"].is_object());
    drop(client);
    drop(window);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy_initialize() {
    exercise(false);
}

#[test]
fn inline_discover() {
    exercise(true);
}

fn discover(client: &mut Client, window: &mut Listener, arguments: Value, error: bool) -> Value {
    client.call(
        "tools/call",
        json!({"name":"capabilities","arguments":&arguments}),
    );
    let response = client.receive(window);
    let result = &response["result"];
    assert_eq!(
        result["isError"].as_bool().unwrap_or(false),
        error,
        "{response}"
    );
    let info = &result["structuredContent"];
    assert_eq!(info["version"], 1, "{response}");
    let size = response.to_string().len();
    assert!(
        size < 65_536,
        "capabilities({arguments}) returned {size} bytes"
    );
    info.clone()
}

fn check_action(row: &Value, tools: &[Value], index: &Value) -> Option<String> {
    let id = row["id"].as_str().unwrap();
    assert!(!row["label"].as_str().unwrap().is_empty(), "{id}");
    assert!(row.get("commands").is_none(), "{id}");
    match row["state"].as_str().unwrap() {
        "unsupported" | "human_only" => {
            for field in ["tool", "inspection", "requires", "test"] {
                assert!(row.get(field).is_none(), "{id}");
            }
            return None;
        }
        "partial" => assert!(!row["limit"].as_str().unwrap().is_empty(), "{id}"),
        "supported" => (),
        _ => panic!("Unknown state for {id}"),
    }
    assert!(row.get("future").is_none(), "{id}");
    let name = row["tool"].as_str().unwrap();
    let tool = tools.iter().find(|t| t["name"] == name).unwrap();
    let access = row["requires"].as_str().unwrap();
    assert!(index["access"][access].is_array(), "{id}");
    assert_eq!(
        // Who only reads can still end their job or go to another of their branches.
        matches!(access, "write" | "export") || matches!(name, "cancel_job" | "switch_branch"),
        tool["annotations"]["readOnlyHint"] == false,
        "{id}"
    );
    assert_eq!(
        matches!(access, "read" | "write" | "export"),
        tool["inputSchema"]["properties"]["grant"].is_object(),
        "{id}"
    );
    assert_eq!(
        access == "export",
        matches!(name, "request_export" | "export_file")
    );
    let path = row["inspection"].as_str().unwrap();
    if let Some(section) = path.strip_prefix("inspect.") {
        let inspect = tools.iter().find(|t| t["name"] == "inspect").unwrap();
        assert!(
            inspect["inputSchema"]["properties"]["section"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!(section)),
            "{id}"
        );
    } else {
        assert!(
            tools
                .iter()
                .any(|t| t["name"] == path && t["annotations"]["readOnlyHint"] == true),
            "{id}"
        );
    }
    let case = row["test"].as_str().unwrap();
    assert!(
        case == "stdio"
            || [
                include_str!("assembly_client.py"),
                include_str!("desktop_client.py"),
                include_str!("pattern_client.py")
            ]
            .iter()
            .any(|source| source.contains(&format!("async def {case}("))),
        "{id}"
    );
    Some(name.to_owned())
}

fn check_example(op: &str, variants: &[Value]) {
    use desktop_mcp::policy::Call;
    let id = Uuid::new_v4();
    let edit = match op {
        "sketch_edit" => json!({"action":"point","sketch":id,"xy_mm":[1,2],"fixed":true}),
        "part_edit" => {
            json!({"action":"extrude","name":"Panel","mode":"new_body","sketch":id,"depth_mm":2.5})
        }
        "assembly_edit" => {
            json!({"action":"drive_joint","joint":id,"field":"angle_deg","value":42})
        }
        "drawing_edit" => {
            json!({"action":"add_note","sheet":id,"text":"See detail","at_mm":[10,20]})
        }
        _ => panic!("missing example for {op}"),
    };
    let schema = variants
        .iter()
        .find(|v| v["properties"]["action"]["const"] == edit["action"])
        .unwrap();
    for field in schema["required"].as_array().unwrap() {
        assert!(edit.get(field.as_str().unwrap()).is_some(), "{op} {field}");
    }
    for key in edit.as_object().unwrap().keys() {
        assert!(schema["properties"].get(key).is_some(), "{op} {key}");
    }
    let mut args = json!({"grant":Uuid::new_v4(),"revision":Uuid::new_v4(),"request_id":Uuid::new_v4(),
        "operations":[{"op":op,"document":Uuid::new_v4(),"edit":edit}]});
    for tool in ["batch", "stage_chunk"] {
        if tool == "stage_chunk" {
            args["index"] = json!(0);
        }
        assert!(Call::parse(tool, args.clone()).is_ok(), "{tool} {op}");
        let mut bad = args.clone();
        bad["operations"][0]["document"] = json!({"ref":"profile"});
        assert!(Call::parse(tool, bad).is_err(), "{tool} {op}");
    }
}

fn check_editor(guide: &Value, tools: &[Value]) {
    let name = guide["guide"].as_str().unwrap();
    let schema = &guide["operation_schema"];
    if !matches!(name, "sketch" | "part" | "assembly" | "drawing") {
        assert!(schema.is_null(), "{name}");
        return;
    }
    let op = format!("{name}_edit");
    assert_eq!(schema["properties"]["op"]["const"], op);
    assert_eq!(
        schema["properties"]["document"],
        json!({"type":"string","format":"uuid"})
    );
    assert_eq!(schema["additionalProperties"], false);
    let operation = |tool: &str| {
        let listed = tools.iter().find(|t| t["name"] == tool).unwrap();
        listed["inputSchema"]["properties"]["operations"]["items"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["properties"]["op"]["const"] == op)
            .unwrap()
    };
    let brief = operation("batch");
    assert_eq!(brief, operation("stage_chunk"));
    assert_eq!(
        brief["properties"]["document"],
        schema["properties"]["document"]
    );
    assert_eq!(brief["required"], schema["required"]);
    let edit = &brief["properties"]["edit"];
    assert_eq!(edit["required"], json!(["action"]));
    assert_eq!(edit["additionalProperties"], false);
    let fields = &edit["properties"];
    let mut names = Vec::new();
    let variants = schema["properties"]["edit"]["oneOf"].as_array().unwrap();
    check_example(&op, variants);
    for variant in variants {
        assert_eq!(variant["additionalProperties"], false);
        for key in variant["properties"].as_object().unwrap().keys() {
            assert!(
                fields.get(key).is_some(),
                "{name}.{key} missing from tools/list"
            );
        }
        let action = &variant["properties"]["action"]["const"];
        assert!(action.is_string() && !names.contains(action));
        names.push(action.clone());
    }
    assert_eq!(fields["action"]["enum"], json!(names));
}

/// A guide too long for one reply only names the inputs of its longest actions. Asked for by name,
/// each comes whole.
fn check_brief_actions(client: &mut Client, window: &mut Listener, guide: &Value) {
    let name = guide["guide"].as_str().unwrap();
    let variants = guide["operation_schema"]["properties"]["edit"]["oneOf"].as_array();
    let mut brief = 0;
    for variant in variants.into_iter().flatten() {
        let inputs = variant["properties"].as_object().unwrap();
        if inputs.values().all(|input| *input != json!({})) {
            continue;
        }
        brief += 1;
        let action = variant["properties"]["action"]["const"].as_str().unwrap();
        let words = variant["description"].as_str().unwrap();
        assert!(words.contains(&format!("guide {name} and action {action}.")));
        let query = json!({"guide":name,"action":action});
        let whole = discover(client, window, query, false);
        let whole = &whole["operation_schema"]["properties"]["edit"]["oneOf"][0];
        assert_eq!(whole["required"], variant["required"], "{action}");
        let known = whole["properties"].as_object().unwrap();
        assert!(known.keys().eq(inputs.keys()), "{action}");
        assert!(known.values().all(|input| *input != json!({})), "{action}");
    }
    let long = ["part", "sketch"].contains(&name);
    assert_eq!(brief > 0, long, "{name} shortens {brief}");
}

/// Every guide, whole or of one action, leaves room for the rest of a reply.
fn check_lengths(client: &mut Client, window: &mut Listener, guide: &Value) {
    let name = &guide["guide"];
    let fits = |guide: &Value, of: &Value| {
        let length = guide.to_string().len();
        assert!(length <= 28_000, "{name} {of} has {length} bytes");
    };
    fits(guide, &Value::Null);
    let actions = guide["operation_schema"]["properties"]["edit"]["oneOf"].as_array();
    for variant in actions.into_iter().flatten() {
        let action = &variant["properties"]["action"]["const"];
        let query = json!({"guide":name,"action":action});
        fits(&discover(client, window, query, false), action);
    }
}

fn check_action_guide(client: &mut Client, window: &mut Listener, guide: &Value) {
    relation::check(client, window, guide);
    let query = |action| json!({"guide":"sketch", "action":action});
    let single = discover(client, window, query("rectangle"), false);
    // The full guide shares repeated targets. One rectangle uses only one.
    let mut expected = design_commands::schema::sketch();
    assert!(single["operation_schema"].get("$defs").is_none());
    let actions = expected["properties"]["edit"]["oneOf"]
        .as_array_mut()
        .unwrap();
    actions.retain(|a| a["properties"]["action"]["const"] == "rectangle");
    assert_eq!(actions.len(), 1);
    assert_eq!(single["operation_schema"], expected);
    assert_eq!(
        discover(client, window, query("extrude"), true)["code"],
        "unsupported"
    );
    // The actions of the guide come with the refusal, and a task names those it takes.
    let part = |action: &str| json!({"guide":"part", "action":action});
    let refused = discover(client, window, part("edit_image"), true);
    assert_eq!(refused["guide"], "part");
    let mut offset = json!(0);
    let row = loop {
        let query = json!({"group":"part","offset":offset});
        let page = discover(client, window, query, false);
        let mut rows = page["items"].as_array().unwrap().iter();
        if let Some(row) = rows.find(|row| row["id"] == "part.edit_image") {
            break row.clone();
        }
        offset = page["next_offset"].clone();
    };
    let action = &row["actions"][0];
    assert!(refused["actions"].as_array().unwrap().contains(action));
    discover(client, window, part(action.as_str().unwrap()), false);
}

fn catalog(client: &mut Client, window: &mut Listener, tools: &[Value]) {
    let index = discover(client, window, json!({}), false);
    assert_eq!(index["scope"], "static");
    assert_eq!(
        index["groups"],
        json!([
            "project",
            "inspection",
            "sketch",
            "part",
            "assembly",
            "drawing",
            "files"
        ])
    );
    assert_eq!(index["guides"], index["groups"]);
    assert_eq!(index["page_size"], 32);
    assert_eq!(index["access"]["read"], json!(["view", "own", "main"]));
    assert_eq!(index["access"]["write"], json!(["own", "main"]));
    for name in [
        "status",
        "documents",
        "branches",
        "history",
        "inspect",
        "start_thread",
        "reply",
        "preview_parameter",
        "change_parameter",
        "preview_extrude",
        "change_extrude",
        "create_box",
        "capabilities",
    ] {
        assert!(tools.iter().any(|t| t["name"] == name), "{name}");
    }
    for tool in tools {
        if matches!(
            tool["name"].as_str(),
            Some("change_parameter" | "change_extrude")
        ) {
            assert!(tool["description"]
                .as_str()
                .unwrap()
                .contains("optional preview"));
        }
        let detail = discover(client, window, json!({"tool":tool["name"]}), false);
        assert_eq!(&detail["tool"], tool);
    }
    let mut ids = std::collections::BTreeSet::new();
    let mut covered = std::collections::BTreeSet::new();
    for group in index["groups"].as_array().unwrap() {
        let guide = discover(client, window, json!({"guide":group}), false);
        assert!(!guide["steps"].as_array().unwrap().is_empty());
        check_editor(&guide, tools);
        check_lengths(client, window, &guide);
        check_brief_actions(client, window, &guide);
        if group == "sketch" {
            check_action_guide(client, window, &guide);
        }
        let mut offset = 0;
        loop {
            let page = discover(
                client,
                window,
                json!({"group":group, "offset":offset}),
                false,
            );
            let rows = page["items"].as_array().unwrap();
            assert!((1..=32).contains(&rows.len()));
            for row in rows {
                let id = row["id"].as_str().unwrap();
                assert!(id.starts_with(&format!("{}.", group.as_str().unwrap())));
                assert!(ids.insert(id.to_owned()), "{id}");
                if let Some(name) = check_action(row, tools, &index) {
                    covered.insert(name);
                }
            }
            offset += rows.len();
            if page["next_offset"].is_null() {
                break;
            }
            assert_eq!(page["next_offset"], offset);
        }
        let end = discover(
            client,
            window,
            json!({"group":group,"offset":offset}),
            false,
        );
        assert_eq!(end["items"], json!([]));
        assert!(end["next_offset"].is_null());
    }
    assert_eq!(covered.len(), tools.len());
    for bad in [
        json!({"group":"unknown"}),
        json!({"tool":"invented"}),
        json!({"guide":"unknown"}),
        json!({"group":"part","guide":"part"}),
        json!({"offset":1}),
        json!({"grant":"private-value"}),
    ] {
        let result = discover(client, window, bad, true);
        assert!(result["next"].is_string());
        assert!(!result.to_string().contains("private-value"));
    }
}
