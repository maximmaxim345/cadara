//! Optional summaries of successful window replies. Presentation never enters
//! the window's access checks, snapshot scope or record of an edit for retries.

use desktop_mcp::policy::Error;
use rmcp::model::Tool;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use texts::untranslated;

type Fields = Map<String, Value>;

#[derive(Clone, Copy)]
pub(super) enum Summary {
    Revision,
    Inspect,
    Sketch,
    Selections,
    Motion,
    Batch,
}

impl Summary {
    fn for_tool(name: &str) -> Option<Self> {
        Some(match name {
            "documents" => Self::Revision,
            "inspect" => Self::Inspect,
            "sketch" => Self::Sketch,
            "geometry" | "drawing_items" | "snapshot" => Self::Selections,
            "sample_motion" => Self::Motion,
            "batch" | "job_result" => Self::Batch,
            _ => return None,
        })
    }

    const fn mode(self) -> &'static str {
        match self {
            Self::Revision => "revision",
            _ => "compact",
        }
    }

    pub(super) fn describe(tool: &mut Tool) {
        let Some(summary) = Self::for_tool(&tool.name) else {
            return;
        };
        let description = match summary {
            Self::Revision => untranslated("Use revision for just the grant and current revision."),
            Self::Inspect => untranslated("Compact omits step dimensions, frames and title block details."),
            Self::Sketch => untranslated("Compact omits frame, axis IDs and label positions."),
            Self::Selections => untranslated("In compact pages merge result.selection_base with each item.selection before using the pick."),
            Self::Motion => untranslated("Compact keeps requested and reached values, pair checks and joint issues without poses."),
            Self::Batch => untranslated("Compact keeps IDs, aliases, diagnostics and motion checks without detailed joint states, poses and the values a preview repeats."),
        };
        Arc::make_mut(&mut tool.input_schema)["properties"]["detail"] = json!({
            "type":"string","enum":["full",summary.mode()],"default":"full","description":description
        });
    }

    pub(super) fn take(name: &str, arguments: &mut Fields) -> Result<Option<Self>, Error> {
        let Some(detail) = arguments.remove("detail") else {
            return Ok(None);
        };
        let summary = Self::for_tool(name).ok_or(Error::Invalid)?;
        match detail.as_str() {
            Some("full") => Ok(None),
            Some(mode) if mode == summary.mode() => Ok(Some(summary)),
            _ => Err(Error::Invalid),
        }
    }

    pub(super) fn apply(self, reply: &mut Value) {
        let Some(envelope) = reply.as_object_mut() else {
            return;
        };
        let Some(result) = envelope.get_mut("result").and_then(Value::as_object_mut) else {
            return;
        };
        // A slow call answers with the job it became, whose result comes later.
        if result.contains_key("job") {
            return;
        }
        match self {
            Self::Revision => {
                envelope.remove("result");
            }
            Self::Inspect => rows(result, "items").for_each(inspect),
            Self::Sketch => {
                omit(result, &["frame", "origin", "x_axis", "y_axis"]);
                for item in rows(result, "items") {
                    item.remove("label");
                    item.retain(|key, value| {
                        !value.is_null()
                            || !matches!(key.as_str(), "pattern" | "fillet" | "polygon")
                    });
                }
            }
            Self::Selections => selections(result),
            Self::Motion => rows(result, "samples").for_each(motion),
            Self::Batch => {
                for op in rows(result, "operations") {
                    motion(op);
                    if let Some(request) = op.get_mut("request").and_then(Value::as_object_mut) {
                        if let Some(edit) = request.get_mut("edit").and_then(Value::as_object_mut) {
                            edit.retain(|key, _| key == "action");
                        }
                    }
                    if op.contains_key("object") {
                        op.remove("sketch");
                    }
                }
            }
        }
    }
}

fn rows<'a>(fields: &'a mut Fields, key: &str) -> impl Iterator<Item = &'a mut Fields> {
    fields
        .get_mut(key)
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
}

fn omit(fields: &mut Fields, keys: &[&str]) {
    for key in keys {
        fields.remove(*key);
    }
}

fn inspect(item: &mut Fields) {
    // The items section can have a numeric dimension count under "dimensions".
    if item.contains_key("dimension_count") {
        item.remove("dimensions");
    }
    omit(
        item,
        &[
            "stored",
            "motion_frame",
            "frame",
            "saved_at_mm",
            "border_mm",
            "room_mm",
            "title_block_mm",
            "title_block",
        ],
    );
    for key in ["first", "second", "ball"] {
        if let Some(snap) = item.get_mut(key).and_then(Value::as_object_mut) {
            snap.remove("frame");
        }
    }
}

// Full selections stay in the window. Only lift fields identical across this
// page. In particular a drawing view can project several placement paths.
fn selections(result: &mut Fields) {
    let Some(items) = result.get_mut("items").and_then(Value::as_array_mut) else {
        return;
    };
    let Some(first) = items.first().and_then(|row| row["selection"].as_object()) else {
        return;
    };
    let mut base = Fields::new();
    for key in ["document", "snapshot", "kind", "path"] {
        if let Some(value) = first.get(key) {
            if items
                .iter()
                .all(|row| row["selection"].get(key) == Some(value))
            {
                base.insert(key.to_owned(), value.clone());
            }
        }
    }
    for item in items.iter_mut().filter_map(Value::as_object_mut) {
        if let Some(selection) = item.get_mut("selection").and_then(Value::as_object_mut) {
            selection.retain(|key, _| !base.contains_key(key));
        }
        if item.contains_key("geometry") {
            omit(item, &["step", "body_step", "neighbor_count"]);
            if item.contains_key("point_mm") {
                item.remove("centroid_mm");
            }
        }
    }
    result.insert("selection_base".into(), Value::Object(base));
}

fn motion(op: &mut Fields) {
    omit(op, &["solved_placements", "changed_ids"]);
    if let Some(joints) = op.get_mut("joints").and_then(Value::as_array_mut) {
        joints.retain(|j| {
            !j["error"].is_null()
                || j["snaps_found_by_position"]
                    .as_array()
                    .is_some_and(|s| !s.is_empty())
        });
        joints
            .iter_mut()
            .filter_map(Value::as_object_mut)
            .for_each(inspect);
        if joints.is_empty() {
            op.remove("joints");
        }
    }
}
