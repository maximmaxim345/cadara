//! Read-only model images. The helper has no camera or filesystem access.
use desktop_mcp::policy::render::{MAX_PIXELS, MAX_SIDE};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::json;
use texts::untranslated;

pub(super) fn schema() -> Tool {
    let id = json!({"type":"string","format":"uuid"});
    let number = json!({"type":"number","minimum":-1_000_000,"maximum":1_000_000});
    let xyz = json!({"type":"array","items":number,"minItems":3,"maxItems":3});
    let camera = json!({"type":"object","additionalProperties":false,"required":["eye","up"],
        "description":untranslated("World XYZ directions toward the viewer and toward screen up. Use nonparallel vectors of length at least 0.000001."),
        "properties":{"eye":xyz,"up":xyz}});
    let crop = json!({"type":"object","additionalProperties":false,"required":["center_mm","width_mm"],
        "description":untranslated("Center on a world point and set the horizontal span. Height follows the pixel aspect. Omit to fit."),
        "properties":{"center_mm":xyz,"width_mm":{"type":"number","minimum":0.001,"maximum":1_000_000}}});
    let section = json!({"type":"object","additionalProperties":false,"required":["normal","offset_mm"],
        "description":untranslated("Cut closed solids. Keep points whose dot product with the unit normal is at most offset_mm. Flip keeps the other side. Look from the removed side to see caps."),
        "properties":{"normal":xyz,"offset_mm":number,"flip":{"type":"boolean","default":false},"hatch":{"type":"boolean","default":true}}});
    let focus = json!({"type":"object","additionalProperties":false,"required":["mode"],
        "description":untranslated("Use a placement path from inspect items, a unique Part body step from geometry bodies, or both for a placed body. Highlight in context, isolate alone, or fit and highlight in context. Fit excludes crop."),
        "anyOf":[{"required":["path"],"properties":{"path":{"minItems":1}}},{"required":["body_step"]}],
        "properties":{"path":{"type":"array","maxItems":128,"items":id},"body_step":id,"mode":{"enum":["highlight","isolate","fit"]}}});
    let input = json!({"type":"object","additionalProperties":false,"required":["grant","document"],
        "description":format!("{} {MAX_PIXELS}.",untranslated("Maximum total pixels")),
        "properties":{"grant":id,"document":id,
            "width_px":{"type":"integer","minimum":64,"maximum":MAX_SIDE,"default":800},
            "height_px":{"type":"integer","minimum":64,"maximum":MAX_SIDE,"default":600},
            "view":{"oneOf":[{"enum":["isometric","front","back","left","right","top","bottom"]},camera],"default":"isometric"},
            "crop":crop,"focus":focus,"section":section},
        "not":{"required":["crop","focus"],"properties":{"focus":{"properties":{"mode":{"const":"fit"}}}}}
    });
    Tool::new("render",untranslated("Render one model-only orthographic PNG of a Part or Assembly. Repeat for more views. Fit, crop, highlight or section without changing the app. Results include world axes and mm per pixel. Use geometry for measurements."),input.as_object().expect("the render schema is an object").clone())
        .with_annotations(ToolAnnotations::new().read_only(true).destructive(false).open_world(false))
}
