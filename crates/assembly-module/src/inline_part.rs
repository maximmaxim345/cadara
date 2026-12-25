//! Creating and deleting the inline parts of an assembly.

use crate::assembly::{Assembly, AssemblyTransaction, InlinePart, Instance, InstanceTarget};
use crate::build::BuiltAssembly;
use crate::AssemblyModule;
use modeling_module::expression::ParameterOverrides;
use modeling_module::parameters::Parameters;
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, ProjectView};
use uuid::Uuid;

/// Why an assembly can't get a new inline part.
#[derive(Debug, thiserror::Error)]
pub enum NewPartError {
    #[error("The assembly no longer exists.")]
    Gone,
}

/// Why an inline part can't be deleted.
#[derive(Debug, thiserror::Error)]
pub enum DeletePartError {
    #[error("Only a part inside this assembly can be deleted with it.")]
    NotInlinePart,
}

/// Plans a new inline part of `assembly`, placed once at `placement`, as one entry.
///
/// It is named `Part N`, numbered past every inline part, placed part and
/// document beside the assembly already named so, and grounded when it is
/// the assembly's first instance.
///
/// # Errors
/// Returns [`NewPartError::Gone`] when `assembly` is not an assembly in a document.
///
/// # Panics
/// If a [`ChangeBuilder`] of a different project was passed.
pub fn new_inline_part(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    assembly: DataId,
    placement: Placement,
) -> Result<DataId, NewPartError> {
    let host = view
        .open_data_by_id::<AssemblyModule>(assembly)
        .ok_or(NewPartError::Gone)?;
    let document = view
        .owner_of(assembly)
        .and_then(|d| view.open_document(d))
        .ok_or(NewPartError::Gone)?;
    let folder = document.path().map(project::Path::parent);
    let placed = host.persistent.instances().iter().filter_map(|i| {
        if !i.name.is_empty() {
            return Some(i.name.clone());
        }
        let source = view.open_document(view.owner_of(i.source)?)?;
        (source.primary() == i.source).then(|| source.name().into_owned())
    });
    let beside = view
        .documents()
        .filter(|d| d.path().map(project::Path::parent) == folder)
        .map(|d| d.name().into_owned());
    let last = host
        .persistent
        .parts()
        .iter()
        .map(|p| p.name.clone())
        .chain(placed)
        .chain(beside)
        .filter_map(|name| name.strip_prefix("Part ")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    let part = document.create_data::<ModelingModule>(cb).id;
    for tx in [
        AssemblyTransaction::AddInlinePart(InlinePart {
            data: part,
            name: format!("Part {}", last + 1),
        }),
        AssemblyTransaction::AddInstance(Instance {
            id: Uuid::new_v4(),
            source: part,
            target: InstanceTarget::Whole,
            name: String::new(),
            number: 1,
            placement,
            grounded: host.persistent.instances().is_empty(),
            expressions: crate::number::Expressions::default(),
            overrides: ParameterOverrides::new(),
            flexible: None,
        }),
    ] {
        host.apply_persistent(tx, cb);
    }
    Ok(part)
}

/// Plans deleting the inline part `part` of `assembly` with its instances
/// and every joint on them, as one entry. The parts those joints held stay
/// where `built` shows them, see [`Assembly::kept_without`].
///
/// [`Assembly::kept_without`]: crate::assembly::Assembly::kept_without
///
/// # Errors
/// Returns [`DeletePartError::NotInlinePart`] when `part` is not an inline part of `assembly`.
///
/// # Panics
/// If a [`ChangeBuilder`] of a different project was passed.
pub fn delete_inline_part(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    assembly: DataId,
    part: DataId,
    built: Option<&BuiltAssembly>,
) -> Result<(), DeletePartError> {
    let host = view
        .open_data_by_id::<AssemblyModule>(assembly)
        .filter(|host| host.persistent.parts().iter().any(|p| p.data == part))
        .ok_or(DeletePartError::NotInlinePart)?;
    let data = view
        .open_data_by_id::<ModelingModule>(part)
        .ok_or(DeletePartError::NotInlinePart)?;
    let removed: Vec<AssemblyTransaction> = host
        .persistent
        .instances()
        .iter()
        .filter(|i| i.source == part)
        .map(|i| AssemblyTransaction::RemoveInstance(i.id))
        .collect();
    let kept = built.map_or_default(|built| host.persistent.kept_without(&removed, built));
    for tx in removed.into_iter().chain(kept) {
        host.apply_persistent(tx, cb);
    }
    host.apply_persistent(AssemblyTransaction::RemoveInlinePart(part), cb);
    data.delete(cb);
    Ok(())
}

/// The assembly holding `part` as one of its own parts.
#[must_use]
pub fn host_of(view: &ProjectView, part: DataId) -> Option<(DataId, &Assembly)> {
    let primary = view.open_document(view.owner_of(part)?)?.primary();
    let host = view.open_data_by_id::<AssemblyModule>(primary)?;
    host.persistent
        .parts()
        .iter()
        .any(|p| p.data == part)
        .then_some((primary, host.persistent))
}

/// The assembly holding `part` as one of its own parts, and that assembly's parameters.
#[must_use]
pub fn host_parameters(view: &ProjectView, part: DataId) -> Option<(DataId, Parameters)> {
    host_of(view, part).map(|(data, host)| (data, host.parameters().clone()))
}
