//! Typed design operations on a disposable replica. No workspace, window or storage access.

pub mod batch;
mod comments;
pub mod edit;
pub mod extrusion;
mod inspect;

use assembly_module::AssemblyModule;
use desktop_mcp::policy::{text, Error, Tool, PAGE_SIZE};
use drawing_module::DrawingModule;
use model_cache::ModelCache;
use modeling_module::ModelingModule;
use project::{
    DocumentId, DocumentView, EntryKind, ModuleId, ModuleRegistry, Project, ProjectView,
};
use serde_json::{json, Value};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

type Answer = Result<Value, Error>;

fn problem(reason: &'static str) -> Error {
    Error::Design(reason.to_owned())
}

fn page(offset: usize, rows: impl Iterator<Item = Value>) -> Value {
    let mut rows = rows.skip(offset).take(PAGE_SIZE + 1).collect::<Vec<_>>();
    let next = (rows.len() > PAGE_SIZE).then_some(offset + PAGE_SIZE);
    rows.truncate(PAGE_SIZE);
    json!({"items":rows,"next_offset":next})
}

fn document(view: &ProjectView, id: Uuid) -> Result<DocumentView<'_>, Error> {
    view.open_document(DocumentId::from_uuid(id))
        .ok_or_else(|| {
            problem(untranslated(
                "Document not found. Call documents on this branch.",
            ))
        })
}

fn kind(doc: &DocumentView<'_>) -> &'static str {
    let module = doc.kind();
    if module == Some(ModuleId::from_module::<ModelingModule>()) {
        untranslated("Part")
    } else if module == Some(ModuleId::from_module::<AssemblyModule>()) {
        untranslated("Assembly")
    } else if module == Some(ModuleId::from_module::<DrawingModule>()) {
        untranslated("Drawing")
    } else {
        untranslated("Unknown")
    }
}

pub fn history(
    project: &Project,
    reg: &ModuleRegistry,
    offset: usize,
    batches: &std::collections::BTreeSet<project::LogKey>,
) -> Answer {
    let history = project.history(reg).map_err(|_| Error::Failed)?;
    let entries = history.entries().iter().rev().filter_map(|entry| {
        if entry.branch != Some(project.current_branch()) || entry.documents.is_empty() {
            return None;
        }
        let action = match entry.kind {
            EntryKind::Edit { undone: false,.. } => "edit",
            EntryKind::Edit { undone: true,.. } => "undone",
            EntryKind::Undo {..} => "undo",
            EntryKind::Redo {..} => "redo",
            _ => return None,
        };
        let documents = entry.documents.iter().take(PAGE_SIZE).collect::<Vec<_>>();
        Some(json!({
            "action": action, "label": text(&entry.label), "documents": documents,
            "document_count": entry.documents.len(), "by_this_assistant": entry.user == Some(project.user()) || batches.contains(&entry.key)
        }))
    });
    Ok(page(offset, entries))
}

pub fn execute(project: &mut Project, tool: &Tool, cache: &ModelCache) -> Answer {
    let reg = modules::registry();
    let view = Arc::new(project.create_view(&reg).map_err(|_| Error::Failed)?);
    // A preview exercises exactly the write path, with no edit in the returned replica.
    let mut trial;
    let preview = matches!(
        tool,
        Tool::PreviewParameter { .. } | Tool::PreviewExtrude { .. }
    );
    let project = if preview {
        trial = project.fork_replica(project.user());
        &mut trial
    } else {
        project
    };
    match tool {
        Tool::Batch {
            preview,
            operations,
        } => batch::apply(project, &reg, cache, operations, *preview),
        Tool::Snapshot { .. }
        | Tool::StageChunk { .. }
        | Tool::FinalizeBatch { .. }
        | Tool::CancelJob { .. }
        | Tool::JobStatus { .. }
        | Tool::JobResult { .. } => Err(Error::Invalid),
        Tool::Documents { offset } => Ok(documents(&view, *offset)),
        Tool::Branches { offset } => {
            let branches = project.branches(&reg).map_err(|_| Error::Failed)?;
            let current = branches.iter().filter(|b| b.id == project.current_branch());
            Ok(page(*offset, current.map(|b| json!({
                "branch": b.id, "name": text(&b.name), "main": b.id == project::BranchId::main()
            }))))
        }
        Tool::History { offset } => {
            history(project, &reg, *offset, &std::collections::BTreeSet::new())
        }
        Tool::Inspect {
            document: id,
            section,
            offset,
        } => inspect::read(cache, &view, &document(&view, *id)?, *section, *offset),
        Tool::StartThread { document: id, .. } | Tool::Reply { document: id, .. } => {
            comments::write(project, &reg, &document(&view, *id)?, tool)
        }
        Tool::PreviewParameter {
            document: id,
            parameter,
            value,
            unit,
        }
        | Tool::ChangeParameter {
            document: id,
            parameter,
            value,
            unit,
        } => {
            let edit = edit::Adjustment {
                document: *id,
                parameter: *parameter,
                value: *value,
                unit,
            };
            edit.apply(project, &reg, &view, cache, preview)
        }
        Tool::PreviewExtrude {
            document,
            step,
            distance_mm,
        }
        | Tool::ChangeExtrude {
            document,
            step,
            distance_mm,
        } => edit::ExtrudeEdit {
            batch: false,
            document: *document,
            step: *step,
            distance_mm: *distance_mm,
        }
        .apply(project, &reg, &view, cache, preview),
        Tool::CreateBox {
            name,
            width_mm,
            depth_mm,
            height_mm,
        } => edit::create_box(
            project,
            &reg,
            &view,
            cache,
            name,
            [*width_mm, *depth_mm, *height_mm],
        ),
    }
}

fn documents(view: &ProjectView, offset: usize) -> Value {
    let mut docs = view.documents().collect::<Vec<_>>();
    docs.sort_unstable_by_key(|doc| doc.id);
    page(
        offset,
        docs.iter()
            .map(|doc| json!({"document":doc.id,"name":text(&doc.name()),"kind":kind(doc)})),
    )
}
