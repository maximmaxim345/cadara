//! Deleting what an assembly holds, with what goes along and what keeps the other parts in place.

use crate::assembly::AssemblyTransaction;
use crate::build::BuiltAssembly;
use crate::session::{DraftItem, SessionChange};
use crate::tool::{ItemId, ItemTool, Writes};

impl ItemTool<'_> {
    /// Deletes `item` with what [`Assembly::removal`](crate::assembly::Assembly::removal) names,
    /// as one undo step with what keeps the parts this frees or loosens where `built` shows them.
    /// The parts show together again when they show apart in the exploded view that goes.
    #[must_use]
    pub fn remove(&self, item: ItemId, built: Option<&BuiltAssembly>) -> Writes {
        let removed = match item {
            ItemId::Instance(id) | ItemId::Pattern(id) => {
                let removal = self.assembly.removal(&[id], built);
                self.assembly.remove(&removal)
            }
            ItemId::Joint(id) => vec![AssemblyTransaction::RemoveJoint(id)],
            ItemId::MotionLink(id) => vec![AssemblyTransaction::RemoveMotionLink(id)],
            ItemId::Explosion(id) => {
                let mut writes = Writes::new();
                writes.persistent(AssemblyTransaction::RemoveExplosion(id));
                if self
                    .session
                    .exploded
                    .is_some_and(|shown| shown.explosion == id)
                {
                    writes.session(SessionChange::Explode(None));
                }
                return writes;
            }
        };
        self.staying(removed, built)
    }

    /// `removed` with what keeps the parts it frees or loosens where `built` shows them.
    pub(super) fn staying(
        &self,
        mut removed: Vec<AssemblyTransaction>,
        built: Option<&BuiltAssembly>,
    ) -> Writes {
        if let Some(built) = built.filter(|_| !removed.is_empty()) {
            removed.extend(self.assembly.kept_without(&removed, built));
        }
        removed.into_iter().collect()
    }
}

impl DraftItem {
    /// Whether `change` deletes this item, on its own or along with what it is on.
    #[must_use]
    pub fn goes_with(&self, change: &AssemblyTransaction) -> bool {
        match change {
            AssemblyTransaction::RemoveExplosion(id)
            | AssemblyTransaction::RemoveMotionLink(id) => *id == self.id(),
            AssemblyTransaction::RemoveJoint(id) => match self {
                Self::MotionLink(link) => link.uses(*id),
                _ => *id == self.id(),
            },
            AssemblyTransaction::RemoveInstance(id) => match self {
                Self::Instance(instance) => instance.id == *id,
                Self::Joint(joint) => joint.uses(*id),
                Self::Pattern(pattern) => pattern.parts.contains(id),
                Self::Explosion(_) => false,
                // It goes with a joint of the part, which the link does not tell.
                Self::MotionLink(_) => true,
            },
            AssemblyTransaction::RemovePattern(id) => match self {
                Self::Pattern(pattern) => pattern.id == *id || pattern.parts.contains(id),
                _ => false,
            },
            _ => false,
        }
    }
}
