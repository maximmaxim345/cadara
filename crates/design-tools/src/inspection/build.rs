//! Source checks for overall dimensions and exports.

use crate::{assembly_edit, PlanError};
use assembly_module::{build::BuiltAssembly, AssemblyModule};
use model_cache::ModelCache;
use modeling_module::persistent_data::BuiltModel;
use project::{DataId, ProjectView};
use std::sync::Arc;

/// Build the committed model, including partial results for inspection.
///
/// # Errors
/// Returns an error when the source cannot be built.
pub fn build(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    data: DataId,
) -> Result<Arc<BuiltModel>, PlanError> {
    cache.built(view, data).map_err(|_| {
        PlanError::Design(
            texts::untranslated("Cannot build this document. Check its sources in the app.")
                .to_owned(),
        )
    })
}

/// Require a nonempty model with every placement built in its assembled pose.
///
/// # Errors
/// Rejects missing or failed models, including failures inside nested assemblies.
pub fn complete(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    data: DataId,
) -> Result<Arc<BuiltModel>, PlanError> {
    let built = build(cache, view, data)?;
    if !built.errors.is_empty() || built.body_count() == 0 {
        return Err(PlanError::Failed);
    }
    if view.open_data_by_id::<AssemblyModule>(data).is_some() {
        let assembly = assembly_edit::build(cache, view, data)?;
        complete_assembly(cache, view, &assembly)?;
    }
    Ok(built)
}

// An outer build can still contain valid solids when an empty placement
// was omitted inside a subassembly. Check each source in its placed pose.
fn complete_assembly(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    assembly: &BuiltAssembly,
) -> Result<(), PlanError> {
    if !assembly.failures.is_empty()
        || !assembly.position_failures.is_empty()
        || !assembly.instance_errors.is_empty()
        || !assembly.joint_errors.is_empty()
        || !assembly.link_errors.is_empty()
        || !assembly.pattern_errors.is_empty()
        || !assembly.input_errors.is_empty()
    {
        return Err(PlanError::Failed);
    }
    assembly_edit::each_subassembly(cache, view, assembly, |_, inner| {
        complete_assembly(cache, view, inner)
    })
}
