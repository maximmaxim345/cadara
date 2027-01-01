//! What the helper says on its own names nothing the window gave the client or the person chose.
use super::Client;
use desktop_mcp::transport::{Listener, MAX_INPUT};
use serde_json::{json, Value};
use std::io::{Read, Write};
use uuid::Uuid;

const CHOSEN: &str = "/Users/robin/Quarry-chosen.step";

/// Every way the helper refuses a call without the window, or for it.
fn check(inline: bool) {
    let dir = std::path::PathBuf::from("/tmp").join(format!("mcp-{}", Uuid::new_v4()));
    let mut window = Listener::start_in(&dir).unwrap();
    let mut client = Client::new(&dir, inline);
    client.receive(&mut window);
    if !inline {
        client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    }
    let [grant, handle] = [Uuid::new_v4(), Uuid::new_v4()].map(|id| id.to_string());
    let secrets = json!({"grant":grant,"handle":handle,"path":CHOSEN});
    let with = |field: &str, value: Value| {
        let mut arguments = secrets.clone();
        arguments[field] = value;
        arguments
    };
    // Five signs each on stdin and nineteen on the way to the window.
    let numbers = format!("[{}1]", "1e15,".repeat(MAX_INPUT / 8));
    let calls = [
        // Unknown tools, also one named after a secret.
        ("save_file", secrets.clone()),
        (CHOSEN, secrets.clone()),
        (handle.as_str(), secrets.clone()),
        // A summary the tool does not have.
        ("documents", with("detail", json!(CHOSEN))),
        ("export_file", with("detail", json!("full"))),
        // The help answers alone.
        ("capabilities", secrets.clone()),
        ("capabilities", json!({"guide":CHOSEN})),
        ("capabilities", json!({"guide":"sketch","action":handle})),
    ];
    let mut said = Vec::new();
    for (name, arguments) in calls {
        client.call("tools/call", json!({"name":name,"arguments":arguments}));
        let reply = client.receive_with(&mut window, |_| panic!("{name} reached the window"));
        let error = reply["error"].is_object() || reply["result"]["isError"] == true;
        assert!(error, "{name}: {reply}");
        said.push(reply.to_string());
    }
    // More than fits on the way to the window.
    client.request_id += 1;
    let params =
        json!({"name":"export_file","arguments":with("more", json!(0)),"_meta":client.meta});
    let mut params = params.to_string();
    if !inline {
        params = params
            .replace(r#""_meta":null,"#, "")
            .replace(r#","_meta":null"#, "");
    }
    let params = params.replace(r#""more":0"#, &format!(r#""more":{numbers}"#));
    let id = client.request_id;
    let line = format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{params}}}"#);
    assert!(line.len() < MAX_INPUT);
    writeln!(client.child.stdin.as_mut().unwrap(), "{line}").unwrap();
    let reply = client.receive_with(&mut window, |_| panic!("a long call reached the window"));
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    said.push(reply.to_string());

    // The window stops while a call runs. The helper ends with or without a last answer.
    client.call(
        "tools/call",
        json!({"name":"export_file","arguments":secrets}),
    );
    let request = client.request(&mut window);
    assert_eq!(request.value["arguments"], secrets);
    window.stop(request.channel.id);
    client.ended();
    said.extend(client.replies.iter().map(|reply| reply.to_string()));
    let mut stderr = String::new();
    let mut from = client.child.stderr.take().unwrap();
    from.read_to_string(&mut stderr).unwrap();
    said.push(stderr);

    // One that starts without a window says how to turn it on.
    drop(window);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_hinagata-mcp"))
        .env("CADARA_MCP_DIR", &dir)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("turn on connections"), "{stderr}");
    assert!(!stderr.contains(dir.to_str().unwrap()), "{stderr}");
    assert!(output.stdout.is_empty());
    said.push(stderr);

    for said in &said {
        for hidden in [grant.as_str(), &handle, "Quarry", CHOSEN] {
            assert!(!said.contains(hidden), "{hidden} in {said}");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn no_refusal_or_diagnostic_of_the_helper_names_a_grant_handle_or_chosen_file() {
    for inline in [false, true] {
        check(inline);
    }
}
