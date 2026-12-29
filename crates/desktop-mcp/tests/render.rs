#![cfg(not(target_arch = "wasm32"))]

use desktop_mcp::policy::{Call, Error};
use serde_json::{json, Value};
use uuid::Uuid;

fn parse(fields: Value) -> Result<Call, Error> {
    let mut args = json!({"grant":Uuid::new_v4(),"document":Uuid::new_v4()});
    args.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    Call::parse("render", args)
}

#[test]
fn renders_are_bounded_reads_of_one_document() {
    for fields in [
        json!({}),
        json!({"view":"left","width_px":1024,"height_px":1024}),
        json!({"view":{"eye":[2,-3,1],"up":[0,0,1]},"crop":{"center_mm":[12,0,-1],"width_mm":0.001},
            "section":{"normal":[0,0,2],"offset_mm":-4,"flip":true,"hatch":false},
            "focus":{"path":[Uuid::new_v4()],"body_step":Uuid::new_v4(),"mode":"isolate"}}),
    ] {
        let call = parse(fields).unwrap();
        assert!(!call.tool().writes());
        assert_eq!(call.edit(), None);
    }
}

#[test]
fn a_tile_must_fit_the_canvas_and_keep_the_same_output_limits() {
    let tile = json!({"full_width_px":16384,"full_height_px":16384,"x_px":15584,"y_px":15784});
    let call = parse(json!({"tile":tile})).unwrap();
    assert!(!call.tool().writes());
    assert_eq!(call.edit(), None);
    for (field, value) in [
        ("full_width_px", json!(16385)),
        ("full_height_px", json!(16383)),
        ("x_px", json!(15585)),
        ("y_px", json!(u32::MAX)),
        ("x_px", json!(-1)),
        ("y_px", json!(0.5)),
        ("revision", json!(Uuid::new_v4())),
    ] {
        let mut bad = tile.clone();
        bad[field] = value;
        assert_eq!(parse(json!({"tile":bad})), Err(Error::Invalid), "{bad}");
    }
    let origin = json!({"full_width_px":2048,"full_height_px":2048,"x_px":0,"y_px":0});
    for fields in [
        json!({"tile":[800,600,0,0]}),
        json!({"tile":{"full_width_px":800,"full_height_px":600,"x_px":0}}),
        json!({"tile":tile,"width_px":63}),
        json!({"tile":origin,"width_px":64,"height_px":1537}),
        json!({"tile":origin,"width_px":1025,"height_px":1024}),
        json!({"tile":tile,"revision":Uuid::new_v4()}),
    ] {
        assert_eq!(parse(fields.clone()), Err(Error::Invalid), "{fields}");
    }
}

#[test]
fn no_unbounded_camera_input_paths_or_authority_fields() {
    for fields in [
        json!({"grant":Uuid::nil()}),
        json!({"document":Uuid::nil()}),
        json!({"project":Uuid::new_v4()}),
        json!({"revision":Uuid::new_v4()}),
        json!({"width_px":63}),
        json!({"height_px":1537}),
        json!({"width_px":1536,"height_px":1024}),
        json!({"width_px":128.1}),
        json!({"filename":"x.png"}),
        json!({"view":"desktop"}),
        json!({"view":{"eye":[1,2,3],"up":[1,0,0],"path":"x"}}),
        json!({"view":{"eye":[1,2,3],"up":[-2,-4,-6]}}),
        json!({"view":{"eye":[1,2,3],"up":[0,0,0]}}),
        json!({"view":{"eye":[1e100,2,3],"up":[1,0,0]}}),
        json!({"crop":{"center_mm":[0,1,2],"width_mm":0}}),
        json!({"crop":{"center_mm":[0,1,2],"width_mm":4},"focus":{"mode":"fit","path":[Uuid::new_v4()]}}),
        json!({"section":{"normal":[0,0,0],"offset_mm":0}}),
        json!({"section":{"normal":[0,0,1],"offset_mm":1e8}}),
        json!({"section":{"normal":[0,0,1],"offset_mm":1,"save":true}}),
        json!({"focus":{"path":[],"mode":"highlight"}}),
        json!({"focus":{"path":[Uuid::nil()],"mode":"fit"}}),
        json!({"focus":{"path":"file","mode":"fit"}}),
        json!({"focus":{"path":vec![Uuid::new_v4();129],"mode":"isolate"}}),
        json!({"focus":{"body_step":Uuid::nil(),"mode":"isolate"}}),
        json!({"focus":{"path":[Uuid::new_v4()],"body_step":null,"mode":"fit"}}),
    ] {
        assert_eq!(parse(fields.clone()), Err(Error::Invalid), "{fields}");
    }
}

#[path = "../src/server/tools/render.rs"]
mod schemas;

#[test]
fn sheet_renders_use_the_model_image_limits_without_camera_or_file_options() {
    use desktop_mcp::policy::Tool;
    let (grant, document, sheet) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let args = json!({"grant":grant,"document":document,"sheet":sheet});
    for (fields, width, height) in [
        (json!({}), 800, 600),
        (json!({"width_px":1536}), 1536, 600),
        (json!({"height_px":64}), 800, 64),
        (json!({"width_px":64, "height_px":1536}), 64, 1536),
        (json!({"width_px":1024, "height_px":1024}), 1024, 1024),
    ] {
        let mut input = args.clone();
        input
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        let call = Call::parse("render_sheet", input).unwrap();
        assert_eq!(call.grant(), grant);
        assert!(!call.tool().writes());
        assert_eq!(call.edit(), None);
        let Tool::RenderSheet(request) = call.tool() else {
            panic!("expected a sheet request")
        };
        assert_eq!((request.document, request.sheet), (document, sheet));
        assert_eq!((request.width_px, request.height_px), (width, height));
    }
}

#[test]
fn sheet_render_rejects_missing_malformed_or_extra_fields() {
    let args = json!({"grant":Uuid::new_v4(),"document":Uuid::new_v4(),"sheet":Uuid::new_v4()});
    let invalid = |bad: Value| {
        assert_eq!(
            Call::parse("render_sheet", bad.clone()),
            Err(Error::Invalid),
            "{bad}"
        );
    };
    invalid(json!([args["grant"], args["document"], args["sheet"]]));
    for key in ["grant", "document", "sheet"] {
        let mut missing = args.clone();
        missing.as_object_mut().unwrap().remove(key);
        invalid(missing);
        for id in [
            json!(null),
            json!(Uuid::nil()),
            json!("sheet"),
            json!(1),
            json!(vec![1; 16]),
            json!({"id":Uuid::new_v4()}),
        ] {
            let mut bad = args.clone();
            bad[key] = id;
            invalid(bad);
        }
    }
    for key in ["width_px", "height_px"] {
        for size in [
            json!(null),
            json!(-1),
            json!(63),
            json!(1537),
            json!(u32::MAX),
            json!(u64::MAX),
            json!(100.5),
            json!("100"),
            json!(true),
        ] {
            let mut bad = args.clone();
            bad[key] = size;
            invalid(bad);
        }
    }
    for fields in [
        json!({"width_px":1024,"height_px":1025}),
        json!({"width_px":u32::MAX,"height_px":u32::MAX}),
        json!({"height_px":1536}),
        json!({"view":"front"}),
        json!({"tile":{"full_width_px":800,"full_height_px":600,"x_px":0,"y_px":0}}),
        json!({"filename":"sheet.png"}),
        json!({"path":"sheet.png"}),
        json!({"revision":Uuid::new_v4()}),
        json!({"request_id":Uuid::new_v4()}),
        json!({"tool":"request_export"}),
    ] {
        let mut bad = args.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        invalid(bad);
    }
}

#[test]
fn sheet_schema_advertises_only_the_bounded_read() {
    let tool = serde_json::to_value(schemas::sheet_schema()).unwrap();
    let model = serde_json::to_value(schemas::schema()).unwrap();
    assert_eq!(tool["name"], "render_sheet");
    assert_eq!(tool["annotations"]["readOnlyHint"], true);
    assert_eq!(tool["annotations"]["destructiveHint"], false);
    assert_eq!(tool["annotations"]["openWorldHint"], false);
    let schema = &tool["inputSchema"];
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["required"], json!(["grant", "document", "sheet"]));
    let fields = &schema["properties"];
    assert_eq!(fields.as_object().unwrap().len(), 5);
    for id in ["grant", "document", "sheet"] {
        assert_eq!(fields[id]["type"], "string");
        assert_eq!(fields[id]["format"], "uuid");
    }
    for side in ["width_px", "height_px"] {
        assert_eq!(fields[side], model["inputSchema"]["properties"][side]);
    }
    assert_eq!(schema["description"], model["inputSchema"]["description"]);
}
