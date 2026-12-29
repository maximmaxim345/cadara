//! A worker builds bytes only. The destination never leaves the window.
use super::{document, drawing_pdf, Error, ModelCache, ModelingModule, Project};
use design_tools::inspection::complete;
use desktop_mcp::policy::ExportFormat;
use std::sync::Arc;
use uuid::Uuid;
use workspace_kit::export;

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
    let bytes = match format {
        ExportFormat::Pdf => drawing_pdf::pdf(&view, cache, id, |source| {
            complete(cache, &view, source)?;
            Ok(())
        })?,
        ExportFormat::Step => {
            let built = complete(cache, &view, data)?;
            let name = doc.name().into_owned();
            let product = if view.open_data_by_id::<ModelingModule>(data).is_some() {
                let bodies = export::named_bodies(&view, data, &built, &built.bodies, None);
                export::bundle(name, bodies).ok_or(Error::Failed)?
            } else {
                let shown = cache.shown(&view, data).ok_or(Error::Failed)?;
                let parts =
                    export::built_instances(&shown, &view, data).map_err(|_| Error::Failed)?;
                if parts.len() != shown.model().occurrences.len() {
                    return Err(Error::Failed);
                }
                export::assembled(
                    name,
                    parts.into_iter().map(|p| (p.location, p.product)).collect(),
                )
                .map_err(|_| Error::Failed)?
            };
            occara::step::write(&product).map_err(|_| Error::Failed)?
        }
    };
    if bytes.len() > 64 * 1024 * 1024 {
        return Err(Error::TooLarge);
    }
    Ok(bytes)
}
