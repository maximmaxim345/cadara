//! The persistent data of an assembly: its instances, joints, patterns, inline parts and exploded views.

use crate::build::BuiltAssembly;
use crate::explosion::{Explosion, ExplosionChange};
use crate::flexible::{Flexible, Position};
use crate::joint::{Joint, JointChange};
use crate::motion_link::{MotionLink, MotionLinkChange};
use crate::number::{Expressions, Number, Numbered};
use crate::pattern::{copy_id, CopyKey, InstancePattern, InstancePatternChange, MAX_COPIES};
use crate::session::DraftItem;
use modeling_module::body::BodyId;
use modeling_module::expression::{
    self, check_name, AngleUnit, Expression, LengthUnit, Parameter, ParameterOverrides, Units,
    Values,
};
use modeling_module::occurrence::{isometry, placement};
use modeling_module::operation::import::FilePart;
use modeling_module::parameters::Parameters;
use modeling_module::persistent_data::Formulas;
use modeling_module::placement::{MovedNumbers, Placement};
use module::{CheckError, DataSection};
use project::{AttachmentId, DataId};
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<ImportedFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    motion_links: Vec<MotionLink>,
    /// What plain numbers are in and values show in, also in the inline parts.
    #[serde(default, skip_serializing_if = "is_default_units")]
    units: Units,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes a reference
fn is_default_units(units: &Units) -> bool {
    *units == Units::default()
}

/// A file whose assembly this one was imported from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ImportedFile {
    pub id: Uuid,
    pub attachment: AttachmentId,
    pub file_name: String,
    /// The assembly of the file, `None` for all the file places outside of any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<FilePart>,
    /// Names of the other files parts of this one lie in, which the import left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_files: Vec<String>,
}

/// The placement in a file an instance was imported from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileOrigin {
    /// The [`ImportedFile`] of the assembly.
    pub file: Uuid,
    /// The name the file gives the placement, empty when it gives none.
    pub occurrence: String,
    /// How many placements of the same name the assembly of the file holds before it.
    pub nth: u32,
    /// Where the file places it, to tell whether the instance was moved since.
    pub placement: Placement,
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
    /// Where an imported instance comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Box<FileOrigin>>,
    /// Where the joints of the placed assembly stand for this instance, `None` for a rigid one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flexible: Option<Flexible>,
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
    /// The whole table, which only builds before [`Self::ChangeOverrides`] wrote, for every value.
    SetOverrides(ParameterOverrides),
    /// Only the parameters whose value changed, so those set apart both stay. `None` for one that
    /// follows the part again.
    ChangeOverrides(BTreeMap<Uuid, Option<Expression>>),
    /// Types a number as an expression, `None` leaving it its stored value.
    SetExpression(Number, Option<Expression>),
    /// Lets the joints of the placed assembly stand elsewhere for this instance only, or makes it
    /// rigid without its positions.
    SetFlexible(bool),
    /// Moves one joint of a flexible instance, a rigid one staying as it is.
    SetPosition(Position),
    /// Notes where a new file places the instance, `None` when it no longer does.
    SetOrigin(Option<Box<FileOrigin>>),
}

impl InstanceChange {
    /// Whether this change sets all that `earlier` set.
    #[must_use]
    pub fn covers(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::SetPlacement(_), Self::MoveNumbers(_))
            | (Self::SetOverrides(_), Self::ChangeOverrides(_)) => true,
            (Self::MoveNumbers(own), Self::MoveNumbers(earlier)) => own.covers(earlier),
            (Self::ChangeOverrides(own), Self::ChangeOverrides(earlier)) => {
                earlier.keys().all(|parameter| own.contains_key(parameter))
            }
            (Self::SetExpression(a, _), Self::SetExpression(b, _)) => a == b,
            (Self::SetPosition(a), Self::SetPosition(b)) => a.same_number(b),
            _ => std::mem::discriminant(self) == std::mem::discriminant(earlier),
        }
    }

    /// The table `overrides` once this change applies, `None` for a change of something else.
    #[must_use]
    pub fn overrides(&self, mut overrides: ParameterOverrides) -> Option<ParameterOverrides> {
        match self {
            Self::SetOverrides(set) => return Some(set.clone()),
            Self::ChangeOverrides(changed) => change_overrides(&mut overrides, changed.clone()),
            _ => return None,
        }
        Some(overrides)
    }
}

fn change_overrides(
    overrides: &mut ParameterOverrides,
    changed: BTreeMap<Uuid, Option<Expression>>,
) {
    for (parameter, value) in changed {
        match value {
            Some(value) => overrides.insert(parameter, value),
            None => overrides.remove(&parameter),
        };
    }
}

impl Instance {
    /// The edit giving this instance `overrides`, `None` when it has them.
    #[must_use]
    pub fn change_overrides(&self, overrides: ParameterOverrides) -> Option<AssemblyTransaction> {
        let has = &self.overrides;
        let reset = has.keys().filter(|p| !overrides.contains_key(p));
        let mut changed: BTreeMap<_, _> = reset.map(|p| (*p, None)).collect();
        let set = overrides.into_iter();
        let set = set.filter(|(parameter, value)| has.get(parameter) != Some(value));
        changed.extend(set.map(|(parameter, value)| (parameter, Some(value))));
        (!changed.is_empty()).then_some(AssemblyTransaction::EditInstance {
            id: self.id,
            change: InstanceChange::ChangeOverrides(changed),
        })
    }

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
            InstanceChange::ChangeOverrides(changed) => {
                change_overrides(&mut self.overrides, changed);
            }
            InstanceChange::SetFlexible(true) => {
                self.flexible.get_or_insert_default();
            }
            InstanceChange::SetFlexible(false) => self.flexible = None,
            InstanceChange::SetPosition(to) => {
                if let Some(flexible) = &mut self.flexible {
                    flexible.set(&to.path, to.joint, to.number, to.value);
                }
            }
            InstanceChange::SetOrigin(origin) => self.origin = origin,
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
    /// Also removes every joint with a snap on it and the motion links of those, and takes it out
    /// of the patterns copying it.
    RemoveInstance(Uuid),
    AddJoint(Joint),
    EditJoint {
        id: Uuid,
        change: JointChange,
    },
    /// Also removes the motion links of the joint.
    RemoveJoint(Uuid),
    AddMotionLink(MotionLink),
    EditMotionLink {
        id: Uuid,
        change: MotionLinkChange,
    },
    RemoveMotionLink(Uuid),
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
    /// Sets the unit of lengths, also in the inline parts. Formulas keep the one they were typed in.
    SetLengthUnit(LengthUnit),
    /// Sets the unit of angles, like [`Self::SetLengthUnit`].
    SetAngleUnit(AngleUnit),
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
    /// Notes a file the assembly is imported from.
    AddFile(ImportedFile),
    /// Takes the place of the noted file with its id as a whole.
    ReplaceFile(ImportedFile),
}

impl AssemblyTransaction {
    /// What a new assembly records to show lengths in `length`, `None` for the unit it has anyway.
    #[must_use]
    pub fn start_in(length: LengthUnit) -> Option<Self> {
        (length != Units::default().length).then_some(Self::SetLengthUnit(length))
    }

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
            ) => {
                // Each motion can clamp the joint to its limits, even when the next one has none.
                id == earlier_id
                    && !matches!(change, JointChange::SetKind(_))
                    && change.same_field(earlier_change)
            }
            (
                Self::EditPattern { id, change },
                Self::EditPattern {
                    id: earlier_id,
                    change: earlier_change,
                },
            ) => id == earlier_id && change.same_field(earlier_change),
            (
                Self::EditMotionLink { id, change },
                Self::EditMotionLink {
                    id: earlier_id,
                    change: earlier_change,
                },
            ) => {
                id == earlier_id
                    && std::mem::discriminant(change) == std::mem::discriminant(earlier_change)
            }
            (
                Self::RenameInlinePart { data, .. },
                Self::RenameInlinePart {
                    data: earlier_data, ..
                },
            ) => data == earlier_data,
            (Self::SetLengthUnit(_), Self::SetLengthUnit(_))
            | (Self::SetAngleUnit(_), Self::SetAngleUnit(_)) => true,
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

    /// In creation order, which is the order they apply in.
    #[must_use]
    pub fn motion_links(&self) -> &[MotionLink] {
        &self.motion_links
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

    /// The files the assembly was imported from.
    #[must_use]
    pub fn files(&self) -> &[ImportedFile] {
        &self.files
    }

    #[must_use]
    pub fn explosions(&self) -> &[Explosion] {
        &self.explosions
    }

    #[must_use]
    pub const fn parameters(&self) -> &Parameters {
        &self.parameters
    }

    /// What plain numbers are in and values show in, also in the inline parts.
    #[must_use]
    pub const fn units(&self) -> Units {
        self.units
    }

    /// The changes showing the assembly in `units`, none where it already does.
    #[must_use]
    pub fn change_units(&self, units: Units) -> Vec<AssemblyTransaction> {
        let length = (units.length != self.units.length)
            .then_some(AssemblyTransaction::SetLengthUnit(units.length));
        let angle = (units.angle != self.units.angle)
            .then_some(AssemblyTransaction::SetAngleUnit(units.angle));
        length.into_iter().chain(angle).collect()
    }

    /// The parameters with the numbers reading them, with `draft` in place of its item.
    #[must_use]
    pub fn formulas<'a>(&'a self, draft: Option<&'a DraftItem>) -> Formulas<'a> {
        let drafted = draft.map(|draft| (draft.id(), draft.expressions()));
        let new = drafted.filter(|(id, _)| {
            self.instance(*id).is_none() && self.joint(*id).is_none() && self.pattern(*id).is_none()
        });
        let instances = self.instances.iter().map(|i| (i.id, Some(&i.expressions)));
        let joints = self.joints.iter().map(|j| (j.id, Some(&j.expressions)));
        let patterns = self.patterns.iter().map(|p| (p.id, Some(&p.expressions)));
        let inputs = instances
            .chain(joints)
            .chain(patterns)
            .map(|(id, own)| match drafted {
                Some((drafted, expressions)) if drafted == id => expressions,
                _ => own,
            })
            .chain(new.map(|(_, expressions)| expressions))
            .flatten()
            .flat_map(Expressions::iter)
            .map(|(number, expression)| (number.unit(), expression))
            .collect();
        Formulas {
            table: &self.parameters,
            outer: &[],
            inputs,
            parts: vec![],
        }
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

    /// The placements of the part `source` that set one of its parameters `own` to a value naming
    /// `name`, which reads the part's parameter of that name, else for an inline part the assembly's.
    pub fn overrides_naming<'a, 'b>(
        &'a self,
        source: DataId,
        own: &'b [Parameter],
        name: &'b str,
    ) -> impl Iterator<Item = &'a Instance> + use<'a, 'b> {
        let placed = self.instances.iter().filter(move |i| i.source == source);
        placed.filter(move |instance| {
            let mut set = instance.overrides.iter();
            set.any(|(id, value)| {
                own.iter().any(|p| p.id == *id)
                    && expression::names(&value.text).iter().any(|n| n == name)
            })
        })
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

    /// Leaves what a copy of a document with the data `own` holds of this assembly.
    pub(crate) fn settle(&mut self, own: &[DataId]) {
        self.parts.retain(|part| own.contains(&part.data));
        let origins = self.instances.iter().filter_map(|i| i.origin.as_ref());
        let used: BTreeSet<Uuid> = origins.map(|origin| origin.file).collect();
        self.files.retain(|file| used.contains(&file.id));
    }

    /// The transactions that make this assembly of an empty one.
    pub(crate) fn writes(&self) -> Vec<AssemblyTransaction> {
        use AssemblyTransaction as T;
        // Named field by field, so a new field can't be left out of the copy.
        let Self {
            instances,
            joints,
            parts,
            parameters,
            patterns,
            explosions,
            files,
            motion_links,
            units,
        } = self;
        let Units { length, angle } = *units;
        let start = Units::default();
        // The parameters go first, since each transaction stores the values they give the others.
        let units = [
            (length != start.length).then_some(T::SetLengthUnit(length)),
            (angle != start.angle).then_some(T::SetAngleUnit(angle)),
        ];
        (units.into_iter().flatten())
            .chain(parameters.iter().cloned().map(T::SetParameter))
            .chain(files.iter().cloned().map(T::AddFile))
            .chain(parts.iter().cloned().map(T::AddInlinePart))
            .chain(instances.iter().cloned().map(T::AddInstance))
            .chain(joints.iter().cloned().map(T::AddJoint))
            .chain(motion_links.iter().cloned().map(T::AddMotionLink))
            .chain(patterns.iter().cloned().map(T::AddPattern))
            .chain(explosions.iter().cloned().map(T::AddExplosion))
            .collect()
    }

    #[must_use]
    pub fn pattern(&self, id: Uuid) -> Option<&InstancePattern> {
        self.patterns.iter().find(|p| p.id == id)
    }

    /// The ids of the copies the pattern `id` places where all it copies is there, known without
    /// a build. None for more copies than a pattern makes. `None` where only a build knows them,
    /// as for a pattern that fills holes.
    #[must_use]
    pub fn copies_of(&self, id: Uuid) -> Option<Vec<Uuid>> {
        // Per pattern what it copies with its copies, which a later pattern can copy.
        let mut placed: BTreeMap<Uuid, Option<Vec<Uuid>>> = BTreeMap::new();
        for pattern in &self.patterns {
            let all = self.placed_by(pattern, &placed);
            if pattern.id == id {
                return all.map(|(mut all, copied)| all.split_off(copied));
            }
            placed.insert(pattern.id, all.map(|(all, _)| all));
        }
        None
    }

    /// What `pattern` copies and its copies behind it, with how many it copies.
    fn placed_by(
        &self,
        pattern: &InstancePattern,
        placed: &BTreeMap<Uuid, Option<Vec<Uuid>>>,
    ) -> Option<(Vec<Uuid>, usize)> {
        let mut all: Vec<Uuid> = Vec::new();
        for part in &pattern.parts {
            match placed.get(part) {
                Some(parts) => all.extend(parts.as_ref()?),
                None => all.extend(self.instance(*part).map(|instance| instance.id)),
            }
        }
        let mut seen = BTreeSet::new();
        all.retain(|part| seen.insert(*part));
        let copied = all.len();
        let count = pattern.kind.count()?.clamp(1, MAX_COPIES);
        if (count - 1) as usize * copied <= MAX_COPIES as usize {
            let keys = (1..count).map(CopyKey::Index);
            for key in keys.filter(|key| !pattern.skipped.contains(key)) {
                for part in 0..copied {
                    all.push(copy_id(pattern.id, &key, all[part]));
                }
            }
        }
        Some((all, copied))
    }

    /// This assembly with `pattern` in place of the one with its id, `None` when it has none.
    pub(crate) fn with_pattern(&self, pattern: &InstancePattern) -> Option<Self> {
        let mut next = self.clone();
        *next.patterns.iter_mut().find(|p| p.id == pattern.id)? = pattern.clone();
        Some(next)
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

    pub(crate) fn instance_mut(&mut self, id: Uuid) -> Option<&mut Instance> {
        self.instances.iter_mut().find(|i| i.id == id)
    }

    pub(crate) fn joint_mut(&mut self, id: Uuid) -> Option<&mut Joint> {
        self.joints.iter_mut().find(|j| j.id == id)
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
            .saturating_add(1)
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
        let mut edits = if instance.grounded {
            Vec::new()
        } else {
            self.stay_as_shown(id, built)
        };
        edits.push(AssemblyTransaction::EditInstance {
            id,
            change: InstanceChange::SetGrounded(!instance.grounded),
        });
        edits
    }

    /// Stores for the instance `id` the place where `built` shows it, no edits when it has that.
    pub(crate) fn stay_as_shown(
        &self,
        id: Uuid,
        built: &BuiltAssembly,
    ) -> Vec<AssemblyTransaction> {
        let Some(instance) = self.instance(id) else {
            return Vec::new();
        };
        let moved = built
            .placement(id)
            .filter(|shown| *shown != isometry(&instance.placement));
        let changes = moved.map_or_default(|shown| instance.placed_at(placement(&shown)));
        let changes = changes.into_iter();
        changes
            .map(|change| AssemblyTransaction::EditInstance { id, change })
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

    /// Removes the motion links with a joint that is gone.
    fn drop_loose_links(&mut self) {
        let joints = &self.joints;
        self.motion_links.retain(|link| {
            let mut sides = link.motion.sides.iter().flatten();
            sides.all(|side| joints.iter().any(|joint| joint.id == side.joint))
        });
    }

    /// Deletes parameter `name`, with `value` in its place where the assembly's numbers read it.
    fn delete_parameter(&mut self, name: &str, value: Option<&str>) {
        if !value.is_none_or(|value| self.may_replace_parameter(name, value)) {
            return;
        }
        self.parameters.delete(name);
        if let Some(value) = value {
            for expressions in self.expressions_mut() {
                expressions.replace_name(name, value);
            }
            self.instances.iter_mut().for_each(Numbered::settle);
            self.joints.iter_mut().for_each(Numbered::settle);
            self.patterns.iter_mut().for_each(Numbered::settle);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn apply_change(&mut self, args: AssemblyTransaction) {
        match args {
            AssemblyTransaction::SetLengthUnit(length) => self.units.length = length,
            AssemblyTransaction::SetAngleUnit(angle) => self.units.angle = angle,
            AssemblyTransaction::AddInstance(instance) => {
                if self.instance(instance.id).is_none() {
                    self.instances.push(instance);
                }
            }
            AssemblyTransaction::EditInstance { id, change } => {
                if let Some(instance) = self.instance_mut(id) {
                    instance.apply_change(change);
                }
            }
            AssemblyTransaction::RemoveInstance(id) => {
                self.take_from_patterns(id);
                self.instances.retain(|i| i.id != id);
                self.joints.retain(|j| !j.uses(id));
                self.drop_loose_links();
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
                if let Some(joint) = self.joint_mut(id) {
                    joint.apply_change(change);
                }
            }
            AssemblyTransaction::RemoveJoint(id) => {
                self.joints.retain(|j| j.id != id);
                self.drop_loose_links();
            }
            AssemblyTransaction::AddMotionLink(link) => {
                if self.motion_link(link.id).is_none() {
                    self.motion_links.push(link);
                }
            }
            AssemblyTransaction::EditMotionLink { id, change } => {
                if let Some(link) = self.motion_links.iter_mut().find(|l| l.id == id) {
                    link.apply_change(change);
                }
            }
            AssemblyTransaction::RemoveMotionLink(id) => self.motion_links.retain(|l| l.id != id),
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
            AssemblyTransaction::AddFile(file) => {
                if self.files.iter().all(|f| f.id != file.id) {
                    self.files.push(file);
                }
            }
            AssemblyTransaction::ReplaceFile(file) => {
                if let Some(noted) = self.files.iter_mut().find(|f| f.id == file.id) {
                    *noted = file;
                }
            }
            AssemblyTransaction::SetParameter(parameter) => self.parameters.set(parameter),
            AssemblyTransaction::RenameParameter { from, to } => {
                if self.may_replace_parameter(&from, &to) && self.parameters.rename(&from, &to) {
                    for expressions in self.expressions_mut() {
                        expressions.replace_name(&from, &to);
                    }
                }
            }
            AssemblyTransaction::DeleteParameter { name, value } => {
                self.delete_parameter(&name, value.as_deref());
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
                InstanceChange::SetOverrides(_) | InstanceChange::ChangeOverrides(_) => {
                    "Set part parameters"
                }
                InstanceChange::SetFlexible(true) => "Make flexible",
                InstanceChange::SetFlexible(false) => "Make rigid",
                InstanceChange::SetPosition(Position { value: None, .. }) => "Reset position",
                InstanceChange::SetPosition(_) => "Set position",
                InstanceChange::SetOrigin(_) => "Replace file",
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
            AssemblyTransaction::AddMotionLink(_) => "Add motion link",
            AssemblyTransaction::EditMotionLink {
                change: MotionLinkChange::Rename(_),
                ..
            } => "Rename motion link",
            AssemblyTransaction::EditMotionLink { .. } => "Edit motion link",
            AssemblyTransaction::RemoveMotionLink(_) => "Delete motion link",
            AssemblyTransaction::AddInlinePart(_) => "New part",
            AssemblyTransaction::RenameInlinePart { .. } => "Rename part",
            AssemblyTransaction::RemoveInlinePart(_) => "Delete part",
            AssemblyTransaction::SetParameter(_) => "Set parameter",
            AssemblyTransaction::RenameParameter { .. } => "Rename parameter",
            AssemblyTransaction::DeleteParameter { .. } => "Delete parameter",
            AssemblyTransaction::SetLengthUnit(unit) => {
                return format!("Length unit: {}", unit.name());
            }
            AssemblyTransaction::SetAngleUnit(unit) => {
                return format!("Angle unit: {}", unit.name());
            }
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
            AssemblyTransaction::AddFile(_) => "Import file",
            AssemblyTransaction::ReplaceFile(_) => "Replace file",
        }
        .into()
    }
}
