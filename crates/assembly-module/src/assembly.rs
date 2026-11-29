//! The persistent data of an assembly: its instances, joints and inline parts.

use crate::build::BuiltAssembly;
use crate::joint::{Joint, JointChange};
use modeling_module::body::BodyId;
use modeling_module::occurrence::{isometry, placement};
use modeling_module::placement::Placement;
use module::DataSection;
use project::DataId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assembly {
    instances: Vec<Instance>,
    joints: Vec<Joint>,
    parts: Vec<InlinePart>,
}

/// One placement of a part or assembly.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Instance {
    pub id: Uuid,
    /// The primary data of a Part or Assembly document, or an inline part of this assembly.
    pub source: DataId,
    pub target: InstanceTarget,
    /// Empty: the name follows the source, with `number` past its first placement.
    pub name: String,
    /// Which placement of its source this is, from 1, kept when other placements go.
    pub number: u32,
    pub placement: Placement,
    /// Joints never move a grounded instance.
    pub grounded: bool,
}

/// What of its source an instance places.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InstanceTarget {
    #[default]
    Whole,
    /// One body of a part.
    Body(BodyId),
}

/// A part data of the assembly's own document, listed under its name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InlinePart {
    pub data: DataId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InstanceChange {
    SetPlacement(Placement),
    SetGrounded(bool),
    SetTarget(InstanceTarget),
    Rename(String),
}

impl Instance {
    pub fn apply_change(&mut self, change: InstanceChange) {
        match change {
            InstanceChange::SetPlacement(placement) => self.placement = placement,
            InstanceChange::SetGrounded(grounded) => self.grounded = grounded,
            InstanceChange::SetTarget(target) => self.target = target,
            InstanceChange::Rename(name) => self.name = name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AssemblyTransaction {
    AddInstance(Instance),
    EditInstance {
        id: Uuid,
        change: InstanceChange,
    },
    /// Also removes every joint with a snap on it.
    RemoveInstance(Uuid),
    AddJoint(Joint),
    EditJoint {
        id: Uuid,
        change: JointChange,
    },
    RemoveJoint(Uuid),
    AddInlinePart(InlinePart),
    RenameInlinePart {
        data: DataId,
        name: String,
    },
    RemoveInlinePart(DataId),
}

impl AssemblyTransaction {
    /// Whether this transaction makes `earlier` redundant: both set the same field of the same item.
    #[must_use]
    pub fn supersedes(&self, earlier: &Self) -> bool {
        use std::mem::discriminant as kind;
        match (self, earlier) {
            (
                Self::EditInstance { id, change },
                Self::EditInstance {
                    id: earlier_id,
                    change: earlier_change,
                },
            ) => id == earlier_id && kind(change) == kind(earlier_change),
            (
                Self::EditJoint { id, change },
                Self::EditJoint {
                    id: earlier_id,
                    change: earlier_change,
                },
            ) => id == earlier_id && kind(change) == kind(earlier_change),
            (
                Self::RenameInlinePart { data, .. },
                Self::RenameInlinePart {
                    data: earlier_data, ..
                },
            ) => data == earlier_data,
            _ => false,
        }
    }
}

impl Assembly {
    #[must_use]
    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    /// In creation order, which is the order they apply in.
    #[must_use]
    pub fn joints(&self) -> &[Joint] {
        &self.joints
    }

    #[must_use]
    pub fn parts(&self) -> &[InlinePart] {
        &self.parts
    }

    #[must_use]
    pub fn instance(&self, id: Uuid) -> Option<&Instance> {
        self.instances.iter().find(|i| i.id == id)
    }

    #[must_use]
    pub fn joint(&self, id: Uuid) -> Option<&Joint> {
        self.joints.iter().find(|j| j.id == id)
    }

    /// The number a new placement of `source` takes: one past the highest placed.
    #[must_use]
    pub fn next_number(&self, source: DataId) -> u32 {
        self.instances
            .iter()
            .filter(|i| i.source == source)
            .map(|i| i.number)
            .max()
            .unwrap_or(0)
            + 1
    }

    /// Adds `instance`, grounded when it is the first one of the assembly.
    #[must_use]
    pub const fn add_instance(&self, mut instance: Instance) -> AssemblyTransaction {
        instance.grounded |= self.instances.is_empty();
        AssemblyTransaction::AddInstance(instance)
    }

    /// Grounds or ungrounds `id`, grounding it where `built` shows it so the joints placing it keep holding.
    #[must_use]
    pub fn toggle_ground(&self, id: Uuid, built: &BuiltAssembly) -> Vec<AssemblyTransaction> {
        let Some(instance) = self.instance(id) else {
            return Vec::new();
        };
        let shown = built
            .model
            .occurrences
            .iter()
            .find(|o| o.id == id)
            .map(|o| o.placement)
            .filter(|shown| !instance.grounded && *shown != isometry(&instance.placement));
        shown
            .map(|shown| AssemblyTransaction::EditInstance {
                id,
                change: InstanceChange::SetPlacement(placement(&shown)),
            })
            .into_iter()
            .chain([AssemblyTransaction::EditInstance {
                id,
                change: InstanceChange::SetGrounded(!instance.grounded),
            }])
            .collect()
    }
}

impl DataSection for Assembly {
    type Args = AssemblyTransaction;

    fn apply(&mut self, args: Self::Args) {
        match args {
            AssemblyTransaction::AddInstance(instance) => {
                if self.instance(instance.id).is_none() {
                    self.instances.push(instance);
                }
            }
            AssemblyTransaction::EditInstance { id, change } => {
                if let Some(instance) = self.instances.iter_mut().find(|i| i.id == id) {
                    instance.apply_change(change);
                }
            }
            AssemblyTransaction::RemoveInstance(id) => {
                self.instances.retain(|i| i.id != id);
                self.joints.retain(|j| !j.uses(id));
            }
            AssemblyTransaction::AddJoint(joint) => {
                if self.joint(joint.id).is_none() {
                    self.joints.push(joint);
                }
            }
            AssemblyTransaction::EditJoint { id, change } => {
                if let Some(joint) = self.joints.iter_mut().find(|j| j.id == id) {
                    joint.apply_change(change);
                }
            }
            AssemblyTransaction::RemoveJoint(id) => self.joints.retain(|j| j.id != id),
            AssemblyTransaction::AddInlinePart(part) => {
                if self.parts.iter().all(|p| p.data != part.data) {
                    self.parts.push(part);
                }
            }
            AssemblyTransaction::RenameInlinePart { data, name } => {
                if let Some(part) = self.parts.iter_mut().find(|p| p.data == data) {
                    part.name = name;
                }
            }
            AssemblyTransaction::RemoveInlinePart(data) => self.parts.retain(|p| p.data != data),
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            AssemblyTransaction::AddInstance(instance) if !instance.name.is_empty() => {
                return format!("Insert {}", instance.name);
            }
            AssemblyTransaction::AddInstance(_) => "Insert",
            AssemblyTransaction::EditInstance { change, .. } => match change {
                InstanceChange::SetPlacement(_) => "Move part",
                InstanceChange::SetGrounded(true) => "Ground part",
                InstanceChange::SetGrounded(false) => "Unground part",
                InstanceChange::SetTarget(_) => "Set placed body",
                InstanceChange::Rename(_) => "Rename part",
            },
            AssemblyTransaction::RemoveInstance(_) => "Remove part",
            AssemblyTransaction::AddJoint(_) => "Add joint",
            AssemblyTransaction::EditJoint {
                change: JointChange::Rename(_),
                ..
            } => "Rename joint",
            AssemblyTransaction::EditJoint { .. } => "Edit joint",
            AssemblyTransaction::RemoveJoint(_) => "Delete joint",
            AssemblyTransaction::AddInlinePart(_) => "New part",
            AssemblyTransaction::RenameInlinePart { .. } => "Rename part",
            AssemblyTransaction::RemoveInlinePart(_) => "Delete part",
        }
        .into()
    }
}
