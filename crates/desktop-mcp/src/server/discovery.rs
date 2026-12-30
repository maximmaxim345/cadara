//! Static help is available before approval. It has no client or window handle.

mod query;

use std::sync::LazyLock;

use desktop_mcp::policy::PAGE_SIZE;
use query::{Query, CONSTRAIN, SKETCH};
use rmcp::model::{CallToolResult, Tool, ToolAnnotations};
use serde::Deserialize;
use serde_json::{json, Value};
use texts::untranslated;

pub const NAME: &str = "capabilities";
const VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    name: String,
    steps: Vec<String>,
    actions: Vec<Value>,
}

static GROUPS: LazyLock<Vec<Group>> = LazyLock::new(|| {
    [
        include_str!("../../catalog/project.json"),
        include_str!("../../catalog/inspection.json"),
        include_str!("../../catalog/sketch.json"),
        include_str!("../../catalog/part.json"),
        include_str!("../../catalog/assembly.json"),
        include_str!("../../catalog/drawing.json"),
        include_str!("../../catalog/files.json"),
    ]
    .map(|source| {
        let mut group: Group =
            serde_json::from_str(source).expect("the bundled capability groups are tested");
        group.actions.iter_mut().for_each(serve);
        group
    })
    .into()
});

/// A row that names editor commands is one a client reaches with a batch. The
/// names tie the row to the commands in the tests. Clients read them from the
/// operation schemas.
fn serve(row: &mut Value) {
    let Some(row) = row.as_object_mut() else {
        return;
    };
    if row.remove("commands").is_some() {
        row.insert("tool".into(), json!("batch"));
        row.insert("requires".into(), json!("write"));
    }
}

fn names() -> Vec<&'static str> {
    GROUPS.iter().map(|g| g.name.as_str()).collect()
}

fn find(name: &str) -> Option<&'static Group> {
    GROUPS.iter().find(|g| g.name == name)
}

fn action_schema(guide: &str, action: &str) -> Option<Value> {
    let mut schema = super::tools::operation_schema(guide)?;
    let variants = schema["properties"]["edit"]["oneOf"].as_array_mut()?;
    variants.retain(|v| v["properties"]["action"]["const"] == action);
    (variants.len() == 1).then_some(schema)
}

fn relation_variants(schema: &mut Value) -> Option<&mut Vec<Value>> {
    schema["properties"]["edit"]["oneOf"][0]["properties"]["relation"]["oneOf"].as_array_mut()
}

pub fn schema() -> Tool {
    let groups = names();
    let mut constraint = action_schema(SKETCH, CONSTRAIN).expect("the sketch editor has constrain");
    let kinds = relation_variants(&mut constraint)
        .expect("constrain lists the supported relations")
        .iter()
        .map(|r| &r["properties"]["kind"]["const"])
        .collect::<Vec<_>>();
    let input = json!({
        "type":"object", "additionalProperties": false,
        "properties":{
            "group":{"type":"string","enum":groups},
            "offset":{"type":"integer","minimum":0,"maximum":1_000_000},
            "guide":{"type":"string","enum":groups},
            "action":{"type":"string","pattern":"^[a-z][a-z0-9_]*$","maxLength":64},
            "relation":{"type":"string","enum":kinds},
            "tool":{"type":"string","pattern":"^[a-z][a-z0-9_]*$","maxLength":64}
        },
        "oneOf":[
            {"maxProperties":0},
            {"required":["group"],"propertyNames":{"enum":["group","offset"]}},
            {"required":["guide"],"maxProperties":1},
            {"required":["guide","action"],"maxProperties":2},
            {"required":["guide","action","relation"],"maxProperties":3,
                "properties":{"guide":{"const":SKETCH},"action":{"const":CONSTRAIN}}},
            {"required":["tool"],"maxProperties":1}
        ]
    });
    Tool::new(
        NAME,
        untranslated(r#"Static help. Use {} for groups, group with optional offset for actions and gaps, guide for steps and schemas, guide with action for one edit schema, or tool for its schema. For one constraint use {"guide":"sketch","action":"constrain","relation":"tangent"}. Call status for current access."#),
        input.as_object().expect("the input schema is an object").clone(),
    ).with_annotations(ToolAnnotations::new().read_only(true).destructive(false).open_world(false))
}

fn lookup(query: Query, catalog: &[Tool]) -> Option<Value> {
    Some(match query {
        Query::Overview => json!({
            "version":VERSION, "scope":"static", "groups":names(), "guides":names(),
            "tools":catalog.iter().map(|t| t.name.as_ref()).collect::<Vec<_>>(),
            "page_size":PAGE_SIZE,
            "access":{
                "static":[], "connection":[],
                "read":["view","own","main"], "write":["own","main"],
                "export":["view","own","main"]
            },
            "next":untranslated("Use guide with a group name. Only supported or partial actions have tools. Check status for the current grant. A preview is optional.")
        }),
        Query::Action { guide, action } => json!({
            "version":VERSION,"guide":guide,"action":action,"operation_schema":action_schema(&guide,&action)?
        }),
        Query::Relation(relation) => {
            let mut schema = action_schema(SKETCH, CONSTRAIN)?;
            let variants = relation_variants(&mut schema)?;
            variants.retain(|r| r["properties"]["kind"]["const"] == relation);
            if variants.len() != 1 {
                return None;
            }
            json!({"version":VERSION,"guide":SKETCH,"action":CONSTRAIN,"relation":relation,"operation_schema":schema})
        }
        Query::Guide(name) => {
            let mut guide = json!({"version":VERSION,"guide":name,"steps":find(&name)?.steps});
            if let Some(schema) = super::tools::operation_schema(&name) {
                guide["operation_schema"] = schema;
            }
            guide
        }
        Query::Tool(name) => json!({
            "version":VERSION, "tool": catalog.iter().find(|t| t.name == name)?
        }),
        Query::Group { group, offset } => {
            let actions = &find(&group)?.actions;
            let start = offset.min(actions.len());
            let end = (start + PAGE_SIZE).min(actions.len());
            json!({
                "version":VERSION,"group":group,"items":&actions[start..end],
                "next_offset":(end < actions.len()).then_some(end)
            })
        }
    })
}

pub fn describe(arguments: Value, catalog: &[Tool]) -> CallToolResult {
    let relation = arguments.get("relation").is_some();
    let Some(query) = query::parse(arguments) else {
        let next = if relation {
            untranslated("Send only guide sketch, action constrain and a relation name such as tangent. Use the relation object in the edit.")
        } else {
            untranslated("Use {} or one of group, guide or tool. Only group accepts offset. Only guide accepts action.")
        };
        return CallToolResult::structured_error(json!({
            "version":VERSION,"code":"invalid","error":untranslated("Invalid capabilities request."),
            "next":next
        }));
    };
    if let Some(mut result) = lookup(query, catalog) {
        if let Some(schema) = result.get_mut("operation_schema") {
            design_commands::schema::share_targets(schema);
        }
        return CallToolResult::structured(result);
    }
    let (error, next) = if relation {
        (
            untranslated("Unknown sketch relation."),
            untranslated("Use a relation name listed in the capabilities tool schema."),
        )
    } else {
        (
            untranslated("Unknown group, guide or tool."),
            untranslated("Call capabilities with {} and use a listed name."),
        )
    };
    CallToolResult::structured_error(json!({
        "version":VERSION,"code":"unsupported","error":error,"next":next
    }))
}
