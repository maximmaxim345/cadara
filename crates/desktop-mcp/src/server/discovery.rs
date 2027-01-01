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
/// How long the workflow and the schema of a guide may be. A reply holds them twice, once escaped,
/// and has to stay within 64 KiB.
const MAX_GUIDE_BYTES: usize = 28_000;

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

/// A row that names editor commands is one a client reaches with a batch. They are the actions of
/// the guide, or of the one named before the dot.
fn serve(row: &mut Value) {
    let Some(row) = row.as_object_mut() else {
        return;
    };
    if let Some(commands) = row.remove("commands") {
        row.insert("actions".into(), commands);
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

/// The names of the actions of `guide`, none for one without an editor.
fn actions(guide: &str) -> Vec<Value> {
    let schema = super::tools::operation_schema(guide).unwrap_or_default();
    let variants = schema["properties"]["edit"]["oneOf"].as_array();
    let names = variants.into_iter().flatten();
    names
        .map(|v| v["properties"]["action"]["const"].clone())
        .collect()
}

fn shared(mut schema: Value) -> Value {
    design_commands::schema::share_targets(&mut schema);
    schema
}

/// The guide `name` whose `steps` come with the schema of its edits. While that is too long, its
/// longest action only names its inputs, and the client asks for that action.
fn guide(name: &str, steps: &[String]) -> Value {
    let mut guide = json!({"version":VERSION,"guide":name,"steps":steps});
    let Some(mut schema) = super::tools::operation_schema(name) else {
        return guide;
    };
    loop {
        guide["operation_schema"] = shared(schema.clone());
        if guide.to_string().len() <= MAX_GUIDE_BYTES {
            return guide;
        }
        let shared = guide["operation_schema"]["properties"]["edit"]["oneOf"].as_array();
        let lengths = shared.into_iter().flatten().map(|v| v.to_string().len());
        let variants = schema["properties"]["edit"]["oneOf"].as_array_mut();
        // Many inputs can make a shortened action longer than a whole one.
        let longest = variants
            .into_iter()
            .flatten()
            .zip(lengths)
            .filter_map(|(variant, length)| {
                let short = shorten(name, variant);
                (short.to_string().len() < length).then_some((variant, short, length))
            })
            .max_by_key(|(.., length)| *length);
        let Some((variant, short, _)) = longest else {
            return guide;
        };
        *variant = short;
    }
}

/// An action of the guide `guide` that only names its inputs.
fn shorten(guide: &str, variant: &Value) -> Value {
    let mut variant = variant.clone();
    let action = variant["properties"]["action"]["const"].clone();
    let action = action.as_str().unwrap_or_default();
    let ask = untranslated("Ask capabilities for the inputs with guide");
    let words = format!("{ask} {guide} {} {action}.", untranslated("and action"));
    variant["description"] = json!(words);
    let inputs = variant["properties"].as_object_mut();
    for (name, input) in inputs.into_iter().flatten() {
        if name != "action" {
            *input = json!({});
        }
    }
    variant
}

fn relation_variants(schema: &mut Value) -> Option<&mut Vec<Value>> {
    schema["properties"]["edit"]["oneOf"][0]["properties"]["relation"]["oneOf"].as_array_mut()
}

/// The relations `constrain` takes, `None` while it is reserved.
fn relations() -> Option<Vec<Value>> {
    let mut constraint = action_schema(SKETCH, CONSTRAIN)?;
    let variants = relation_variants(&mut constraint)?.iter();
    let kinds = variants.map(|r| r["properties"]["kind"]["const"].clone());
    Some(kinds.collect())
}

pub fn schema() -> Tool {
    let relations = relations();
    let input = query::input(&names(), relations.as_deref());
    let constraint = if relations.is_some() {
        untranslated(
            r#"For one constraint use {"guide":"sketch","action":"constrain","relation":"tangent"}. "#,
        )
    } else {
        ""
    };
    let queries = untranslated("Static help. Use {} for groups, group with optional offset for actions and gaps, guide for steps and schemas, guide with action for one edit schema, or tool for its schema.");
    let access = untranslated("Call status for current access.");
    Tool::new(
        NAME,
        format!("{queries} {constraint}{access}"),
        input
            .as_object()
            .expect("the input schema is an object")
            .clone(),
    )
    .with_annotations(
        ToolAnnotations::new()
            .read_only(true)
            .destructive(false)
            .open_world(false),
    )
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
            "version":VERSION,"guide":guide,"action":action,"operation_schema":shared(action_schema(&guide,&action)?)
        }),
        Query::Relation(relation) => {
            let mut schema = action_schema(SKETCH, CONSTRAIN)?;
            let variants = relation_variants(&mut schema)?;
            variants.retain(|r| r["properties"]["kind"]["const"] == relation);
            if variants.len() != 1 {
                return None;
            }
            json!({"version":VERSION,"guide":SKETCH,"action":CONSTRAIN,"relation":relation,"operation_schema":shared(schema)})
        }
        Query::Guide(name) => guide(&name, &find(&name)?.steps),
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
    let guide = arguments["guide"].as_str().and_then(find);
    let guide = guide.map(|guide| guide.name.as_str());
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
    if let Some(result) = lookup(query, catalog) {
        return CallToolResult::structured(result);
    }
    let (error, next) = if relation {
        (
            untranslated("Unknown sketch relation."),
            untranslated("Use a relation name listed in the capabilities tool schema."),
        )
    } else if let Some(guide) = guide {
        return CallToolResult::structured_error(json!({
            "version":VERSION,"code":"unsupported","guide":guide,"actions":actions(guide),
            "error":untranslated("This guide has no such action."),
            "next":untranslated("Use one of the listed actions, or call capabilities with this guide alone. The IDs of tasks in a group are no actions, their rows name them.")
        }));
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
