//! The persistent data of an assembly: its instances, joints, patterns, inline parts and exploded views.

use crate::build::BuiltAssembly;
use crate::explosion::{Explosion, ExplosionChange};
use crate::joint::{Joint, JointChange};
use crate::number::{Expressions, Number, Numbered};
use crate::pattern::{copy_id, CopyKey, InstancePattern, InstancePatternChange, MAX_COPIES};
use modeling_module::body::BodyId;
use modeling_module::expression::{
    self, check_name, Expression, Parameter, ParameterOverrides, Values,
};
use modeling_module::number::Unit;
use modeling_module::occurrence::{isometry, placement};
use modeling_module::parameters::Parameters;
use modeling_module::placement::{MovedNumbers, Placement};
use module::{CheckError, DataSection};
use project::DataId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assembly {
    instances: Vec<Instance>,
    joints: Vec<Joint>,
    parts: Vec<InlinePart>,
    #[serde(default, skip_serializing_if = "Parameters::is_empty")]
    parameters: Parameters,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    patterns: Vec<InstancePattern>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    explosions: Vec<Explosion>,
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
    /// Placement numbers typed as expressions, which the build evaluates over `placement`.
    #[serde(default, skip_serializing_if = "Expressions::is_empty")]
    pub expressions: Expressions,
    /// Values the placed part builds with in place of its parameters' own.
    #[serde(default, skip_serializing_if = "ParameterOverrides::is_empty")]
    pub overrides: ParameterOverrides,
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
    /// The whole placement, which builds before [`Self::MoveNumbers`] wrote for every move.
    SetPlacement(Placement),
    /// Only the numbers that moved, so moves along other axes made apart both stay.
    MoveNumbers(MovedNumbers),
    SetGrounded(bool),
    SetTarget(InstanceTarget),
    Rename(String),
    SetOverrides(ParameterOverrides),
    /// Types a number as an expression, `None` leaving it its stored value.
    SetExpression(Number, Option<Expression>),
}

impl InstanceChange {
    /// Whether this change sets all that `earlier` set.
    #[must_use]
    pub fn covers(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::SetPlacement(_), Self::MoveNumbers(_)) => true,
            (Self::MoveNumbers(own), Self::MoveNumbers(earlier)) => own.covers(earlier),
            (Self::SetExpression(a, _), Self::SetExpression(b, _)) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(earlier),
        }
    }
}

impl Instance {
    pub fn apply_change(&mut self, change: InstanceChange) {
        match change {
            InstanceChange::SetPlacement(placement) => self.placement = placement,
            InstanceChange::MoveNumbers(moved) => moved.apply(&mut self.placement),
            InstanceChange::SetGrounded(grounded) => self.grounded = grounded,
            InstanceChange::SetTarget(target) => self.target = target,
            InstanceChange::Rename(name) => self.name = name,
            InstanceChange::SetExpression(number, expression) => {
                self.set_expression(number, expression);
            }
            InstanceChange::SetOverrides(overrides) => self.overrides = overrides,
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
    /// Also removes every joint with a snap on it, and takes it out of the patterns copying it.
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
    /// Adds a parameter, or sets the expression of the one with its name.
    SetParameter(Parameter),
    /// Renames a parameter and every use of it in the assembly.
    RenameParameter {
        from: String,
        to: String,
    },
    /// Removes a parameter, putting `value` where it was used.
    DeleteParameter {
        name: String,
        value: Option<String>,
    },
    AddPattern(InstancePattern),
    EditPattern {
        id: Uuid,
        change: InstancePatternChange,
    },
    /// Also takes it out of the patterns copying it.
    RemovePattern(Uuid),
    AddExplosion(Explosion),
    EditExplosion {
        id: Uuid,
        change: ExplosionChange,
    },
    RemoveExplosion(Uuid),
}

impl AssemblyTransaction {
    /// Whether this transaction makes `earlier` redundant: both set the same field of the same item.
    #[must_use]
    pub fn supersedes(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (
                Self::EditInstance { id, change },
                Self::EditInstance {
                    id: earlier_id,
                    change: earlier_change,
                },
            ) => id == earlier_id && change.covers(earlier_change),
            (
                Self::EditJoint { id, change },
                Self::EditJoint {
                    id: earlier_id,
                    change: earlier_change,
                },
            ) => id == earlier_id && change.same_field(earlier_change),
            (
                Self::EditPattern { id, change },
                Self::EditPattern {
                    id: earlier_id,
                    change: earlier_change,
                },
            ) => id == earlier_id && change.same_field(earlier_change),
            (
                Self::RenameInlinePart { data, .. },
                Self::RenameInlinePart {
                    data: earlier_data, ..
                },
            ) => data == earlier_data,
            (
                Self::EditExplosion { id, change },
                Self::EditExplosion {
                    id: earlier_id,
                    change: earlier_change,
                },
            ) => {
                id == earlier_id
                    && std::mem::discriminant(change) == std::mem::discriminant(earlier_change)
            }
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

    /// In creation order. A pattern copies only patterns before it.
    #[must_use]
    pub fn patterns(&self) -> &[InstancePattern] {
        &self.patterns
    }

    /// Whether all joints are solved together, see [`Joint::together`]. One joint saved without it
    /// keeps the assembly as it was.
    #[must_use]
    pub fn solves_together(&self) -> bool {
        self.joints.iter().all(|joint| joint.together)
    }

    /// The changes solving all joints together. With a build at hand
    /// [`BuiltAssembly::solve_together`](crate::build::BuiltAssembly::solve_together) also keeps
    /// the parts where they are.
    #[must_use]
    pub fn solve_together(&self) -> Vec<AssemblyTransaction> {
        self.joints
            .iter()
            .filter(|joint| !joint.together)
            .map(|joint| AssemblyTransaction::EditJoint {
                id: joint.id,
                change: JointChange::SetTogether(true),
            })
            .collect()
    }

    #[must_use]
    pub fn parts(&self) -> &[InlinePart] {
        &self.parts
    }

    #[must_use]
    pub fn explosions(&self) -> &[Explosion] {
        &self.explosions
    }

    #[must_use]
    pub const fn parameters(&self) -> &Parameters {
        &self.parameters
    }

    /// Instances, then joints, then patterns, that read parameter `name`, directly or through other parameters.
    #[must_use]
    pub fn parameter_uses(&self, name: &str) -> Vec<Uuid> {
        let using = self.parameters.readers(name);
        self.instances
            .iter()
            .filter(|i| i.expressions.reads_any(&using))
            .map(|i| i.id)
            .chain(
                self.joints
                    .iter()
                    .filter(|j| j.expressions.reads_any(&using))
                    .map(|j| j.id),
            )
            .chain(
                self.patterns
                    .iter()
                    .filter(|p| p.expressions.reads_any(&using))
                    .map(|p| p.id),
            )
            .collect()
    }

    /// The units of the numbers reading parameter `name`, directly or through other parameters.
    #[must_use]
    pub fn parameter_units(&self, name: &str) -> Vec<Unit> {
        let using = self.parameters.readers(name);
        let mut units = vec![];
        let expressions = self
            .instances
            .iter()
            .map(|i| &i.expressions)
            .chain(self.joints.iter().map(|j| &j.expressions))
            .chain(self.patterns.iter().map(|p| &p.expressions));
        for (number, read) in expressions.flat_map(Expressions::iter) {
            if !units.contains(&number.unit())
                && expression::names(&read.text)
                    .iter()
                    .any(|n| using.contains(n))
            {
                units.push(number.unit());
            }
        }
        units
    }

    fn expressions_mut(&mut self) -> impl Iterator<Item = &mut Expressions> {
        self.instances
            .iter_mut()
            .map(|i| &mut i.expressions)
            .chain(self.joints.iter_mut().map(|j| &mut j.expressions))
            .chain(self.patterns.iter_mut().map(|p| &mut p.expressions))
    }

    /// Whether `to` can take the place of parameter `from`, `false` when the expressions of the
    /// assembly would grow past what [`expression::may_replace`] allows, which leaves it as it is.
    #[must_use]
    pub fn may_replace_parameter(&self, from: &str, to: &str) -> bool {
        let numbers = (self.instances.iter().map(|i| &i.expressions))
            .chain(self.joints.iter().map(|j| &j.expressions))
            .chain(self.patterns.iter().map(|p| &p.expressions))
            .flat_map(|expressions| expressions.iter().map(|(_, e)| e));
        let parameters = self.parameters.iter().map(|p| &p.expression);
        let texts = parameters.chain(numbers).map(|e| e.text.as_str());
        expression::may_replace(texts, from, to)
    }

    #[must_use]
    pub fn instance(&self, id: Uuid) -> Option<&Instance> {
        self.instances.iter().find(|i| i.id == id)
    }

    #[must_use]
    pub fn joint(&self, id: Uuid) -> Option<&Joint> {
        self.joints.iter().find(|j| j.id == id)
    }

    /// Points the placements and inline parts naming data of `map` at their copies.
    pub fn remap(&mut self, map: &std::collections::HashMap<DataId, DataId>) {
        for instance in &mut self.instances {
            if let Some(copy) = map.get(&instance.source) {
                instance.source = *copy;
            }
        }
        for part in &mut self.parts {
            if let Some(copy) = map.get(&part.data) {
                part.data = *copy;
            }
        }
    }

    #[must_use]
    pub fn pattern(&self, id: Uuid) -> Option<&InstancePattern> {
        self.patterns.iter().find(|p| p.id == id)
    }

    /// The ids of the copies the pattern `id` places where all it copies is there, known without
    /// a build. None for more copies than a pattern makes.
    #[must_use]
    pub fn copies_of(&self, id: Uuid) -> Vec<Uuid> {
        // Per pattern what it copies with its copies, which a later pattern can copy.
        let mut placed: BTreeMap<Uuid, Vec<Uuid>> = BTreeMap::new();
        for pattern in &self.patterns {
            let mut all: Vec<Uuid> = Vec::new();
            for part in &pattern.parts {
                let instance = self.instance(*part).map(|instance| vec![instance.id]);
                let parts = placed.get(part).cloned().or(instance).unwrap_or_default();
                all.extend(parts);
            }
            let mut seen = BTreeSet::new();
            all.retain(|part| seen.insert(*part));
            let copied = all.len();
            let count = pattern.kind.count().clamp(1, MAX_COPIES);
            if (count - 1) as usize * copied <= MAX_COPIES as usize {
                let keys = (1..count).map(CopyKey::Index);
                for key in keys.filter(|key| !pattern.skipped.contains(key)) {
                    for part in 0..copied {
                        all.push(copy_id(pattern.id, &key, all[part]));
                    }
                }
            }
            if pattern.id == id {
                return all.split_off(copied);
            }
            placed.insert(pattern.id, all);
        }
        Vec::new()
    }

    /// The patterns that go with `ids`, instances or patterns: those copying nothing else,
    /// directly or through another one of them, and the ones among `ids` themselves.
    #[must_use]
    pub fn patterns_going_with(&self, ids: &[Uuid]) -> Vec<Uuid> {
        let mut gone = ids.to_vec();
        for pattern in &self.patterns {
            if pattern.parts.iter().all(|p| gone.contains(p)) {
                gone.push(pattern.id);
            }
        }
        gone.retain(|p| self.pattern(*p).is_some());
        gone
    }

    #[must_use]
    pub fn explosion(&self, id: Uuid) -> Option<&Explosion> {
        self.explosions.iter().find(|e| e.id == id)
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

    /// Grounds or ungrounds `id`, grounding it where `built` places it so the joints placing it keep holding.
    #[must_use]
    pub fn toggle_ground(&self, id: Uuid, built: &BuiltAssembly) -> Vec<AssemblyTransaction> {
        let Some(instance) = self.instance(id) else {
            return Vec::new();
        };
        let placed = built
            .placement(id)
            .filter(|placed| !instance.grounded && *placed != isometry(&instance.placement));
        placed
            .map_or_default(|placed| instance.placed_at(placement(&placed)))
            .into_iter()
            .map(|change| AssemblyTransaction::EditInstance { id, change })
            .chain([AssemblyTransaction::EditInstance {
                id,
                change: InstanceChange::SetGrounded(!instance.grounded),
            }])
            .collect()
    }
}

impl Assembly {
    /// Takes `id`, an instance or a pattern, out of every pattern copying it, with the patterns that then copy nothing.
    fn take_from_patterns(&mut self, id: Uuid) {
        let gone = self.patterns_going_with(&[id]);
        self.patterns.retain(|p| !gone.contains(&p.id));
        for pattern in &mut self.patterns {
            pattern.parts.retain(|p| *p != id && !gone.contains(p));
        }
    }

    fn apply_change(&mut self, args: AssemblyTransaction) {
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
                self.take_from_patterns(id);
                self.instances.retain(|i| i.id != id);
                self.joints.retain(|j| !j.uses(id));
            }
            AssemblyTransaction::AddPattern(pattern) => {
                if self.pattern(pattern.id).is_none() {
                    self.patterns.push(pattern);
                }
            }
            AssemblyTransaction::EditPattern { id, change } => {
                if let Some(pattern) = self.patterns.iter_mut().find(|p| p.id == id) {
                    pattern.apply_change(change);
                }
            }
            AssemblyTransaction::RemovePattern(id) => self.take_from_patterns(id),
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
            AssemblyTransaction::SetParameter(parameter) => self.parameters.set(parameter),
            AssemblyTransaction::RenameParameter { from, to } => {
                if self.may_replace_parameter(&from, &to) && self.parameters.rename(&from, &to) {
                    for expressions in self.expressions_mut() {
                        expressions.replace_name(&from, &to);
                    }
                }
            }
            AssemblyTransaction::DeleteParameter { name, value } => {
                let fits = |value: &String| self.may_replace_parameter(&name, value);
                if !value.as_ref().is_none_or(fits) {
                    return;
                }
                self.parameters.delete(&name);
                if let Some(value) = value {
                    for expressions in self.expressions_mut() {
                        expressions.replace_name(&name, &value);
                    }
                    self.instances.iter_mut().for_each(Numbered::settle);
                    self.joints.iter_mut().for_each(Numbered::settle);
                    self.patterns.iter_mut().for_each(Numbered::settle);
                }
            }
            AssemblyTransaction::AddExplosion(explosion) => {
                if self.explosion(explosion.id).is_none() {
                    self.explosions.push(explosion);
                }
            }
            AssemblyTransaction::EditExplosion { id, change } => {
                if let Some(explosion) = self.explosions.iter_mut().find(|e| e.id == id) {
                    explosion.apply_change(change);
                }
            }
            AssemblyTransaction::RemoveExplosion(id) => self.explosions.retain(|e| e.id != id),
        }
    }
}

impl DataSection for Assembly {
    type Args = AssemblyTransaction;

    /// Applies `args`, then stores the values the expressions have now.
    fn apply(&mut self, args: Self::Args) {
        self.apply_change(args);
        let values = Values::new(&self.parameters);
        for instance in &mut self.instances {
            instance.sync(&values);
        }
        for joint in &mut self.joints {
            joint.sync(&values);
        }
        for pattern in &mut self.patterns {
            pattern.sync(&values);
        }
    }

    fn check(args: &Self::Args) -> Result<(), CheckError> {
        match args {
            AssemblyTransaction::SetParameter(parameter) => check_name(&parameter.name),
            AssemblyTransaction::RenameParameter { to, .. } => check_name(to),
            AssemblyTransaction::DeleteParameter { value, .. } => {
                value.as_deref().map_or(Ok(()), check_name)
            }
            _ => Ok(()),
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            AssemblyTransaction::AddInstance(instance) if !instance.name.is_empty() => {
                return format!("Insert {}", instance.name);
            }
            AssemblyTransaction::AddInstance(_) => "Insert",
            AssemblyTransaction::EditInstance { change, .. } => match change {
                InstanceChange::SetPlacement(_)
                | InstanceChange::MoveNumbers(_)
                | InstanceChange::SetExpression(..) => "Move part",
                InstanceChange::SetGrounded(true) => "Ground part",
                InstanceChange::SetGrounded(false) => "Unground part",
                InstanceChange::SetTarget(_) => "Set placed body",
                InstanceChange::Rename(_) => "Rename part",
                InstanceChange::SetOverrides(_) => "Set part parameters",
            },
            AssemblyTransaction::RemoveInstance(_) => "Remove part",
            AssemblyTransaction::AddJoint(_) => "Add joint",
            AssemblyTransaction::EditJoint {
                change: JointChange::Rename(_),
                ..
            } => "Rename joint",
            AssemblyTransaction::EditJoint {
                change: JointChange::SetTogether(_),
                ..
            } => "Solve joints together",
            AssemblyTransaction::EditJoint { .. } => "Edit joint",
            AssemblyTransaction::RemoveJoint(_) => "Delete joint",
            AssemblyTransaction::AddInlinePart(_) => "New part",
            AssemblyTransaction::RenameInlinePart { .. } => "Rename part",
            AssemblyTransaction::RemoveInlinePart(_) => "Delete part",
            AssemblyTransaction::SetParameter(_) => "Set parameter",
            AssemblyTransaction::RenameParameter { .. } => "Rename parameter",
            AssemblyTransaction::DeleteParameter { .. } => "Delete parameter",
            AssemblyTransaction::AddPattern(_) => "Add pattern",
            AssemblyTransaction::EditPattern {
                change: InstancePatternChange::Rename(_),
                ..
            } => "Rename pattern",
            AssemblyTransaction::EditPattern { .. } => "Edit pattern",
            AssemblyTransaction::RemovePattern(_) => "Delete pattern",
            AssemblyTransaction::AddExplosion(_) => "Add exploded view",
            AssemblyTransaction::EditExplosion {
                change: ExplosionChange::Rename(_),
                ..
            } => "Rename exploded view",
            AssemblyTransaction::EditExplosion { .. } => "Edit exploded view",
            AssemblyTransaction::RemoveExplosion(_) => "Delete exploded view",
        }
        .into()
    }
}
