//! A call the window only calls invalid gets the field named that does not fit.
use super::{Client, Listener};
use desktop_mcp::policy::{Call, Error};
use serde_json::{json, Value};
use uuid::Uuid;

/// What the client reads after a window that parses the call like the real one refuses it.
fn refused(client: &mut Client, window: &mut Listener, name: &str, arguments: Value) -> String {
    client.call("tools/call", json!({"name":name,"arguments":arguments}));
    let reply = client.receive_with(window, |request| {
        let name = request.value["name"].as_str().unwrap();
        let error = Call::parse(name, request.value["arguments"].clone()).expect_err(name);
        json!({"error":error.to_string(),"code":error.code(),"next":error.next()})
    });
    let said = &reply["result"]["structuredContent"];
    assert_eq!(said["code"], "invalid", "{reply}");
    said["error"].as_str().unwrap().to_owned()
}

#[test]
fn a_call_that_does_not_fit_its_schema_names_the_field() {
    let dir = std::path::PathBuf::from("/tmp").join(format!("mcp-{}", Uuid::new_v4()));
    let mut window = Listener::start_in(&dir).unwrap();
    let mut client = Client::new(&dir, true);
    client.receive(&mut window);
    let id = Uuid::new_v4();
    let batch = |edits: &[Value]| {
        let op = |edit| json!({"op":"part_edit","document":id,"edit":edit});
        let operations: Vec<Value> = edits.iter().map(op).collect();
        json!({"grant":id,"revision":id,"request_id":Uuid::new_v4(),"operations":operations})
    };
    let extrude = json!({"action":"extrude","name":"Body","sketch":id,"mode":"add","depth_mm":5});
    let with = |field: &str, value: Value| {
        let mut edit = extrude.clone();
        edit[field] = value;
        batch(&[extrude.clone(), edit])
    };
    let cases = [
        (
            with("taper_deg", json!(95)),
            "operations[1].edit.taper_deg has to be less than 90.",
        ),
        (
            with("mode", json!("ad")),
            r#"operations[1].edit.mode has to be one of "add", "subtract", "new_body"."#,
        ),
        (
            with("sketch", json!("profile")),
            "operations[1].edit.sketch has to be a UUID, as an earlier answer gave it.",
        ),
        (
            with("depth", json!(4)),
            r#""operations[1].edit.depth" is no field here. The fields are"#,
        ),
        (
            with("end", json!({"kind":"through"})),
            "operations[1].edit: Give either depth_mm or end.",
        ),
        (
            batch(&[json!({"action":"extrud"})]),
            r#"operations[0].edit.action has to be one of ""#,
        ),
        (
            batch(&[json!({"action":"mirror","name":"Pair","step":id,"source":"body"})]),
            "operations[0].edit: Give either plane or across.",
        ),
        (
            with(&"depth".repeat(40), json!(4)),
            r#""operations[1].edit.depthdepthdepthdepthdepthdepthdepthdepthd…" is no field here."#,
        ),
        // Rules a schema does not say come before those between fields.
        (
            batch(&[json!({"action":"move","name":"  ","body_step":id,"translation_mm":[1,0,0]})]),
            "operations[0].edit.name may not be blank.",
        ),
        (
            batch(&[
                json!({"action":"move","name":"Up\u{200b}","body_step":id,"translation_mm":[1,0,0]}),
            ]),
            "operations[0].edit.name may not have a line break or a character that does not show.",
        ),
        (
            batch(&[json!({"action":"remove","step":Uuid::nil()})]),
            "operations[0].edit.step may not be all zeros.",
        ),
        // A size of either sign that is next to nothing.
        (
            with("depth_mm", json!(0.0005)),
            "operations[1].edit.depth_mm has to be at least 0.001 above or below 0.",
        ),
        (
            batch(&[
                json!({"action":"revolve","name":"Ring","sketch":id,"mode":"add","axis":"z",
                "angle_deg":90,"second_angle_deg":0}),
            ]),
            "operations[0].edit.second_angle_deg has to be at least 0.001 above or below 0.",
        ),
        // 1,050 bytes in 350 characters.
        (
            with("name", json!("板".repeat(350))),
            "operations[1].edit.name takes at most 1024 bytes",
        ),
        (json!({"grant":id}), "revision is missing."),
    ];
    for (arguments, expected) in cases {
        let said = refused(&mut client, &mut window, "batch", arguments);
        assert!(said.starts_with(expected), "{said}");
    }
    // No action is left out, or an assistant takes the nearest one it reads.
    let unknown = batch(&[json!({"action":"drill"})]);
    let said = refused(&mut client, &mut window, "batch", unknown);
    let open = design_commands::part_edit::Action::ALL.iter();
    let open = open.filter(|action| action.exposure().is_open());
    let listed: Vec<String> = open.map(|action| format!("{:?}", action.name())).collect();
    assert!(
        said.ends_with(&format!(" {}.", listed.join(", "))),
        "{said}"
    );
    let place = |name: &str| {
        listed
            .iter()
            .position(|action| action.trim_matches('"') == name)
    };
    assert!(place("hole").is_some() && place("hole") < place("through_hole"));
    // Each side fits and the picture does not.
    let wide = json!({"grant":id,"document":id,"sheet":id,"width_px":1500,"height_px":1060});
    let said = refused(&mut client, &mut window, "render_sheet", wide);
    assert!(
        said.contains("width_px") && said.contains("1048576"),
        "{said}"
    );
    // The original main branch has the nil UUID, so that is not what is wrong.
    let on_main = json!({"grant":id,"branch":Uuid::nil()});
    let said = refused(&mut client, &mut window, "batch", on_main);
    assert!(said.starts_with("revision is missing."), "{said}");
    let reply = |thread: Uuid, text: &str| {
        let mut call = batch(std::slice::from_ref(&extrude));
        call["replies"] = json!([{"document":id,"thread":thread,"text":text}]);
        call
    };
    for (arguments, expected) in [
        (reply(id, " \n"), "replies[0].text may not be blank."),
        (
            reply(Uuid::nil(), "Done"),
            "replies[0].thread may not be all zeros.",
        ),
        (
            reply(id, "Done\u{200b}"),
            "replies[0].text may not have a character that does not show.",
        ),
    ] {
        let said = refused(&mut client, &mut window, "batch", arguments);
        assert_eq!(said, expected);
    }
    let page = json!({"grant":id,"document":id,"section":"step"});
    let said = refused(&mut client, &mut window, "inspect", page);
    assert!(
        said.starts_with(r#"section has to be one of "steps""#),
        "{said}"
    );

    let page = json!({"grant":id,"document":id,"section":"steps","offset":1.0});
    let said = refused(&mut client, &mut window, "inspect", page);
    assert_eq!(
        said,
        "offset has to be a whole number, written without a decimal point."
    );

    // A refusal that already names its cause stays as the window said it.
    client.call(
        "tools/call",
        json!({"name":"inspect","arguments":{"grant":id}}),
    );
    let reply = client.receive_with(
        &mut window,
        |_| json!({"error":Error::Denied.to_string(),"code":"denied"}),
    );
    let said = &reply["result"]["structuredContent"]["error"];
    assert_eq!(*said, Error::Denied.to_string());
    drop(client);
    drop(window);
    std::fs::remove_dir_all(dir).unwrap();
}
