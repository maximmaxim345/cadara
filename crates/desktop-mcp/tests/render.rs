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
