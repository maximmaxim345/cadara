#![cfg(not(target_arch = "wasm32"))]

use desktop_mcp::policy::{
    render::{Images, View},
    Call, Error, Tool,
};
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
fn reference_images_have_a_view_and_ways_to_lie_over_the_bodies() {
    let render = |fields: Value| {
        let call = parse(fields).unwrap();
        let Tool::Render(request) = call.tool() else {
            unreachable!()
        };
        request.clone()
    };
    assert_eq!(render(json!({})).images, Images::Shown);
    for (images, parsed) in [
        ("shown", Images::Shown),
        ("over", Images::Over),
        ("outlines", Images::Outlines),
        ("none", Images::None),
    ] {
        assert_eq!(render(json!({"images":images})).images, parsed);
    }
    let image = Uuid::new_v4();
    assert_eq!(
        render(json!({"view":{"image":image}})).view,
        View::Image { image }
    );
    for fields in [
        json!({"view":{"image":Uuid::nil()}}),
        json!({"view":{"image":image,"up":[0,0,1]}}),
        json!({"view":{"image":"photo.png"}}),
        json!({"images":"all"}),
        json!({"images":null}),
        // Only the app says what the person hides.
        json!({"hidden_images":[image]}),
    ] {
        assert_eq!(parse(fields.clone()), Err(Error::Invalid), "{fields}");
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
fn sheet_and_sketch_renders_use_the_same_defaults_and_image_limits() {
    let (grant, document, id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for (fields, width, height) in [
        (json!({}), 800, 600),
        (json!({"width_px":1536}), 1536, 600),
        (json!({"height_px":64}), 800, 64),
        (json!({"width_px":64, "height_px":1536}), 64, 1536),
        (json!({"width_px":1024, "height_px":1024}), 1024, 1024),
    ] {
        for (name, target) in [("render_sheet", "sheet"), ("render_sketch", "sketch")] {
            let mut input = fields.clone();
            input["grant"] = json!(grant);
            input["document"] = json!(document);
            input[target] = json!(id);
            let call = Call::parse(name, input).unwrap();
            assert_eq!(call.grant(), grant);
            assert!(!call.tool().writes());
            assert_eq!(call.edit(), None);
            let request = match call.tool() {
                Tool::RenderSheet(r) if target == "sheet" => {
                    (r.document, r.sheet, r.width_px, r.height_px)
                }
                Tool::RenderSketch(r) if target == "sketch" => {
                    (r.document, r.sketch, r.width_px, r.height_px)
                }
                _ => panic!("expected {name}"),
            };
            assert_eq!(request, (document, id, width, height));
        }
    }
}

#[test]
fn sheet_and_sketch_renders_reject_missing_malformed_or_extra_fields() {
    reject_invalid_image("render_sheet", "sheet");
    reject_invalid_image("render_sketch", "sketch");
}

fn reject_invalid_image(name: &str, target: &str) {
    let args = json!({"grant":Uuid::new_v4(),"document":Uuid::new_v4(),(target):Uuid::new_v4()});
    let invalid = |bad: Value| {
        assert_eq!(
            Call::parse(name, bad.clone()),
            Err(Error::Invalid),
            "{name} {bad}"
        );
    };
    invalid(json!([args["grant"], args["document"], args[target]]));
    for key in ["grant", "document", target] {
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
            json!({"ref":"profile"}),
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
            json!(100.0),
            json!(100.5),
            json!("100"),
            json!(true),
            json!([100]),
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
        json!({"sheet":Uuid::new_v4(),"sketch":Uuid::new_v4()}),
        json!({"role":"main"}),
        json!({"branch":"main"}),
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
fn sheet_and_sketch_schemas_advertise_only_the_bounded_read() {
    let model = serde_json::to_value(schemas::schema()).unwrap();
    for (tool, name, target) in [
        (schemas::sheet_schema(), "render_sheet", "sheet"),
        (schemas::sketch_schema(), "render_sketch", "sketch"),
    ] {
        let tool = serde_json::to_value(tool).unwrap();
        assert_eq!(tool["name"], name);
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_eq!(tool["annotations"]["destructiveHint"], false);
        assert_eq!(tool["annotations"]["openWorldHint"], false);
        let schema = &tool["inputSchema"];
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["required"], json!(["grant", "document", target]));
        let fields = &schema["properties"];
        // A sketch can also be one of a part modeled in an Assembly.
        let part = (name == "render_sketch").then_some("inline_part");
        let count = 5 + usize::from(part.is_some());
        assert_eq!(fields.as_object().unwrap().len(), count);
        for id in ["grant", "document", target].into_iter().chain(part) {
            assert_eq!(fields[id]["type"], "string");
            assert_eq!(fields[id]["format"], "uuid");
            assert_eq!(fields[id]["not"]["const"], json!(Uuid::nil()));
        }
        for side in ["width_px", "height_px"] {
            assert_eq!(fields[side], model["inputSchema"]["properties"][side]);
        }
        assert_eq!(schema["description"], model["inputSchema"]["description"]);
    }
}

#[test]
fn an_exploded_render_takes_only_a_saved_view_id() {
    let saved = Uuid::new_v4();
    let call = parse(json!({"explosion": saved, "view":"front"})).unwrap();
    assert!(!call.tool().writes());
    assert_eq!(call.edit(), None);
    let schema = serde_json::to_value(schemas::schema()).unwrap();
    assert_eq!(schema["annotations"]["readOnlyHint"], true);
    let field = &schema["inputSchema"]["properties"]["explosion"];
    assert_eq!(field["type"], "string");
    assert_eq!(field["format"], "uuid");
    assert_eq!(field["not"]["const"], json!(Uuid::nil()));
    for invalid in [
        json!(null),
        json!(Uuid::nil()),
        json!("assembled"),
        json!(vec![1; 16]),
        json!({"id": saved}),
        json!({"ref": "lift"}),
        json!([saved]),
    ] {
        assert_eq!(parse(json!({"explosion": invalid})), Err(Error::Invalid));
    }
}
