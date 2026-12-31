//! What a review does about the material library, which all documents of the project share
//! (`docs/specs/materials.md` section 3).

use crate::lost::changes;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, ModuleRegistry, Project, ProjectView};
use std::collections::BTreeSet;

/// Adds the materials that choices gave to bodies to the library of `project` again, as the
/// Material dialog does, so a choice keeps its material when the Undo of the merge takes back
/// what brought it. The choices are the entries of its log from the place `from` on, and `view`
/// shows the library they chose from.
pub fn keep_chosen(project: &mut Project, view: &ProjectView, reg: &ModuleRegistry, from: usize) {
    let written = project.log()[from..].iter().flat_map(changes);
    let given = written.filter_map(|change| match change.transaction::<ModelingModule>()? {
        (_, ModelingTransaction::SetBodyMaterial(set)) => set.material,
        _ => None,
    });
    let given: BTreeSet<_> = given.collect();
    let library = materials::library_id(project);
    let mut cb = ChangeBuilder::from(&*project);
    for material in given {
        materials::plan_keep(project, view, library, material, &mut cb);
    }
    if !cb.is_empty() {
        project
            .apply_changes_in(cb, library, reg)
            .expect("the project just took the choices");
    }
}
