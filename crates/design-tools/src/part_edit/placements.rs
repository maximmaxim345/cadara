//! A formula evaluated for a placement can demand more pattern copies than
//! the same formula evaluated for the source Part.
use super::{check_budget_with_host, Error, ModelingOperation, PersistentData};
use assembly_module::AssemblyModule;
use project::{DataId, ProjectView};

/// Check the changed Part and the effective parameters of each placement
/// before rebuilding any of its users. Use the view just before the edit.
///
/// # Errors
/// Returns the first pattern budget failure in the source or a placed copy.
pub fn check_placed_budget(
    view: &ProjectView,
    source: DataId,
    before: &PersistentData,
    after: &PersistentData,
) -> Result<(), Error> {
    if !after
        .steps()
        .iter()
        .any(|s| !s.suppressed && matches!(s.operation, ModelingOperation::Pattern(_)))
    {
        return Ok(());
    }
    let host = model_cache::outer_parameters(view, source);
    check_budget_with_host(before, after, &host)?;
    for user in view.users(source) {
        let Some(assembly) = view.open_data_by_id::<AssemblyModule>(user) else {
            continue;
        };
        for item in assembly.persistent.instances() {
            if item.source == source && !item.overrides.is_empty() {
                check_budget_with_host(
                    &before.overridden(&item.overrides),
                    &after.overridden(&item.overrides),
                    &host,
                )?;
            }
        }
    }
    Ok(())
}
