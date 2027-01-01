//! The direct and staged tools accept the same ordered operations.
use desktop_mcp::policy::{MAX_OPERATIONS, MAX_REPLIES};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{json, Value};
use texts::untranslated;

fn tool(
    name: &'static str,
    description: &'static str,
    fields: Value,
    required: &[&str],
    write: bool,
) -> Tool {
    let mut schema = json!({"type":"object","additionalProperties":false,"required":required});
    schema["properties"] = fields;
    schema["properties"]["grant"] = id();
    schema["required"]
        .as_array_mut()
        .expect("required is an array")
        .push(json!("grant"));
    Tool::new(
        name,
        description,
        schema.as_object().expect("schema is an object").clone(),
    )
    .with_annotations(
        ToolAnnotations::new()
            .read_only(!write && name != "cancel_job")
            .destructive(write)
            .open_world(false),
    )
}

fn id() -> Value {
    json!({"type":"string","format":"uuid"})
}

fn geometry() -> Tool {
    let path = json!({"type":"array","maxItems":128,"items":id()});
    let pick = json!({"type":"object","additionalProperties":false,"required":["document","snapshot","id","kind","path"],
        "properties":{"snapshot":id(),"document":id(),"kind":{"enum":["face","edge","vertex","body","datum"]},"id":id(),"path":path}});
    let fields = json!({"document":id(),"inline_part":super::inline_part(),"path":path,"snapshot":id(),"sketch":id(),"step":id(),
        "offset":{"type":"integer","minimum":0,"maximum":1_000_000},
        "query":{"enum":["bodies","faces","edges","vertices","datums","regions","lost","dependencies","dependents","diagnostics","measure","properties"]},
        "filter":design_commands::schema::geometry_filter(),"first":pick,"second":pick});
    tool("geometry",untranslated("Inspect a model or a placed Part (path of placement IDs from the root). For regions include sketch. For dependents include step to list the active steps that build on it, also before you remove it. Narrow bodies, faces, edges or vertices with filter, so one edge takes one call. Pass snapshot and any next_offset as offset for more rows of the same query. For measure, pass snapshot and first, optionally second, using complete selections. For compact picks merge result.selection_base with each item.selection. For properties pass one body selection as first. Omit path when measuring."),fields,&["document","query"],false)
}

// Keep the envelope and all accepted field names in tools/list. Each guide
// gives the types, required fields and combinations for its own actions.
fn summary(mut operation: Value) -> Value {
    let edit = &mut operation["properties"]["edit"];
    let mut fields = json!({});
    let mut names = Vec::new();
    for variant in edit["oneOf"]
        .as_array()
        .expect("an editor lists its actions")
    {
        let properties = variant["properties"]
            .as_object()
            .expect("an action is an object");
        names.push(properties["action"]["const"].clone());
        for key in properties.keys() {
            fields[key] = json!({});
        }
    }
    fields["action"] = json!({"type":"string","enum":names});
    *edit = json!({"type":"object","required":["action"],"additionalProperties":false,"properties":fields});
    operation
}

pub(super) fn catalog() -> Vec<Tool> {
    let alias = json!({"type":"string","pattern":"^[a-zA-Z0-9_]{1,64}$"});
    let pick = json!({"type":"object","additionalProperties":false,"required":["document","snapshot","id","kind","path"],
        "properties":{"snapshot":id(),"document":id(),"kind":{"const":"step"},"id":id(),"path":{"type":"array","maxItems":0}}});
    let target = json!({"oneOf":[id(),pick,{"type":"object","additionalProperties":false,"required":["ref"],"properties":{"ref":alias}}]});
    let change = json!({"type":"object","additionalProperties":false,"required":["op","document","step","distance_mm"],
        "properties":{"op":{"const":"change_extrude"},"document":id(),"step":target,"distance_mm":{"type":"number","minimum":0.001,"maximum":1_000_000},"as":alias}});
    let mut choices = vec![change];
    choices.extend(super::EDITORS.map(|(_, schema)| summary(schema())));
    let operations =
        json!({"type":"array","minItems":1,"maxItems":MAX_OPERATIONS,"items":{"oneOf":choices}});
    let batch = json!({"revision":id(),"request_id":id(),"operations":operations,"preview":{"type":"boolean","default":false}});
    let mut stage = batch.clone();
    let replies = json!({"type":"array","maxItems":MAX_REPLIES,"items":{"type":"object","additionalProperties":false,
        "required":["document","thread","text"],"properties":{"document":id(),"thread":id(),"text":super::comment_text()}}});
    let mut batch = batch;
    batch["replies"] = replies.clone();
    stage["index"] = json!({"type":"integer","minimum":0,"maximum":MAX_OPERATIONS-1});
    let job = json!({"job":id()});
    vec![
        geometry(),
        tool("sketch",untranslated("Inspect a sketch step and its solver state. Read the next page with next_offset as offset."),json!({"document":id(),"inline_part":super::inline_part(),"sketch":id(),"offset":{"type":"integer","minimum":0,"maximum":1_000_000}}),&["document","sketch"],false),
        tool("drawing_items",untranslated("Find projected geometry for dimensions on a Drawing. For later pages pass the original snapshot and next_offset as offset."),json!({"document":id(),"snapshot":id(),"offset":{"type":"integer","minimum":0,"maximum":1_000_000}}),&["document"],false),
        tool("sample_motion",untranslated("Sample joint positions independently from the current Assembly. A pair check covers each sampled pose only."),json!({"document":id(),"motion":design_commands::schema::sample_motion()}),&["document","motion"],false),
        tool("snapshot",untranslated("Read a document's editable Extrude steps and scoped selections. Continue with snapshot and next_offset as offset. Optional lookup checks a past batch request UUID on this branch only."),json!({"document":id(),"snapshot":id(),"offset":{"type":"integer","minimum":0,"maximum":1_000_000},"lookup":id()}),&["document"],false),
        tool("batch",untranslated("Apply ordered edits as one change. Get one operation_schema from capabilities with guide (sketch, part, assembly or drawing) and action. Add relation for one sketch constraint. Use document UUIDs. Name outputs with as for a later ref in that document. Batch change_extrude separately. Use preview true for a trial, even with View, except for add_material, use_material, edit_material and delete_material. Put answers to the comments this work settles in replies, saved together with it. A slow edit answers with a running job, whose result job_result gives. The answer carries the revision for the next edit."),batch,&["revision","request_id","operations"],true),
        tool("stage_chunk",untranslated("Stage batch operations for five minutes. Get operation_schema from capabilities with guide and action. Start at index zero. Keep revision, request_id and preview unchanged across chunks and finalization."),stage,&["revision","request_id","index","operations"],true),
        tool("finalize_batch",untranslated("Start the staged batch with its exact chunk count. Commit on success unless preview was set. Check job_status and retrieve job_result."),json!({"revision":id(),"request_id":id(),"job":id(),"chunks":{"type":"integer","minimum":1,"maximum":MAX_OPERATIONS},"preview":{"type":"boolean","default":false},"replies":replies}),&["revision","request_id","job","chunks"],true),
        tool("job_status",untranslated("Check a staged batch or a slow call that became a job on this connection."),job.clone(),&["job"],false),
        tool("job_result",untranslated("Get a completed job's result. After a lost reply check snapshot with lookup on the same branch."),job.clone(),&["job"],false),
        tool("cancel_job",untranslated("Cancel a staged or running job and drop its operations. A completed change remains in History."),job,&["job"],false),
    ]
}
