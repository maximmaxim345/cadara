//! Read-only model, sheet and sketch images. The helper has no camera or filesystem access.
use desktop_mcp::policy::render::{
    DEFAULT_HEIGHT_PX, DEFAULT_WIDTH_PX, MAX_CANVAS_SIDE, MAX_PIXELS, MAX_SIDE, MIN_SIDE,
};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{json, Value};
use texts::untranslated;

fn pixels(default: u32) -> Value {
    json!({"type":"integer","minimum":MIN_SIDE,"maximum":MAX_SIDE,"default":default})
}

/// The part a read is of, where the document is an assembly that models it.
pub(super) fn inline_part() -> Value {
    json!({"type":"string","format":"uuid","not":{"const":uuid::Uuid::nil()},
        "description":untranslated("A part modeled in this Assembly, from inspect assembly. Reads it like a Part. Omit for the document itself.")})
}

pub(super) fn schema() -> Tool {
    let id = json!({"type":"string","format":"uuid"});
    let number = json!({"type":"number","minimum":-1_000_000,"maximum":1_000_000});
    let xyz = json!({"type":"array","items":number,"minItems":3,"maxItems":3});
    let camera = json!({"type":"object","additionalProperties":false,"required":["eye","up"],
        "description":untranslated("World XYZ directions toward the viewer and toward screen up. Use nonparallel vectors of length at least 0.000001."),
        "properties":{"eye":xyz,"up":xyz}});
    let onto = json!({"type":"object","additionalProperties":false,"required":["image"],
        "description":untranslated("Look straight onto the reference image of this step, with the image as it is stored in the file. A phone photo can lie on its side."),
        "properties":{"image":{"type":"string","format":"uuid","not":{"const":uuid::Uuid::nil()}}}});
    let crop = json!({"type":"object","additionalProperties":false,"required":["center_mm","width_mm"],
        "description":untranslated("Center on a world point and set the horizontal span. Height follows the pixel aspect. Omit to fit."),
        "properties":{"center_mm":xyz,"width_mm":{"type":"number","minimum":0.001,"maximum":1_000_000}}});
    let side = json!({"type":"integer","minimum":MIN_SIDE,"maximum":MAX_CANVAS_SIDE});
    let offset = json!({"type":"integer","minimum":0,"maximum":MAX_CANVAS_SIDE - MIN_SIDE});
    let tile = json!({"type":"object","additionalProperties":false,
        "required":["full_width_px","full_height_px","x_px","y_px"],
        "description":untranslated("Fit or crop the full canvas. Return width_px by height_px pixels starting at (x_px, y_px) from its top left, entirely inside it. Combine only tiles from the same grant, document, revision and view settings."),
        "properties":{"full_width_px":side,"full_height_px":side,"x_px":offset,"y_px":offset}});
    let section = json!({"type":"object","additionalProperties":false,"required":["normal","offset_mm"],
        "description":untranslated("Cut closed solids. Keep points whose dot product with the unit normal is at most offset_mm. Flip keeps the other side. Look from the removed side to see caps."),
        "properties":{"normal":xyz,"offset_mm":number,"flip":{"type":"boolean","default":false},"hatch":{"type":"boolean","default":true}}});
    let focus = json!({"type":"object","additionalProperties":false,"required":["mode"],
        "description":untranslated("Use a placement path from inspect items, a unique Part body step from geometry bodies, or both for a placed body. Highlight in context, isolate alone, or fit and highlight in context. Fit excludes crop."),
        "anyOf":[{"required":["path"],"properties":{"path":{"minItems":1}}},{"required":["body_step"]}],
        "properties":{"path":{"type":"array","maxItems":128,"items":id},"body_step":id,"mode":{"enum":["highlight","isolate","fit"]}}});
    let input = json!({"type":"object","additionalProperties":false,"required":["grant","document"],
        "description":format!("{} {MAX_PIXELS}.",untranslated("Maximum pixels per PNG")),
        "properties":{"grant":id,"document":id,"inline_part":inline_part(),
            "width_px":pixels(DEFAULT_WIDTH_PX),
            "height_px":pixels(DEFAULT_HEIGHT_PX),
            "view":{"oneOf":[{"enum":["isometric","front","back","left","right","top","bottom"]},camera,onto],"default":"isometric"},
            "explosion":{"type":"string","format":"uuid","not":{"const":uuid::Uuid::nil()},
                "description":untranslated("Saved exploded view ID from inspect assembly. Shows the final positions without trail lines. Omit for assembled positions. Measurements stay assembled.")},
            "crop":crop,"tile":tile,"focus":focus,"section":section,
            "images":{"enum":["shown","over","outlines","none"],"default":"shown",
                "description":untranslated("Reference images of a Part that the person shows in the app. shown lets bodies hide them as in the app, over lays them half transparent over the bodies, outlines draws the edges of the bodies on top of them.")}},
        "not":{"required":["crop","focus"],"properties":{"focus":{"properties":{"mode":{"const":"fit"}}}}}
    });
    Tool::new("render",untranslated("Render one model-only orthographic PNG of a Part or Assembly. Repeat for more views or tiles. Fit, crop, highlight or section without changing the app. Results include world axes and mm per pixel. Use geometry for measurements."),input.as_object().expect("the render schema is an object").clone())
        .with_annotations(ToolAnnotations::new().read_only(true).destructive(false).open_world(false))
}

fn flat_image(name: &'static str, target: &str, description: &'static str) -> Tool {
    let id = json!({"type":"string","format":"uuid","not":{"const":uuid::Uuid::nil()}});
    let input = json!({
        "type":"object","additionalProperties":false,"required":["grant","document",target],
        "description":format!("{} {MAX_PIXELS}.",untranslated("Maximum pixels per PNG")),
        "properties":{"grant":id,"document":id,(target):id,
            "width_px":pixels(DEFAULT_WIDTH_PX),"height_px":pixels(DEFAULT_HEIGHT_PX)}
    });
    Tool::new(
        name,
        description,
        input
            .as_object()
            .expect("the image schema is an object")
            .clone(),
    )
    .with_annotations(
        ToolAnnotations::new()
            .read_only(true)
            .destructive(false)
            .open_world(false),
    )
}

pub(super) fn sheet_schema() -> Tool {
    flat_image(
        "render_sheet",
        "sheet",
        untranslated("Render one Drawing sheet as a PNG. Use the document and sheet IDs from inspect drawing. No file is saved."),
    )
}

pub(super) fn sketch_schema() -> Tool {
    let mut tool = flat_image(
        "render_sketch",
        "sketch",
        untranslated("Render a Part sketch as a PNG in its local XY plane. Use the sketch step ID from inspect steps. No file is saved."),
    );
    let fields = std::sync::Arc::make_mut(&mut tool.input_schema);
    fields["properties"]["inline_part"] = inline_part();
    tool
}
