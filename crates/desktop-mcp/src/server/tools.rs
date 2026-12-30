//! The English descriptions and wire names are part of the assistant protocol.

mod batch;
mod render;

use desktop_mcp::policy::ExportFormat;
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{json, Map, Value};
use texts::untranslated;

type EditorSchema = (&'static str, fn() -> Value);

// One source for the actions listed by batch and the guide's detailed schema.
const EDITORS: [EditorSchema; 4] = [
    ("sketch", design_commands::schema::sketch),
    ("part", design_commands::schema::part),
    ("assembly", design_commands::schema::assembly),
    ("drawing", design_commands::schema::drawing),
];

pub(super) fn operation_schema(guide: &str) -> Option<Value> {
    let (_, schema) = EDITORS.iter().find(|(name, _)| *name == guide)?;
    Some(schema())
}

fn tool(name: &'static str, description: &'static str, fields: &[&str], write: bool) -> Tool {
    let mut properties = Map::new();
    let mut required = Vec::new();
    let common = (name != "status").then_some("grant");
    let edit = write
        .then_some(["revision", "request_id"])
        .into_iter()
        .flatten();
    for field in common.into_iter().chain(fields.iter().copied()).chain(edit) {
        let schema = match field {
            "offset" => json!({"type":"integer","minimum":0,"maximum":1_000_000,"default":0,
                "description":untranslated("Use next_offset from the previous page.")}),
            "format" => json!({"type":"string","enum":ExportFormat::ALL}),
            "section" => {
                json!({"type":"string","enum":["steps","parameters","geometry","image","issues","comments","items","assembly","drawing"]})
            }
            "text" => json!({"type":"string","minLength":1,"maxLength":1024}),
            "name" => json!({"type":"string","minLength":1,"maxLength":80,
                "description":untranslated("Start with a letter or digit. Spaces, underscores, dots, hyphens and parentheses are allowed. End with a character other than a space or dot.")}),
            "kind" => json!({"type":"string","enum":["part","assembly","drawing"]}),
            "unit" => json!({"type":"string","enum":["mm","deg","scalar"]}),
            "value" => json!({"type":"number","minimum":-1_000_000,"maximum":1_000_000}),
            "width_mm" | "depth_mm" | "height_mm" | "distance_mm" => {
                json!({"type":"number","minimum":0.001,"maximum":1_000_000})
            }
            "grant" => json!({
                "type": "string", "format": "uuid",
                "description": untranslated("Use the grant from status on this connection.")
            }),
            "revision" => json!({
                "type": "string", "format": "uuid",
                "description": untranslated("Use the revision from the read or preview you reviewed. Read again after a write.")
            }),
            "request_id" => json!({
                "type": "string", "format": "uuid",
                "description": untranslated("Choose a fresh UUID. Reuse it only to retry the same write.")
            }),
            _ => json!({"type":"string","format":"uuid"}),
        };
        properties.insert(field.to_owned(), schema);
        if !matches!(field, "placement" | "offset") {
            required.push(field);
        }
    }
    let schema = json!({
        "type": "object", "properties": properties,
        "required": required, "additionalProperties": false
    });
    Tool::new(
        name,
        description,
        schema
            .as_object()
            .expect("tool schemas are objects")
            .clone(),
    )
    .with_annotations(
        ToolAnnotations::new()
            .read_only(!write && !matches!(name, "request_export" | "export_file"))
            .open_world(false)
            .destructive(matches!(name, "change_parameter" | "change_extrude")),
    )
}

pub fn catalog() -> Vec<Tool> {
    let extrude = &["document", "step", "distance_mm"];
    let parameter = &["document", "parameter", "value", "unit"];
    let mut tools = vec![
        tool(
            "status",
            untranslated("Get the matching connection label. After approval, get the grant, project, branch and access level."),
            &[],
            false,
        ),
        tool(
            "documents",
            untranslated("List document IDs, names and kinds on the approved branch. Read the revision before editing."),
            &["offset"],
            false,
        ),
        tool(
            "branches",
            untranslated("Identify the approved branch to review in History. Other branches are private."),
            &["offset"],
            false,
        ),
        tool(
            "history",
            untranslated("Read recent document changes on this branch, newest first."),
            &["offset"],
            false,
        ),
        tool(
            "inspect",
            untranslated("Read a document section. Use steps for Part features and editable_distance_mm, assembly for solved placements and joints, drawing for sheets and views, items for summaries, parameters for expressions, geometry for built sizes, image for an isometric PNG of the model, issues for rebuild errors and comments for threads and pins."),
            &["document","section","offset"],
            false,
        ),
        tool(
            "start_thread",
            untranslated("Start a design discussion on a Part or Assembly. Optionally pin it to an Assembly placement ID from items."),
            &["document","placement","text"],
            true,
        ),
        tool(
            "reply",
            untranslated("Answer an open thread by ID in this document."),
            &["document","thread","text"],
            true,
        ),
        tool(
            "preview_parameter",
            untranslated("Rebuild with a new literal Part parameter value in the original unit. Compare the result without saving."),
            parameter,
            false,
        ),
        tool(
            "change_parameter",
            untranslated("Replace a literal Part parameter with the reviewed value and rebuild. Use a current read or optional preview revision. Main access edits the original main branch directly."),
            parameter,
            true,
        ),
        tool(
            "preview_extrude",
            untranslated("Rebuild a simple one-sided Extrude without saving. Use a step ID with editable_distance_mm from inspect. Supply a positive distance in mm. Direction stays the same."),
            extrude,
            false,
        ),
        tool(
            "change_extrude",
            untranslated("Set the reviewed one-sided Extrude distance in mm. Use the step ID and current revision from inspection or optional preview. Main access edits the original main branch directly."),
            extrude,
            true,
        ),
        tool(
            "create_document",
            untranslated("Create an empty document at the project root without opening a tab. Choose an unused name. Read documents again before editing the returned document ID."),
            &["name","kind"],
            true,
        ),
        tool(
            "create_box",
            untranslated("Create a Part with an editable rectangular sketch and extrusion. Supply width (X), depth (Y) and height (Z) in mm."),
            &["name","width_mm","depth_mm","height_mm"],
            true,
        ),
        tool(
            "request_export",
            untranslated("Ask the designer in Assistants to approve one new file for the reviewed revision. Use STEP or a mesh in mm (STL, 3MF, OBJ) for a Part or Assembly, PDF for all sheets of a Drawing. No paths. Use the handle with export_file within five minutes."),
            &["document","format","revision"],
            false,
        ),
        tool(
            "export_file",
            untranslated("Deliver the approved file once. Pending means wait for approval and try the same handle. Exported returns the byte count, never the path or file contents."),
            &["handle"],
            false,
        ),
        render::schema(),
        render::sheet_schema(),
        super::discovery::schema(),
    ];
    tools.extend(batch::catalog());
    tools.iter_mut().for_each(super::compact::Summary::describe);
    tools
}
