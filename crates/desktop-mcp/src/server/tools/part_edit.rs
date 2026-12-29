//! Closed, typed Part operations accepted inside a batch.
use super::sketch_edit::{action, coordinate, length, operation, plane, target, text, xy};
use desktop_mcp::policy::part_edit::Field;
use serde_json::{json, Value};

pub(super) fn schema() -> Value {
    let mode = json!({"enum":["add","subtract","new_body"]});
    let field = json!({"enum":Field::ALL});
    let unit = json!({"enum":["mm","deg","scalar","count","percent","turns"]});
    let boolean = json!({"type":"boolean"});
    operation(
        "part_edit",
        &[
            action(
                "extrude",
                json!({"name":text(),"sketch":target(),"mode":mode,"depth_mm":coordinate(),"symmetric":boolean,"taper_deg":{"type":"number","exclusiveMinimum":-90,"exclusiveMaximum":90}}),
                &["symmetric", "taper_deg"],
            ),
            action(
                "revolve",
                json!({"name":text(),"sketch":target(),"mode":mode,"axis":{"enum":["x","y","z"]},"angle_deg":{"type":"number","minimum":-360,"maximum":360},"symmetric":boolean}),
                &["symmetric"],
            ),
            action(
                "through_hole",
                json!({"name":text(),"plane":plane(),"centers_mm":{"type":"array","minItems":1,"maxItems":64,"items":xy()},"diameter_mm":length()}),
                &[],
            ),
            action(
                "number",
                json!({"step":target(),"field":field,"unit":unit,"value":coordinate(),"replace_expression":boolean}),
                &["replace_expression"],
            ),
            action(
                "expression",
                json!({"step":target(),"field":field,"unit":unit,"expression":text()}),
                &[],
            ),
            action("rename", json!({"step":target(),"name":text()}), &[]),
            action(
                "suppress",
                json!({"step":target(),"suppressed":boolean}),
                &[],
            ),
            action("remove", json!({"step":target()}), &[]),
            action(
                "reorder",
                json!({"step":target(),"before":target()}),
                &["before"],
            ),
            action(
                "group",
                json!({"steps":{"type":"array","minItems":1,"maxItems":256,"items":target()},"name":text()}),
                &[],
            ),
            action("ungroup", json!({"folder":target()}), &[]),
            action(
                "rename_folder",
                json!({"folder":target(),"name":text()}),
                &[],
            ),
            action(
                "add_parameter",
                json!({"name":text(),"expression":text()}),
                &[],
            ),
            action(
                "edit_parameter",
                json!({"parameter":target(),"expression":text()}),
                &[],
            ),
            action(
                "rename_parameter",
                json!({"parameter":target(),"name":text()}),
                &[],
            ),
            action("remove_parameter", json!({"parameter":target()}), &[]),
        ],
    )
}
