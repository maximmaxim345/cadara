//! Schema for the first batch operation and its bounded staged form.
use desktop_mcp::policy::MAX_OPERATIONS;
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
            .read_only(!write)
            .destructive(write)
            .open_world(false),
    )
}

fn id() -> Value {
    json!({"type":"string","format":"uuid"})
}

pub(super) fn catalog() -> Vec<Tool> {
    let alias = json!({"type":"string","pattern":"^[a-zA-Z0-9_]{1,64}$"});
    let pick = json!({"type":"object","additionalProperties":false,"required":["document","snapshot","id","kind","path"],
        "properties":{"snapshot":id(),"document":id(),"kind":{"const":"step"},"id":id(),"path":{"type":"array","maxItems":0}}});
    let target = json!({"oneOf":[id(),pick,{"type":"object","additionalProperties":false,"required":["ref"],"properties":{"ref":alias}}]});
    let change = json!({"type":"object","additionalProperties":false,"required":["op","document","step","distance_mm"],
        "properties":{"op":{"const":"change_extrude"},"document":id(),"step":target,"distance_mm":{"type":"number","minimum":0.001,"maximum":1_000_000},"as":alias}});
    let operations = json!({"type":"array","minItems":1,"maxItems":MAX_OPERATIONS,"items":change});
    let batch = json!({"revision":id(),"request_id":id(),"operations":operations,"preview":{"type":"boolean","default":false}});
    let mut stage = batch.clone();
    stage["index"] = json!({"type":"integer","minimum":0,"maximum":MAX_OPERATIONS-1});
    let job = json!({"job":id()});
    vec![
        tool("snapshot",untranslated("Read a document's editable Extrude steps and scoped selections. Continue with snapshot and next_offset as offset. Optional lookup checks a past batch request UUID on this branch."),json!({"document":id(),"snapshot":id(),"offset":{"type":"integer","minimum":0,"maximum":1_000_000},"lookup":id()}),&["document"],false),
        tool("batch",untranslated("Apply ordered literal Extrude changes once. Use preview true to discard a trial, also allowed for View. Use as to name the step for a later ref. Read again before another edit."),batch,&["revision","request_id","operations"],true),
        tool("stage_chunk",untranslated("Stage a bounded batch for five minutes. Start at index zero. Keep revision, request_id and preview unchanged across chunks and finalization."),stage,&["revision","request_id","index","operations"],true),
        tool("finalize_batch",untranslated("Start the staged batch with its exact chunk count. Commit on success unless preview was set. Check job_status and retrieve job_result."),json!({"revision":id(),"request_id":id(),"job":id(),"chunks":{"type":"integer","minimum":1,"maximum":MAX_OPERATIONS},"preview":{"type":"boolean","default":false}}),&["revision","request_id","job","chunks"],true),
        tool("job_status",untranslated("Check the staged job on this connection."),job.clone(),&["job"],false),
        tool("job_result",untranslated("Get a completed job's result. Check snapshot with lookup after a lost reply."),job.clone(),&["job"],false),
        tool("cancel_job",untranslated("Cancel a staged or running job. A completed change remains in History."),job,&["job"],false),
    ]
}
