//! Placing a source for the first time, and placing it anew once its model is known.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceTarget};
use crate::number::Expressions;
use crate::session::{DraftItem, SessionChange};
use crate::tool::{ItemTool, Writes};
use modeling_module::expression::ParameterOverrides;
use modeling_module::placement::Placement;
use project::DataId;
use uuid::Uuid;

/// The accepted insert `changes` with its part at `to`.
#[must_use]
pub fn inserted_at(mut changes: Vec<AssemblyTransaction>, to: Placement) -> Writes {
    for change in &mut changes {
        if let AssemblyTransaction::AddInstance(instance) = change {
            instance.placement = to;
        }
    }
    changes.into_iter().collect()
}

/// The instance `id` of `source` as it comes into `assembly`, grounded as the first one.
pub(crate) fn placed(
    assembly: &Assembly,
    id: Uuid,
    source: DataId,
    placement: Placement,
) -> Instance {
    Instance {
        id,
        source,
        target: InstanceTarget::Whole,
        name: String::new(),
        number: assembly.next_number(source),
        placement,
        grounded: assembly.instances().is_empty(),
        expressions: Expressions::default(),
        overrides: ParameterOverrides::default(),
        origin: None,
        flexible: None,
    }
}

impl ItemTool<'_> {
    /// The instance `id` of `source` that the Insert dialog opens on, grounded as the first one.
    #[must_use]
    pub fn new_instance(&self, id: Uuid, source: DataId, placement: Placement) -> Instance {
        placed(self.assembly, id, source, placement)
    }

    /// Puts the part of the open dialog at `to`, also in its undo steps that have it at `from`.
    #[must_use]
    pub fn draft_placed(&self, from: Placement, to: Placement) -> Writes {
        let mut writes = Writes::new();
        let Some(mut open) = self.draft().cloned() else {
            return writes;
        };
        let steps = (open.draft.history.iter_mut())
            .chain(&mut open.draft.redo)
            .map(|step| &mut step.snapshot);
        for item in steps.chain([&mut open.draft.item]) {
            if let DraftItem::Instance(instance) = item {
                if instance.placement == from {
                    instance.placement = to;
                }
            }
        }
        writes.session(SessionChange::OpenDraft(open));
        writes
    }
}
