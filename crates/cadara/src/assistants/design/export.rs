//! A worker builds bytes only. The destination never leaves the window.
use super::{document, drawing_pdf, problem, Error, ModelCache, ModelingModule, Project};
use design_tools::inspection::complete;
use design_tools::layout::lines::Subject;
use desktop_mcp::policy::{text, ExportFormat, Limit};
use drawing_module::DrawingModule;
use occara::step;
use std::collections::BTreeSet;
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;
use workspace_kit::export::{self, ExportError, Format};
use workspace_kit::wrongs::{wrong_with, Hidden};

const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
// Grouping 3MF objects and disambiguating OBJ names can compare every pair.
const MAX_MESH_BODIES: usize = 1024;
const MAX_NAME_BYTES: usize = 64 * 1024;
const MAX_MESH_ITEMS: usize = 1_000_000;

/// Apply the same delivery limit to every encoded file before staging.
///
/// # Errors
/// Returns [`Error::Limit`] for files over 64 MiB.
pub fn check_file_size(bytes: usize) -> Result<(), Error> {
    if bytes > MAX_FILE_BYTES {
        let what = untranslated("Bytes in an exported file");
        return Err(Limit::new(what, MAX_FILE_BYTES as u64, bytes as u64).into());
    }
    Ok(())
}

/// Produce a single deliverable on the scoped worker replica.
///
/// # Errors
/// Returns an error for incomplete documents, failed conversions and oversized files.
pub fn build(
    project: &Project,
    cache: &ModelCache,
    id: Uuid,
    format: ExportFormat,
    step_watch: impl Fn() -> Option<Arc<step::ReadWatch>>,
) -> Result<Vec<u8>, Error> {
    let view = Arc::new(
        project
            .create_view(&modules::registry())
            .map_err(|_| Error::Failed)?,
    );
    let doc = document(&view, id)?;
    let data = doc.primary();
    let model = |format| {
        let built = complete(cache, &view, data)?;
        if format != Format::Step {
            let bodies = built.body_count();
            if bodies > MAX_MESH_BODIES {
                let what = untranslated("Bodies in an exported mesh");
                return Err(Limit::new(what, MAX_MESH_BODIES as u64, bodies as u64).into());
            }
            return export::mesh_product(&view, &doc, &built, MAX_NAME_BYTES)
                .and_then(|product| {
                    export::mesh_bytes(&product, format, MAX_NAME_BYTES, MAX_MESH_ITEMS)
                })
                .map_err(|error| match error {
                    ExportError::TooLarge => Error::TooLarge,
                    _ => Error::Failed,
                });
        }
        let name = doc.name().into_owned();
        let product = if view.open_data_by_id::<ModelingModule>(data).is_some() {
            let bodies = export::named_bodies(&view, data, &built, &built.bodies, None);
            export::bundle(name, bodies).ok_or(Error::Failed)?
        } else {
            let shown = cache.shown(&view, data).ok_or(Error::Failed)?;
            let parts = export::built_instances(&shown, &view, data).map_err(|_| Error::Failed)?;
            if parts.len() != shown.model().occurrences.len() {
                return Err(Error::Failed);
            }
            export::assembled(
                name,
                parts.into_iter().map(|p| (p.location, p.product)).collect(),
            )
            .map_err(|_| Error::Failed)?
        };
        checked_step(&product, step_watch)
    };
    let bytes = match format {
        ExportFormat::Pdf => drawing_pdf::pdf(&view, cache, id)?,
        ExportFormat::Step => model(Format::Step)?,
        ExportFormat::Stl => model(Format::Stl)?,
        ExportFormat::ThreeMf => model(Format::ThreeMf)?,
        ExportFormat::Obj => model(Format::Obj)?,
    };
    check_file_size(bytes.len())?;
    Ok(bytes)
}

/// What the file of the document `id` lacks or may have wrong although it was made, a line each:
/// damaged parts of imported files and steps that warn, as the Export dialogs say it.
///
/// # Errors
/// Returns an error when the document is gone or doesn't build.
pub fn lacking(project: &Project, cache: &ModelCache, id: Uuid) -> Result<Vec<String>, Error> {
    let view = project.create_view(&modules::registry());
    let view = Arc::new(view.map_err(|_| Error::Failed)?);
    let data = document(&view, id)?.primary();
    let shown = view.open_data_by_id::<DrawingModule>(data).map_or_else(
        || vec![(data, BTreeSet::new())],
        |drawing| {
            let drawing = &drawing.persistent;
            let views = drawing
                .sheets()
                .iter()
                .flat_map(drawing_module::Sheet::views);
            let subjects = views.filter_map(|view| Subject::of(drawing, view));
            subjects.map(|s| (s.source, s.left_out)).collect()
        },
    );
    let mut lines: Vec<String> = Vec::new();
    for (source, left_out) in shown {
        let built = complete(cache, &view, source)?;
        for wrong in wrong_with(&view, source, &built, Hidden::LeftOut, |part| {
            !left_out.contains(&part)
        }) {
            for line in wrong.lines(&view) {
                let line = text(&line);
                if !lines.contains(&line) {
                    lines.push(line);
                }
            }
        }
    }
    Ok(export::first_lines(lines, |more| {
        let [and, others] = [untranslated("And"), untranslated("more.")];
        format!("{and} {more} {others}")
    }))
}

fn invalid_step() -> Error {
    problem(untranslated(
        "The STEP file could not be reopened with all solids intact. Check the geometry before requesting another export.",
    ))
}

/// Write a STEP file and reopen it before staging even a temporary file.
/// The transfer can turn a valid Sweep into an invalid solid.
///
/// # Errors
/// Returns an error if translation fails, the file is too large or the
/// kernel cannot recover the expected number of closed, valid solids.
pub fn checked_step(
    product: &step::Product,
    step_watch: impl Fn() -> Option<Arc<step::ReadWatch>>,
) -> Result<Vec<u8>, Error> {
    // The kernel waits 50 ms for another reader, including an import in
    // an uncached Part. Only this busy result has done no transfer. Wait on
    // the worker while the same approval is live, without staging a file.
    let bytes = loop {
        if step_watch().is_none() {
            return Err(Error::Cancelled);
        }
        match step::write(product) {
            Err(step::StepWriteError::Reading) => (),
            Err(_) => return Err(Error::Failed),
            Ok(bytes) => break bytes,
        }
    };
    check_file_size(bytes.len())?;
    let watch = step_watch().ok_or(Error::Cancelled)?;
    let checked = step::read_tree(&bytes, &watch).map_err(|error| match error {
        step::StepReadError::Stopped => Error::Cancelled,
        step::StepReadError::NoMemory => Error::Failed,
        step::StepReadError::Kernel(_) => invalid_step(),
    })?;
    if watch.stopped() {
        return Err(Error::Cancelled);
    }
    let model = checked.flat;
    // Count each placed copy, including all solids inside a single body.
    let solids: usize = product
        .parts()
        .iter()
        .map(|(_, _, shape, _)| shape.solids().len())
        .sum();
    if solids == 0
        || model.skipped != 0
        || model.solids.len() != solids
        || model
            .solids
            .iter()
            .any(|solid| !solid.shape.is_closed_solid() || !solid.shape.is_valid())
    {
        return Err(invalid_step());
    }
    Ok(bytes)
}
