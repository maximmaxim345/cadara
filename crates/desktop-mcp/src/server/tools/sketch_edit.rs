//! Schema fragments shared by the Part and Sketch editors.
use serde_json::{json, Value};

fn alias() -> Value {
    json!({"type":"string","pattern":"^[a-zA-Z0-9_]{1,64}$"})
}
fn id() -> Value {
    json!({"type":"string","format":"uuid"})
}

pub(super) fn target() -> Value {
    json!({"oneOf":[id(),{"type":"object","additionalProperties":false,"required":["ref"],"properties":{"ref":alias()}}]})
}

pub(super) fn coordinate() -> Value {
    json!({"type":"number","minimum":-1_000_000,"maximum":1_000_000})
}
pub(super) fn length() -> Value {
    json!({"type":"number","minimum":0.001,"maximum":1_000_000})
}
pub(super) fn xy() -> Value {
    json!({"type":"array","minItems":2,"maxItems":2,"items":coordinate()})
}
pub(super) fn plane() -> Value {
    json!({"enum":["xy","xz","yz"]})
}
pub(super) fn text() -> Value {
    json!({"type":"string","minLength":1,"maxLength":1024})
}

fn tagged(tag: &str, name: &str, mut fields: Value, optional: &[&str]) -> Value {
    fields[tag] = json!({"const":name});
    let required = fields
        .as_object()
        .expect("fields is an object")
        .keys()
        .filter(|k| !optional.contains(&k.as_str()))
        .collect::<Vec<_>>();
    json!({"type":"object","additionalProperties":false,"required":required,"properties":fields})
}

pub(super) fn action(name: &str, fields: Value, optional: &[&str]) -> Value {
    tagged("action", name, fields, optional)
}

pub(super) fn operation(name: &str, actions: &[Value]) -> Value {
    tagged(
        "op",
        name,
        json!({"document":id(),"as":alias(),"edit":{"oneOf":actions}}),
        &["as"],
    )
}

fn relation() -> Value {
    let mut variants = Vec::new();
    let mut add = |name, fields| variants.push(tagged("kind", name, fields, &[]));
    for name in ["horizontal", "vertical"] {
        add(name, json!({"line":target()}));
    }
    for name in [
        "coincident",
        "parallel",
        "perpendicular",
        "equal_length",
        "equal_radius",
        "concentric",
        "collinear",
    ] {
        add(name, json!({"a":target(),"b":target()}));
    }
    add("midpoint", json!({"point":target(),"line":target()}));
    add(
        "point_on_entity",
        json!({"point":target(),"entity":target()}),
    );
    add("fix", json!({"geometry":target()}));
    add(
        "distance",
        json!({"a":target(),"b":target(),"axis":{"enum":["aligned","horizontal","vertical"]},"distance_mm":length()}),
    );
    add(
        "point_line_distance",
        json!({"point":target(),"line":target(),"distance_mm":length()}),
    );
    add("radius", json!({"entity":target(),"radius_mm":length()}));
    add(
        "angle",
        json!({"a":target(),"b":target(),"angle_deg":{"type":"number","minimum":-180,"maximum":180},"reversed":{"type":"boolean"}}),
    );
    json!({"oneOf":variants})
}

pub(super) fn schema() -> Value {
    let unit = json!({"enum":["mm","deg"]});
    let mut variants = vec![action(
        "create",
        json!({"name":text(),"plane":plane(),"offset_mm":coordinate()}),
        &["offset_mm"],
    )];
    let mut add = |name, mut fields: Value, optional: &[&str]| {
        fields["sketch"] = target();
        variants.push(action(name, fields, optional));
    };
    add(
        "dimension",
        json!({"constraint":target(),"value":length(),"unit":unit,"replace_expression":{"type":"boolean"}}),
        &["replace_expression"],
    );
    add(
        "expression",
        json!({"constraint":target(),"unit":unit,"expression":text()}),
        &[],
    );
    add(
        "point",
        json!({"xy_mm":xy(),"fixed":{"type":"boolean"}}),
        &["fixed"],
    );
    add("line", json!({"start":target(),"end":target()}), &[]);
    add(
        "circle",
        json!({"center":target(),"radius_mm":length()}),
        &[],
    );
    add(
        "arc",
        json!({"center":target(),"start":target(),"end":target()}),
        &[],
    );
    add(
        "ellipse",
        json!({"center":target(),"major":target(),"minor_mm":length()}),
        &[],
    );
    add(
        "construction",
        json!({"entity":target(),"construction":{"type":"boolean"}}),
        &[],
    );
    for name in ["keep", "remove_constraint"] {
        add(name, json!({"constraint":target()}), &[]);
    }
    add("constrain", json!({"relation":relation()}), &[]);
    add(
        "place_dimension",
        json!({"constraint":target(),"along_mm":coordinate(),"across_mm":coordinate()}),
        &[],
    );
    add("plane", json!({"plane":plane()}), &[]);
    add("offset", json!({"offset_mm":coordinate()}), &[]);
    add("trim", json!({"entity":target(),"at_mm":xy()}), &[]);
    add(
        "extend",
        json!({"entity":target(),"endpoint":target()}),
        &[],
    );
    operation("sketch_edit", &variants)
}
