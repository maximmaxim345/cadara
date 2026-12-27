//! Exercise the real binary as both generations of stdio client, with a scratch window peer.
#![cfg(all(unix, debug_assertions))]

use desktop_mcp::transport::Listener;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use uuid::Uuid;

struct Client {
    child: Child,
    replies: mpsc::Receiver<Value>,
    meta: Value,
}

impl Client {
    fn new(dir: &std::path::Path, inline: bool) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cadara-mcp"))
            .env("CADARA_MCP_DIR", dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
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
        };
        if inline {
            client.meta = json!({
                "io.modelcontextprotocol/protocolVersion":"2026-07-28",
                "io.modelcontextprotocol/clientInfo":info,
                "io.modelcontextprotocol/clientCapabilities":{}
            });
            client.call(1, "server/discover", json!({}));
        } else {
            client.call(
                1,
                "initialize",
                json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":info}),
            );
        }
        client
    }

    fn send(&mut self, message: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn call(&mut self, id: u64, method: &str, mut params: Value) {
        if !self.meta.is_null() {
            params["_meta"] = self.meta.clone();
        }
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
    }

    fn receive(&self, window: &mut Listener) -> Value {
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            assert!(
                Instant::now() < until,
                "timed out waiting for the stdio response"
            );
            for request in window.poll() {
                assert_eq!(request.value["client"], "Example");
                let reply = match request.value["name"].as_str().unwrap() {
                    "status" => json!({"result":{"label":request.channel.label,"approved":false}}),
                    "documents" => json!({"error":"Check status."}),
                    _ => panic!("unexpected call"),
                };
                assert!(window.respond(request.channel.id, reply));
            }
            match self.replies.recv_timeout(Duration::from_millis(5)) {
                Ok(value) => return value,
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
        client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    }
    client.call(2, "tools/list", json!({}));
    let list = client.receive(&mut window);
    let tools = list["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("{list}"));
    assert!(tools.iter().any(|tool| tool["name"] == "inspect"));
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
    client.call(3, "tools/call", json!({"name":"status"}));
    let status = client.receive(&mut window);
    assert_eq!(
        status["result"]["structuredContent"]["label"],
        window.channels()[0].label,
        "{status}"
    );
    client.call(4, "tools/call", json!({"name":"documents","arguments":{}}));
    let denied = client.receive(&mut window);
    assert_eq!(denied["result"]["isError"], true, "{denied}");
    client.call(5, "tools/call", json!({"name":"unknown"}));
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
