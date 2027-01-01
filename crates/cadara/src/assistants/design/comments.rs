//! Comments use the same fixed data and thread semantics as the Comments panel.

use super::{
    page, problem, text, Answer, AssemblyModule, DocumentView, Error, ModuleRegistry, Project, Tool,
};
use annotations::{annotations, write_change, AnnotationsChange, Comment, Pin, Target};
use desktop_mcp::policy::MAX_TEXT;
use modeling_module::ModelingModule;
use project::{DocumentId, ModuleId, ProjectView};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};
use texts::untranslated;
use uuid::Uuid;

/// The comments of `doc`, a long one in as many rows as its text takes.
pub(super) fn read(doc: &DocumentView<'_>, offset: usize) -> Value {
    let threads = annotations(doc.project, doc.id)
        .into_iter()
        .flat_map(annotations::Annotations::threads);
    let rows = threads.flat_map(|(number, thread)| {
        let pin = match &thread.pin.on {
            Target::Whole => json!({"kind": "document"}),
            Target::Placement(id) => json!({"kind": "placement", "placement": id}),
            Target::Item {
                instance, on, at, ..
            } => json!({
                "kind": on.name.kind, "placement": instance,
                "step": on.name.step, "local_point_mm": at
            }),
        };
        let shown = thread.comments.iter().filter(|c| !c.deleted);
        shown.flat_map(move |c| {
            let row = json!({
                "thread": thread.id, "number": number, "resolved": thread.is_resolved(),
                "pin": pin, "comment": c.id, "text": text(&c.text), "edited": c.edited,
                "by_this_assistant": c.by == doc.project.user()
            });
            let starts = c.text.char_indices().step_by(MAX_TEXT);
            let starts: Vec<usize> = starts.map(|(at, _)| at).collect();
            let parts = starts.len();
            if parts < 2 {
                return vec![row];
            }
            let parted = starts.into_iter().enumerate().map(|(index, at)| {
                let mut row = row.clone();
                row["text"] = json!(text(&c.text[at..]));
                row["part"] = json!(index + 1);
                row["parts"] = json!(parts);
                row
            });
            parted.collect()
        })
    });
    page(offset, rows)
}

fn signed(project: &Project, words: &str) -> Result<Comment, Error> {
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Failed)?;
    let at = u64::try_from(at.as_millis()).map_err(|_| Error::Failed)?;
    Ok(Comment::new(project.user(), at, words.to_owned()))
}

/// Refuses a `thread` of `document` that takes no reply.
pub fn check_thread(view: &ProjectView, document: DocumentId, thread: Uuid) -> Result<(), Error> {
    annotations(view, document)
        .and_then(|a| a.thread(thread))
        .is_some_and(|thread| thread.is_shown() && !thread.is_resolved())
        .then_some(())
        .ok_or_else(|| {
            problem(untranslated(
                "Thread missing or resolved. Inspect comments for an open thread.",
            ))
        })
}

/// Answers the open `thread` of `document` as the user of `project`.
pub fn answer(
    project: &mut Project,
    reg: &ModuleRegistry,
    document: DocumentId,
    thread: Uuid,
    words: &str,
) -> Result<(), Error> {
    let comment = signed(project, words)?;
    let change = AnnotationsChange::Answer { thread, comment };
    write_change(project, reg, document, change).map_err(|_| Error::Failed)
}

pub(super) fn write(
    project: &mut Project,
    reg: &ModuleRegistry,
    doc: &DocumentView<'_>,
    tool: &Tool,
) -> Answer {
    if doc.kind() != Some(ModuleId::from_module::<ModelingModule>())
        && doc.kind() != Some(ModuleId::from_module::<AssemblyModule>())
    {
        return Err(problem(untranslated(
            "Open a Part or Assembly to discuss its design.",
        )));
    }
    if let Tool::Reply { thread, text, .. } = tool {
        check_thread(doc.project, doc.id, *thread)?;
        answer(project, reg, doc.id, *thread, text)?;
        return Ok(json!({"document":doc.id,"thread":thread,"review":"comments"}));
    }
    let change = match tool {
        Tool::StartThread {
            text, placement, ..
        } => {
            let on = if let Some(id) = placement {
                let found = doc
                    .open_data_by_id::<AssemblyModule>(doc.primary())
                    .is_some_and(|a| a.persistent.instances().iter().any(|i| i.id == *id));
                if !found {
                    return Err(problem(untranslated(
                        "Placement not found. Inspect Assembly items again.",
                    )));
                }
                Target::Placement(*id)
            } else {
                Target::Whole
            };
            AnnotationsChange::AddThread {
                thread: Uuid::new_v4(),
                pin: Pin {
                    data: doc.primary(),
                    on,
                },
                comment: signed(project, text)?,
            }
        }
        _ => return Err(Error::Invalid),
    };
    let thread = change.thread();
    write_change(project, reg, doc.id, change).map_err(|_| Error::Failed)?;
    Ok(json!({"document":doc.id,"thread":thread,"review":"comments"}))
}
