//! Renaming what an assembly holds.

use crate::assembly::{AssemblyTransaction, InstanceChange};
use crate::explosion::ExplosionChange;
use crate::joint::JointChange;
use crate::motion_link::MotionLinkChange;
use crate::names::instance_name;
use crate::pattern::InstancePatternChange;
use crate::tool::joint::edit_joint;
use crate::tool::pattern::edit_pattern;
use crate::tool::{ItemId, ItemTool, Writes};
use project::{DataId, ProjectView};
use uuid::Uuid;

impl ItemTool<'_> {
    /// Names `item` as `name` without the spaces around it. An empty name and the one it shows
    /// change nothing.
    ///
    /// An instance gets a name of its own and its source keeps its name. The Parts panel uses
    /// [`Self::rename_with_part`], which can rename the source too.
    #[must_use]
    pub fn rename(&self, view: &ProjectView, item: ItemId, name: &str) -> Writes {
        let name = name.trim();
        if name.is_empty() {
            return Writes::new();
        }
        let assembly = self.assembly;
        let renamed = |shown: &str| (shown != name).then(|| name.to_owned());
        let edit = match item {
            ItemId::Instance(id) => assembly.instance(id).and_then(|_| {
                let name = renamed(&instance_name(view, assembly.instances(), id))?;
                let change = InstanceChange::Rename(name);
                Some(AssemblyTransaction::EditInstance { id, change })
            }),
            ItemId::Joint(id) => assembly.joint(id).and_then(|joint| {
                let name = renamed(&joint.name)?;
                Some(edit_joint(joint, JointChange::Rename(name)))
            }),
            ItemId::Pattern(id) => assembly.pattern(id).and_then(|pattern| {
                let name = renamed(&pattern.name)?;
                Some(edit_pattern(pattern, InstancePatternChange::Rename(name)))
            }),
            ItemId::MotionLink(id) => assembly.motion_link(id).and_then(|link| {
                let change = MotionLinkChange::Rename(renamed(&link.name)?);
                Some(AssemblyTransaction::EditMotionLink { id, change })
            }),
            ItemId::Explosion(id) => assembly.explosion(id).and_then(|explosion| {
                let change = ExplosionChange::Rename(renamed(&explosion.name)?);
                Some(AssemblyTransaction::EditExplosion { id, change })
            }),
        };
        edit.into_iter().collect()
    }

    /// Names the assembly's own part `data` like [`Self::rename`].
    #[must_use]
    pub fn rename_part(&self, data: DataId, name: &str) -> Writes {
        let name = name.trim();
        let mut parts = self.assembly.parts().iter();
        let renamed = parts.any(|part| part.data == data && part.name != name);
        (renamed && !name.is_empty())
            .then(|| AssemblyTransaction::RenameInlinePart {
                data,
                name: name.to_owned(),
            })
            .into_iter()
            .collect()
    }

    /// Names the instance `id` like [`Self::rename`]. Where it alone places one of the assembly's
    /// own parts it names that part, so the part's tab and the Insert dialog say the same.
    #[must_use]
    pub fn rename_with_part(&self, view: &ProjectView, id: Uuid, name: &str) -> Writes {
        let name = name.trim();
        let instances = self.assembly.instances();
        let sole = self.assembly.instance(id).filter(|instance| {
            let placed = instances.iter().filter(|i| i.source == instance.source);
            let own = self.assembly.parts().iter();
            placed.count() == 1 && own.map(|p| p.data).any(|part| part == instance.source)
        });
        let Some(instance) = sole else {
            return self.rename(view, ItemId::Instance(id), name);
        };
        if name.is_empty() || instance_name(view, instances, id) == name {
            return Writes::new();
        }
        let mut writes = self.rename_part(instance.source, name);
        // A name of its own would hide the part's, but without one an instance placed second
        // shows its number behind it.
        let own = if instance.number > 1 { name } else { "" };
        if instance.name != own {
            writes.persistent(AssemblyTransaction::EditInstance {
                id,
                change: InstanceChange::Rename(own.to_owned()),
            });
        }
        writes
    }
}
