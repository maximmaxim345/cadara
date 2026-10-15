//! Joint steps of a part: their order in the timeline and their pick fields.

use crate::part::{Cx, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::selection::PickField;
use modeling_module::operation::joint::PartRef;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use uuid::Uuid;

impl PartWorkspace {
    /// Why `later` must stay below `earlier`, when `later` is a joint on the part `earlier` inserts.
    pub(crate) fn joint_order_notice(
        cx: &ViewCx<'_>,
        later: &Step,
        earlier: &Step,
    ) -> Option<String> {
        let ModelingOperation::Joint(joint) = &later.operation else {
            return None;
        };
        [&joint.moving, &joint.fixed]
            .into_iter()
            .flatten()
            .any(|snap| snap.part == PartRef::Insert(earlier.id))
            .then(|| {
                format!(
                    "{} joins {}, so it stays below it.",
                    Self::step_title(cx, later),
                    Self::step_title(cx, earlier)
                )
            })
    }

    /// The joints that snap onto the part `insert` places.
    pub(crate) fn joints_using(cx: &ViewCx<'_>, insert: Uuid) -> Vec<Uuid> {
        Self::steps(cx)
            .iter()
            .filter(|s| match &s.operation {
                ModelingOperation::Joint(joint) => [&joint.moving, &joint.fixed]
                    .into_iter()
                    .flatten()
                    .any(|snap| snap.part == PartRef::Insert(insert)),
                _ => false,
            })
            .map(|s| s.id)
            .collect()
    }

    /// Moves picking to the fixed snap, then off so the preview shows the joined parts.
    pub(crate) fn advance_joint_field(&mut self, cx: &mut Cx<'_>, field: PickField) {
        let Some(ModelingOperation::Joint(joint)) =
            Self::draft(&cx.read()).map(|d| &d.step.operation)
        else {
            return;
        };
        match field {
            PickField::MovingSnap if joint.moving.is_some() && joint.fixed.is_none() => {
                self.activate_field(cx, PickField::FixedSnap);
            }
            PickField::MovingSnap | PickField::FixedSnap
                if joint.moving.is_some() && joint.fixed.is_some() =>
            {
                self.deactivate_field(cx);
            }
            _ => {}
        }
    }
}
