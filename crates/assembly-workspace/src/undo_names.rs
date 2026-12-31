//! What Undo and Redo call the changes of an assembly. The changes are only read here, and this is
//! the one file of the workspace that may name them (`tests/no_own_transactions.rs`).

use crate::{AssemblyWorkspace, ViewCx};
use workspace::{ChangeName, ItemChange};
use workspace_kit::documents::{instance_name, source_name};

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::explosion::ExplosionChange;
use assembly_module::joint::JointChange;
use assembly_module::motion_link::MotionLinkChange;
use assembly_module::pattern::InstancePatternChange;
use assembly_module::position_failure::joint_inside;
use assembly_module::AssemblyModule;
use project::{DataId, ProjectView};
use uuid::Uuid;

impl AssemblyWorkspace {
    /// What `changes` did to the assembly or its views, as the tip of Undo names it, with each part and joint
    /// by its name in the view of `cx`, else in the first of `others` holding it.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn changes_name(
        &self,
        cx: &ViewCx<'_>,
        others: &[&ProjectView],
        changes: &[project::Change],
    ) -> Option<ChangeName> {
        use AssemblyTransaction as T;
        let assembly = Self::assembly(cx);
        let states = || {
            std::iter::once(&**cx.view)
                .chain(others.iter().copied())
                .filter_map(|view| {
                    let data = view.open_data_by_id::<AssemblyModule>(cx.data)?;
                    Some((view, data.persistent))
                })
        };
        let transactions: Vec<&T> = changes
            .iter()
            .filter_map(|c| c.transaction::<AssemblyModule>())
            .filter(|(data, _)| *data == cx.data)
            .map(|(_, transaction)| transaction)
            .collect();
        let deleted = |id: Uuid, fallback: &str| {
            cx.shared
                .deleted_names
                .get(&id)
                .map_or_else(|| fallback.into(), Clone::clone)
        };
        let part = |id: Uuid| {
            states()
                .find(|(_, assembly)| assembly.instance(id).is_some())
                .map_or_else(
                    || deleted(id, "a part"),
                    |(view, assembly)| instance_name(view, assembly.instances(), id),
                )
        };
        let joint = |id: Uuid| {
            states()
                .find_map(|(_, assembly)| assembly.joint(id))
                .map_or_else(|| deleted(id, "a joint"), |j| j.name.clone())
        };
        let pattern = |id: Uuid| {
            states()
                .find_map(|(_, assembly)| assembly.pattern(id))
                .map_or_else(|| deleted(id, "a pattern"), |p| p.name.clone())
        };
        let inline_part = |data: DataId| {
            states()
                .find_map(|(_, assembly)| assembly.parts().iter().find(|p| p.data == data))
                .map_or_else(|| deleted(data.uuid(), "a part"), |p| p.name.clone())
        };
        let explosion = |id: Uuid| {
            states()
                .find_map(|(_, assembly)| assembly.explosion(id))
                .map_or_else(|| deleted(id, "an exploded view"), |e| e.name.clone())
        };
        let link = |id: Uuid| {
            states()
                .find_map(|(_, assembly)| assembly.motion_link(id))
                .map_or_else(|| deleted(id, "a motion link"), |l| l.name.clone())
        };
        let moved_out = |data: DataId| {
            changes.iter().any(
                |c| matches!(c, project::Change::CreateDocument { primary, .. } if *primary == data),
            )
        };
        let named =
            |found: &dyn Fn(&T) -> Option<String>| transactions.iter().find_map(|t| found(t));
        let added = |found: &dyn Fn(&T) -> Option<String>| {
            named(found).map(|name| ChangeName {
                name,
                item: Some(ItemChange::Added),
            })
        };
        let words = |found: &dyn Fn(&T) -> Option<String>| named(found).map(ChangeName::from);
        words(&|t| match t {
            T::EditInstance {
                change: InstanceChange::Rename(name),
                ..
            }
            | T::EditJoint {
                change: JointChange::Rename(name),
                ..
            }
            | T::EditExplosion {
                change: ExplosionChange::Rename(name),
                ..
            }
            | T::EditPattern {
                change: InstancePatternChange::Rename(name),
                ..
            }
            | T::EditMotionLink {
                change: MotionLinkChange::Rename(name),
                ..
            }
            | T::RenameInlinePart { name, .. } => Some(workspace_kit::history::renaming(name)),
            _ => None,
        })
        .or_else(|| {
            // Copies becoming parts of their own.
            let own = named(&|t| match t {
                T::AddInstance(instance) => Some(part(instance.id)),
                _ => None,
            })?;
            words(&|t| match t {
                T::RemovePattern(id) => Some(format!("breaking up {}", pattern(*id))),
                T::EditPattern {
                    change: InstancePatternChange::SetSkipped(..),
                    ..
                } => Some(format!("taking out {own}")),
                _ => None,
            })
        })
        .or_else(|| {
            added(&|t| match t {
                T::AddInlinePart(part) => Some(part.name.clone()),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::RemoveInlinePart(data) if moved_out(*data) => Some(format!(
                    "moving {} to its own document",
                    source_name(cx.view, *data)
                )),
                T::RemoveInlinePart(data) => {
                    Some(workspace_kit::history::deleting(&inline_part(*data)))
                }
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::AddInstance(instance) => Some(format!(
                    "inserting {}",
                    instance_name(cx.view, std::slice::from_ref(instance), instance.id)
                )),
                T::RemoveInstance(id) => Some(workspace_kit::history::deleting(&part(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            added(&|t| match t {
                T::AddJoint(joint) => Some(joint.name.clone()),
                T::AddPattern(pattern) => Some(pattern.name.clone()),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::RemoveJoint(id) => Some(workspace_kit::history::deleting(&joint(*id))),
                T::AddExplosion(added) => Some(added.name.clone()),
                T::RemoveExplosion(id) => Some(workspace_kit::history::deleting(&explosion(*id))),
                T::EditExplosion { id, .. } => Some(format!("editing {}", explosion(*id))),
                T::AddMotionLink(added) => Some(added.name.clone()),
                T::EditMotionLink { id, .. } => Some(format!("editing {}", link(*id))),
                T::RemoveMotionLink(id) => Some(workspace_kit::history::deleting(&link(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::RemovePattern(id) => Some(workspace_kit::history::deleting(&pattern(*id))),
                T::EditPattern { id, .. } => Some(format!("editing {}", pattern(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::EditInstance {
                    id,
                    change: InstanceChange::SetGrounded(grounded),
                } => Some(format!(
                    "{} {}",
                    if *grounded {
                        "grounding"
                    } else {
                        "ungrounding"
                    },
                    part(*id)
                )),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::EditJoint {
                    change: JointChange::SetTogether(_),
                    ..
                } => Some("solving joints together".into()),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::EditInstance {
                    id,
                    change: InstanceChange::SetFlexible(flexible),
                } => Some(format!(
                    "making {} {}",
                    part(*id),
                    if *flexible { "flexible" } else { "rigid" }
                )),
                _ => None,
            })
        })
        .or_else(|| {
            // A joint of this assembly moves those inside with it.
            let own = |t: &&&T| matches!(t, T::EditJoint { .. });
            let moved = (transactions.iter().take_while(|t| !own(t))).filter_map(|t| match t {
                T::EditInstance {
                    id,
                    change: InstanceChange::SetPosition(to),
                } => Some((*id, to)),
                _ => None,
            });
            let (id, _) = moved.clone().next()?;
            let (set, reset): (Vec<_>, Vec<_>) =
                moved.map(|(_, to)| to).partition(|to| to.value.is_some());
            // The rest of a loop may stand elsewhere once one of its joints is back.
            let one = (reset.first()).filter(|first| {
                (reset.iter()).all(|to| (&to.path, to.joint) == (&first.path, first.joint))
            });
            if one.is_none() && !set.is_empty() {
                return Some(format!("moving parts of {}", part(id)).into());
            }
            let reset = one
                .and_then(|to| joint_inside(cx.view, assembly.instance(id)?, &to.path, to.joint))
                .unwrap_or_else(|| "joints".into());
            Some(format!("resetting {reset} of {}", part(id)).into())
        })
        .or_else(|| {
            let id = transactions.iter().find_map(|t| match t {
                T::EditJoint { id, .. } => Some(*id),
                _ => None,
            })?;
            let edits: Vec<&JointChange> = transactions
                .iter()
                .filter_map(|t| match t {
                    T::EditJoint { id: edited, change } if *edited == id => Some(change),
                    _ => None,
                })
                .filter(|c| !matches!(c, JointChange::SetExpression(..)))
                .collect();
            let turns = edits.iter().any(|c| matches!(c, JointChange::SetAngle(_)));
            let slides = edits.iter().any(|c| matches!(c, JointChange::SetOffset(_)));
            let only_motion = edits
                .iter()
                .all(|c| matches!(c, JointChange::SetAngle(_) | JointChange::SetOffset(_)));
            let verb = match (only_motion, turns, slides) {
                (true, true, false) => "turning",
                (true, false, true) => "sliding",
                (true, true, true) => "turning and sliding",
                _ => "editing",
            };
            Some(format!("{verb} {}", joint(id)).into())
        })
        .or_else(|| {
            words(&|t| match t {
                T::EditInstance {
                    id,
                    change: InstanceChange::SetPlacement(_) | InstanceChange::MoveNumbers(_),
                } => Some(workspace_kit::history::moving(&part(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::SetParameter(parameter) => {
                    let reads = self.parameter_reads(cx);
                    let shown = workspace_kit::parameters::shown_expression(&reads, parameter);
                    Some(workspace_kit::history::setting(&parameter.name, &shown))
                }
                T::RenameParameter { to, .. } => Some(workspace_kit::history::renaming(to)),
                T::DeleteParameter { name, .. } => Some(workspace_kit::history::deleting(name)),
                _ => None,
            })
        })
        .or_else(|| {
            transactions.first().map(|t| {
                workspace_kit::history::change_name(
                    &<Assembly as module::DataSection>::undo_history_name(t),
                )
                .into()
            })
        })
        .or_else(|| workspace_kit::history::rename_name(changes, cx.data).map(ChangeName::from))
        .or_else(|| {
            self.views
                .history_name(changes, Self::views_setup(cx))
                .map(ChangeName::from)
        })
    }
}
