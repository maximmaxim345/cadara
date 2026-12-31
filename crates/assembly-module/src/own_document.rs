//! Moving an inline part of an assembly into a Part document of its own.

use crate::assembly::AssemblyTransaction;
use crate::AssemblyModule;
use modeling_module::expression::{self, Expression, Parameter};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::ModelingModule;
use project::{
    ChangeBuilder, DataId, DocumentId, FolderPath, MoveDataError, Path, PathCreationError,
    ProjectView,
};

/// Why an inline part can't move to its own document.
#[derive(Debug, thiserror::Error)]
pub enum OwnDocumentError {
    #[error("Only a part inside this assembly can move to its own document.")]
    NotInlinePart,
    #[error(transparent)]
    Name(#[from] PathCreationError),
    #[error(transparent)]
    Move(#[from] MoveDataError),
}

/// Plans moving the inline part `part` of `assembly` into a new Part
/// document beside the assembly's, named after the part, as one entry.
///
/// Its instances keep placing it, and it keeps the assembly's units and the parameters that it
/// or an override of an instance of it reads.
///
/// # Errors
/// Returns [`OwnDocumentError`] when `part` is not an inline part of
/// `assembly` or the new document can't be created.
///
/// # Panics
/// If a [`ChangeBuilder`] of a different project was passed.
pub fn move_to_own_document(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    assembly: DataId,
    part: DataId,
) -> Result<DocumentId, OwnDocumentError> {
    let host = view
        .open_data_by_id::<AssemblyModule>(assembly)
        .ok_or(OwnDocumentError::NotInlinePart)?;
    let inline = host
        .persistent
        .parts()
        .iter()
        .find(|p| p.data == part)
        .ok_or(OwnDocumentError::NotInlinePart)?;
    let data = view
        .open_data_by_id::<ModelingModule>(part)
        .ok_or(OwnDocumentError::NotInlinePart)?;
    let folder = view
        .owner_of(assembly)
        .and_then(|document| Some(view.open_document(document)?.path()?.parent()))
        .unwrap_or(FolderPath::Root);
    let mut path = Path::in_folder(&folder, &inline.name)?;
    while view.path_taken(&path) {
        path = path.increment_name_suffix();
    }
    let placed = host.persistent.instances().iter();
    let overrides = placed.filter(|instance| instance.source == part);
    let overrides = overrides.flat_map(|instance| instance.overrides.values());
    for parameter in read_parameters(data.persistent, overrides, host.persistent.parameters()) {
        data.apply_persistent(ModelingTransaction::SetParameter(parameter), cb);
    }
    let units = host.persistent.units();
    if data.persistent.units() != units {
        data.apply_persistent(ModelingTransaction::SetUnits(units), cb);
    }
    let document = data.move_to_new_document(cb, path)?;
    host.apply_persistent(AssemblyTransaction::RemoveInlinePart(part), cb);
    Ok(document)
}

/// The parameters of `outer` that `part` or `overrides` of its parameters read where none of its
/// own has the name, with those they read in turn. One of these that reads a name the part has
/// too gets the value `outer` gives it there, as it would read the part's own from now on.
fn read_parameters<'a>(
    part: &'a PersistentData,
    overrides: impl Iterator<Item = &'a Expression>,
    outer: &[Parameter],
) -> Vec<Parameter> {
    let own = |name: &str| part.parameters().iter().any(|p| p.name == name);
    let mut wanted: Vec<String> = part
        .parameters()
        .iter()
        .map(|p| &p.expression)
        .chain(
            part.steps()
                .iter()
                .flat_map(|s| s.expressions.iter().map(|(_, e)| e)),
        )
        .chain(overrides)
        .flat_map(|e| expression::names(&e.text))
        .filter(|name| !own(name))
        .collect();
    let mut copied: Vec<Parameter> = Vec::new();
    while let Some(name) = wanted.pop() {
        if copied.iter().any(|p| p.name == name) {
            continue;
        }
        if let Some(parameter) = outer.iter().find(|p| p.name == name) {
            let mut parameter = parameter.clone();
            for name in expression::names(&parameter.expression.text) {
                if !own(&name) {
                    wanted.push(name);
                } else if let Some(value) = expression::parameter_literal(&name, outer) {
                    let text = &parameter.expression.text;
                    parameter.expression.text = expression::replace_name(text, &name, &value);
                }
            }
            copied.push(parameter);
        }
    }
    copied.sort_by_key(|p| outer.iter().position(|o| o.name == p.name));
    copied
}
