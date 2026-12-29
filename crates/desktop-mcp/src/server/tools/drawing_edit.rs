//! One closed operation in the batch schema. Coordinates are paper millimeters.
use serde_json::{json, Value};

fn action(name: &str, fields: Value, required: &[&str]) -> Value {
    let mut schema = json!({"type":"object","additionalProperties":false,"required":required});
    schema["properties"] = fields;
    schema["properties"]["action"] = json!({"const":name});
    let keys = schema["required"]
        .as_array_mut()
        .expect("required is an array");
    keys.push(json!("action"));
    if name != "start_sheet" {
        keys.push(json!("sheet"));
        schema["properties"]["sheet"] = target();
    }
    schema
}

fn uuid() -> Value {
    json!({"type":"string","format":"uuid"})
}

fn alias() -> Value {
    json!({"type":"string","pattern":"^[a-zA-Z0-9_]{1,64}$"})
}

fn target() -> Value {
    json!({"oneOf":[uuid(),{"type":"object","additionalProperties":false,"required":["ref"],"properties":{"ref":alias()}}]})
}

pub fn schema() -> Value {
    let point = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":0,"maximum":5000}});
    let scale = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":1000}});
    let side = json!({"enum":["right","above","left","below"]});
    let direction = json!({"enum":["front","back","left","right","top","bottom","iso"]});
    let gap = json!({"type":"number","minimum":0,"maximum":5000});
    let length = json!({"type":"number","minimum":50,"maximum":5000});
    let paper = json!({"oneOf":[{"enum":["a4","a3","a2","a1","a0","ansi_a","ansi_b","ansi_c","ansi_d","ansi_e"]},
        {"type":"object","additionalProperties":false,"required":["width_mm","height_mm"],"properties":{"width_mm":length,"height_mm":length}}]});
    let text = json!({"type":"string","minLength":1,"maxLength":8192,"pattern":"^[^\\n]*(\\n[^\\n]*){0,7}$"});
    let flag = json!({"type":"boolean"});
    let kinds = json!({"enum":["aligned","horizontal","vertical","diameter","radius","angle"]});
    let decimals = json!({"enum":[0,1,2,3,4,"auto"]});
    let picks = json!({"type":"array","minItems":1,"maxItems":2,"uniqueItems":true,
        "items":{"type":"object","additionalProperties":false,
          "required":["snapshot","document","kind","id","path"],
          "properties":{"snapshot":uuid(),"document":uuid(),"kind":{"const":"drawing_item"},
            "id":uuid(),"path":{"type":"array","maxItems":64,"items":uuid()}}}});
    let edits = vec![
        action(
            "set_sheet",
            json!({"paper":paper,"landscape":flag,"scale":scale,"projection_angle":{"enum":["first","third"]},"length_unit":{"enum":["mm","inch"]}}),
            &[],
        ),
        action(
            "set_title",
            json!({"field":{"enum":["title","number","author","date","material"]},"text":{"type":"string","maxLength":100}}),
            &["field", "text"],
        ),
        action("add_note", json!({"text":text,"at_mm":point}), &["text"]),
        action(
            "edit_note",
            json!({"note":target(),"text":text,"at_mm":point}),
            &["note"],
        ),
        action("delete_note", json!({"note":target()}), &["note"]),
        action(
            "add_dimension",
            json!({"view":target(),"picks":picks,"decimals":decimals,"kind":kinds,"at_mm":point}),
            &["view", "picks"],
        ),
        action(
            "repick_dimension",
            json!({"dimension":target(),"picks":picks,"kind":kinds}),
            &["dimension", "picks"],
        ),
        action(
            "edit_dimension",
            json!({"dimension":target(),"decimals":decimals,"at_mm":point,"kind":kinds}),
            &["dimension"],
        ),
        action(
            "confirm_dimension",
            json!({"dimension":target()}),
            &["dimension"],
        ),
        action(
            "delete_dimension",
            json!({"dimension":target()}),
            &["dimension"],
        ),
        action(
            "start_sheet",
            json!({"source_document":uuid(),"direction":direction}),
            &["source_document", "direction"],
        ),
        action(
            "add_base",
            json!({"source_document":uuid(),"direction":direction,"at_mm":point}),
            &["source_document", "direction", "at_mm"],
        ),
        action(
            "add_side",
            json!({"parent":target(),"side":side,"gap_mm":gap}),
            &["parent", "side"],
        ),
        action(
            "edit_view",
            json!({"view":target(),"source_document":uuid(),"direction":direction,"at_mm":point,"explosion":{"oneOf":[uuid(),{"const":"assembled"}]},"side":side,"gap_mm":gap,"scale":{"oneOf":[scale,{"const":"inherit"}]},"hidden":flag,"tangent":flag,"centers":flag}),
            &["view"],
        ),
        action("delete_view", json!({"view":target()}), &["view"]),
    ];
    json!({"type":"object","additionalProperties":false,"required":["op","document","edit"],
        "properties":{"op":{"const":"drawing_edit"},"document":uuid(),"edit":{"oneOf":edits},"as":alias()}})
}
