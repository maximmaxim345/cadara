//! A worker builds bytes only. The destination never leaves the window.
use super::{
    assembly_edit, document, drawing_edit, inspect, AssemblyModule, Error, ModelCache,
    ModelingModule, Project, ProjectView,
};
use assembly_module::build::BuiltAssembly;
use desktop_mcp::policy::ExportFormat;
use project::DataId;
use std::sync::Arc;
use uuid::Uuid;
use workspace_kit::export;

fn complete(view: &Arc<ProjectView>, cache: &ModelCache, data: DataId) -> Result<(), Error> {
    let built = inspect::build(cache, view, data)?;
    if !built.errors.is_empty() || built.body_count() == 0 {
        return Err(Error::Failed);
    }
    if view.open_data_by_id::<AssemblyModule>(data).is_some() {
        let assembly = assembly_edit::build(cache, view, data)?;
        complete_assembly(view, cache, &assembly)?;
    }
    Ok(())
}

// The outer build can contain valid solids even when an empty placement
// was omitted inside a subassembly. Check each source in its placed pose.
fn complete_assembly(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    assembly: &BuiltAssembly,
) -> Result<(), Error> {
    if !assembly.failures.is_empty()
        || !assembly.position_failures.is_empty()
        || inspect::direct_issues(assembly).next().is_some()
    {
        return Err(Error::Failed);
    }
    assembly_edit::each_subassembly(cache, view, assembly, |_, inner| {
        complete_assembly(view, cache, inner)
    })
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
    let bytes = match format {
        ExportFormat::Pdf => {
            drawing_edit::pdf(&view, cache, id, |source| complete(&view, cache, source))?
        }
        ExportFormat::Step => {
            complete(&view, cache, data)?;
            let name = doc.name().into_owned();
            let product = if view.open_data_by_id::<ModelingModule>(data).is_some() {
                let built = inspect::build(cache, &view, data)?;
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
