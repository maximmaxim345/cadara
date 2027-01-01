//! Typed design operations on a disposable replica. No workspace, window or storage access.

pub mod authors;
pub mod batch;
pub use design_tools::assembly_edit;
pub use design_tools::drawing_edit;
use desktop_mcp::policy as wire;
mod drawing_pdf;
pub use design_tools::part_edit;
pub use design_tools::sketch_edit;

mod comments;
pub use comments::{answer, check_thread};
pub mod edit;
pub mod export;
pub mod extrusion;
mod inspect;
pub mod inspection;
mod render;
pub mod sheet_image;
pub mod sketch_image;

use assembly_module::AssemblyModule;
use desktop_mcp::policy::{text, Error, Tool, PAGE_SIZE};
use drawing_module::DrawingModule;
use model_cache::ModelCache;
use modeling_module::{expression::LengthUnit, ModelingModule};
use project::{
    DataId, DocumentId, DocumentView, EntryKind, LogKey, ModuleId, ModuleRegistry, Project,
    ProjectView,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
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

/// The data a call on the document `id` reads or edits, of the part `inline_part` in it when one
/// is named.
fn edited(view: &ProjectView, id: Uuid, inline_part: Option<Uuid>) -> Result<DataId, Error> {
    document(view, id)?;
    design_tools::edited(view, id, inline_part).ok_or_else(|| {
        if inline_part.is_none() {
            return Error::Stale;
        }
        Error::input(untranslated(
            "This document models no part with this inline_part ID. Read inspect assembly for its inline parts.",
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
    batches: &BTreeSet<LogKey>,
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

/// The branches a reply may list.
pub struct Listed {
    pub branches: Vec<project::BranchId>,
    pub current: project::BranchId,
    /// What the owner shared, for a connection that starts branches from it.
    pub shared: Option<project::BranchId>,
}

pub fn branches(project: &Project, reg: &ModuleRegistry, offset: usize, listed: &Listed) -> Answer {
    let branches = project.branches(reg).map_err(|_| Error::Failed)?;
    let own = branches.iter().filter(|b| listed.branches.contains(&b.id));
    Ok(page(
        offset,
        own.map(|b| {
            let mut row = json!({
                "branch": b.id, "name": text(&b.name), "main": b.id == project::BranchId::main(),
                "current": b.id == listed.current,
            });
            // Null when the branch it started from was deleted.
            if let Some(shared) = listed.shared {
                let own = b.parent.filter(|from| listed.branches.contains(from));
                row["from"] = if b.parent == Some(shared) {
                    json!("shared")
                } else {
                    json!(own)
                };
            }
            row
        }),
    ))
}

/// The changes only one side applies, by the words History has for them.
pub fn compare(
    project: &Project,
    reg: &ModuleRegistry,
    here: &BTreeSet<LogKey>,
    there: &BTreeSet<LogKey>,
) -> Answer {
    let history = project.history(reg).map_err(|_| Error::Failed)?;
    let only = |one: &BTreeSet<LogKey>, other: &BTreeSet<LogKey>| {
        let only = |key| one.contains(key) && !other.contains(key);
        let entries = history.entries().iter().rev();
        let entries = entries.filter(|e| only(&e.key) && !e.documents.is_empty());
        let rows = entries
            .clone()
            .take(PAGE_SIZE)
            .map(|e| {
                let documents = e.documents.iter().take(PAGE_SIZE).collect::<Vec<_>>();
                json!({"label":text(&e.label),"documents":documents})
            })
            .collect::<Vec<_>>();
        json!({"count":entries.count(),"changes":rows})
    };
    Ok(json!({"only_here":only(here, there),"only_there":only(there, here)}))
}

fn inspect_sketch(view: &Arc<ProjectView>, cache: &ModelCache, tool: &Tool) -> Answer {
    let Tool::Sketch {
        document,
        inline_part,
        sketch,
        offset,
    } = tool
    else {
        return Err(Error::Invalid);
    };
    let data = edited(view, *document, *inline_part)?;
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .ok_or_else(|| Error::input(design_tools::commands::NO_PART))?;
    let model = inspect::build(cache, view, data)?;
    sketch_edit::inspect(part.persistent, &model, *sketch, *offset).map_err(Error::from)
}

pub fn execute(
    project: &mut Project,
    tool: &Tool,
    cache: &ModelCache,
    length: LengthUnit,
) -> Answer {
    // A preview exercises exactly the write path, with no edit in the returned replica.
    let mut trial;
    let preview = matches!(
        tool,
        Tool::PreviewParameter { .. } | Tool::PreviewExtrude { .. }
    );
    let project = if preview {
        trial = project.fork_going_on(project.user());
        &mut trial
    } else {
        project
    };
    // These operations build their own views, including views at trial sizes.
    match tool {
        Tool::Batch {
            preview,
            operations,
            ..
        } => batch::apply(project, &modules::registry(), cache, operations, *preview),
        Tool::CheckDesign {
            document,
            parameter,
        } => design_tools::validation::check(
            project,
            &modules::registry(),
            cache,
            *document,
            *parameter,
        )
        .map_err(Error::from),
        Tool::SampleMotion { document, motion } => {
            assembly_edit::sample(project, &modules::registry(), cache, *document, motion)
                .map_err(Error::from)
        }
        _ => dispatch(project, tool, cache, preview, length),
    }
}

fn dispatch(
    project: &mut Project,
    tool: &Tool,
    cache: &ModelCache,
    preview: bool,
    length: LengthUnit,
) -> Answer {
    let reg = modules::registry();
    let view = Arc::new(project.create_view(&reg).map_err(|_| Error::Failed)?);
    match tool {
        Tool::Batch { .. } | Tool::CheckDesign { .. } | Tool::SampleMotion { .. } => {
            Err(Error::Invalid)
        }
        Tool::Sketch { .. } => inspect_sketch(&view, cache, tool),
        Tool::Inspect {
            document,
            section: wire::Section::Drawing,
            offset,
            ..
        } => drawing_edit::read(&view, cache, *document, *offset).map_err(Error::from),
        Tool::Inspect {
            document,
            section: wire::Section::Assembly,
            offset,
            ..
        } => assembly_edit::inspect(project, &reg, cache, *document, *offset).map_err(Error::from),
        Tool::RequestExport { .. }
        | Tool::ExportFile { .. }
        | Tool::DrawingItems { .. }
        | Tool::Geometry { .. }
        | Tool::Branches { .. }
        | Tool::CreateBranch { .. }
        | Tool::SwitchBranch
        | Tool::CompareBranches { .. }
        | Tool::Snapshot { .. }
        | Tool::StageChunk { .. }
        | Tool::FinalizeBatch { .. }
        | Tool::CancelJob { .. }
        | Tool::JobStatus { .. }
        | Tool::JobResult { .. } => Err(Error::Invalid),
        Tool::Documents { offset } => Ok(documents(&view, *offset)),
        Tool::History { offset } => history(project, &reg, *offset, &BTreeSet::new()),
        Tool::RenderSketch(request) => sketch_image::render(&view, cache, request),
        Tool::RenderSheet(request) => sheet_image::render(&view, cache, request),
        Tool::Render(_) | Tool::Inspect { .. } => inspect::read(cache, &view, tool),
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
        Tool::CreateDocument { name, kind } => {
            edit::create_document(project, &reg, &view, name, *kind, length)
        }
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
            length,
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
