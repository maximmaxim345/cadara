//! A worker builds bytes only. The destination never leaves the window.
use super::{document, drawing_pdf, Error, ModelCache, ModelingModule, Project};
use design_tools::inspection::complete;
use desktop_mcp::policy::ExportFormat;
use std::sync::Arc;
use uuid::Uuid;
use workspace_kit::export::{self, ExportError, Format};

const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
// Grouping 3MF objects and disambiguating OBJ names can compare every pair.
const MAX_MESH_BODIES: usize = 1024;
const MAX_NAME_BYTES: usize = 64 * 1024;
const MAX_MESH_ITEMS: usize = 1_000_000;

/// Apply the same delivery limit to every encoded file before staging.
///
/// # Errors
/// Returns [`Error::TooLarge`] for files over 64 MiB.
pub const fn check_file_size(bytes: usize) -> Result<(), Error> {
    if bytes > MAX_FILE_BYTES {
        return Err(Error::TooLarge);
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
            if built.body_count() > MAX_MESH_BODIES {
                return Err(Error::TooLarge);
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
        occara::step::write(&product).map_err(|_| Error::Failed)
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
