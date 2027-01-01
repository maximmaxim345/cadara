//! The order lists show the documents of a project in, and how much an assembly holds.

use crate::ui::library::name_order;
use assembly_module::AssemblyModule;
use modeling_module::ModelingModule;
use project::{DataId, ModuleId, ProjectView};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashSet;

/// What a list shows a document among, in the order of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Group {
    /// An assembly no other document places.
    MainAssembly,
    Assembly,
    Part,
    /// A drawing, or a document whose content is gone.
    Other,
}

/// What the assemblies of one view place, to tell the [`Group`] of its documents.
#[derive(Debug)]
pub struct Placed(HashSet<DataId>);

impl Placed {
    #[must_use]
    pub fn of(view: &ProjectView) -> Self {
        let assembly = Some(ModuleId::from_module::<AssemblyModule>());
        let placed = view
            .documents()
            .filter(|document| document.kind() == assembly)
            .flat_map(|document| {
                let own = document.primary();
                let places = view.references(own).into_iter();
                places.filter(move |data| *data != own)
            })
            .collect();
        Self(placed)
    }

    /// The group of the document holding the primary data `data` of the module `kind`.
    #[must_use]
    pub fn group(&self, kind: Option<ModuleId>, data: DataId) -> Group {
        if kind == Some(ModuleId::from_module::<AssemblyModule>()) {
            if self.0.contains(&data) {
                Group::Assembly
            } else {
                Group::MainAssembly
            }
        } else if kind == Some(ModuleId::from_module::<ModelingModule>()) {
            Group::Part
        } else {
            Group::Other
        }
    }
}

/// How many parts and assemblies `assembly` places, directly or through others, each counted once.
#[must_use]
pub fn holds(view: &ProjectView, assembly: DataId) -> usize {
    let mut seen = HashSet::from([assembly]);
    let mut pending = vec![assembly];
    while let Some(data) = pending.pop() {
        for placed in view.references(data) {
            if view.module_of(placed).is_some() && seen.insert(placed) {
                pending.push(placed);
            }
        }
    }
    seen.len() - 1
}

/// The order of two documents of one folder or list, by group, then by name.
#[must_use]
pub fn document_order(a: (Group, &str), b: (Group, &str)) -> Ordering {
    a.0.cmp(&b.0).then_with(|| name_order(a.1, b.1))
}
