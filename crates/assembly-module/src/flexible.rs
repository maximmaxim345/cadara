//! Flexible instances: a placed assembly whose joints stand elsewhere than in its own document.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use crate::build::BuiltAssembly;
use crate::joint::{Joint, JointChange, Snap};
use crate::number::{Number, Numbered};
use crate::opened::id_inside;
use modeling_module::expression::ParameterOverrides;
use serde::{Deserialize, Deserializer, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// Where the joints of a placed assembly stand for one instance. A joint without a value follows
/// its document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Flexible {
    /// Sorted by path and joint, one per joint.
    #[serde(deserialize_with = "sorted")]
    values: Vec<PlacedValue>,
}

fn sorted<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<PlacedValue>, D::Error> {
    let mut read = Flexible::default();
    for value in Vec::<PlacedValue>::deserialize(from)? {
        for number in Number::JOINT {
            if let Some(at) = value.get(number) {
                read.set(&value.path, value.joint, number, Some(at));
            }
        }
    }
    Ok(read.values)
}

/// Where one number of a joint of a flexible instance goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Position {
    /// See [`PlacedValue::path`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<Uuid>,
    pub joint: Uuid,
    /// One the joint leaves free, others change nothing.
    pub number: Number,
    /// `None` lets the joint follow its document again.
    pub value: Option<f64>,
}

impl Eq for Position {}

impl Hash for Position {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (&self.path, self.joint, self.number).hash(state);
        self.value.map(f64::to_bits).hash(state);
    }
}

impl Position {
    #[must_use]
    pub fn same_number(&self, other: &Self) -> bool {
        self.path == other.path && self.joint == other.joint && self.number == other.number
    }
}

/// The numbers one joint has for an instance, `None` where it keeps its document's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlacedValue {
    /// The instances from the placed assembly down to the one holding the joint, empty for a
    /// joint of the placed assembly itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<Uuid>,
    pub joint: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<f64>,
    /// Shifts along [`JointAxis::across`](crate::joint::JointAxis::across).
    #[serde(default, skip_serializing_if = "none_across")]
    pub across: [Option<f64>; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction_deg: Option<f64>,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde hands the field over by reference"
)]
const fn none_across(across: &[Option<f64>; 2]) -> bool {
    matches!(across, [None, None])
}

impl Eq for PlacedValue {}

impl Hash for PlacedValue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (&self.path, self.joint).hash(state);
        Number::JOINT
            .map(|number| self.get(number).map(f64::to_bits))
            .hash(state);
    }
}

impl PlacedValue {
    #[must_use]
    pub const fn get(&self, number: Number) -> Option<f64> {
        match number {
            Number::Angle => self.angle_deg,
            Number::Offset => self.offset,
            Number::Across(i) => self.across[i],
            Number::Tilt => self.tilt_deg,
            Number::Direction => self.direction_deg,
            Number::Position(_) | Number::Rotation(_) | Number::Count | Number::Spacing => None,
        }
    }

    const fn set(&mut self, number: Number, value: Option<f64>) {
        match number {
            Number::Angle => self.angle_deg = value,
            Number::Offset => self.offset = value,
            Number::Across(i) => self.across[i] = value,
            Number::Tilt => self.tilt_deg = value,
            Number::Direction => self.direction_deg = value,
            Number::Position(_) | Number::Rotation(_) | Number::Count | Number::Spacing => {}
        }
    }

    /// Without the values `joint` leaves no motion for.
    fn moving(&self, joint: &Joint) -> Self {
        let mut moving = self.clone();
        for number in Number::JOINT {
            if !joint.frees(number) {
                moving.set(number, None);
            }
        }
        moving
    }

    /// Whether `joint` has another value itself.
    #[allow(clippy::float_cmp, reason = "equal values build the same")]
    fn changes(&self, joint: &Joint) -> bool {
        Number::JOINT.into_iter().any(|number| {
            let own = (joint.expressions.get(number).is_none())
                .then(|| joint.value(number))
                .flatten();
            self.get(number).is_some_and(|value| own != Some(value))
        })
    }

    fn is_empty(&self) -> bool {
        Number::JOINT
            .iter()
            .all(|number| self.get(*number).is_none())
    }
}

impl Flexible {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &PlacedValue> {
        self.values.iter()
    }

    fn find(&self, path: &[Uuid], joint: Uuid) -> Result<usize, usize> {
        self.values
            .binary_search_by(|value| (&value.path[..], value.joint).cmp(&(path, joint)))
    }

    /// The value `joint` has at `path`, `None` where it follows its document.
    #[must_use]
    pub fn get(&self, path: &[Uuid], joint: Uuid, number: Number) -> Option<f64> {
        let index = self.find(path, joint).ok()?;
        self.values[index].get(number)
    }

    /// Gives `joint` at `path` a value of its own, `None` letting it follow its document again.
    pub fn set(&mut self, path: &[Uuid], joint: Uuid, number: Number, value: Option<f64>) {
        let index = self.find(path, joint).unwrap_or_else(|index| {
            let value = PlacedValue {
                path: path.to_vec(),
                joint,
                ..PlacedValue::default()
            };
            self.values.insert(index, value);
            index
        });
        self.values[index].set(number, value);
        if self.values[index].is_empty() {
            self.values.remove(index);
        }
    }

    /// The changes giving an instance the positions `to` in place of these.
    #[must_use]
    pub fn changes_to(&self, to: &Self) -> Vec<InstanceChange> {
        let gone = (self.values.iter()).filter(|v| to.find(&v.path, v.joint).is_err());
        (to.values.iter().chain(gone))
            .flat_map(|at| Number::JOINT.map(|number| (at, number)))
            .filter_map(|(at, number)| {
                let value = to.get(&at.path, at.joint, number);
                (value != self.get(&at.path, at.joint, number)).then(|| {
                    InstanceChange::SetPosition(Position {
                        path: at.path.clone(),
                        joint: at.joint,
                        number,
                        value,
                    })
                })
            })
            .collect()
    }

    /// The values that change how `assembly` builds, the same for all that build the same, none
    /// when all are what its joints have. One for a joint that is gone or no longer moves that way
    /// changes nothing.
    #[must_use]
    pub fn effective(&self, assembly: &Assembly) -> Self {
        let mut changes = false;
        let values = self.values.iter().filter_map(|value| {
            let moving = if let Some(inner) = value.path.first() {
                assembly.instance(*inner)?.flexible.as_ref()?;
                changes = true;
                value.clone()
            } else {
                let joint = assembly.joint(value.joint)?;
                let moving = value.moving(joint);
                changes |= moving.changes(joint);
                moving
            };
            (!moving.is_empty()).then_some(moving)
        });
        let values = values.collect();
        if changes {
            Self { values }
        } else {
            Self::default()
        }
    }

    /// The numbers that have a value, with the joints as the placed assembly knows them, see
    /// [`id_inside`].
    pub(crate) fn numbers(&self) -> impl Iterator<Item = (Uuid, Number)> + '_ {
        self.values.iter().flat_map(|value| {
            let joint = (value.path.iter().rev())
                .fold(value.joint, |inner, instance| id_inside(*instance, inner));
            let set = Number::JOINT.into_iter();
            set.filter(|number| value.get(*number).is_some())
                .map(move |number| (joint, number))
        })
    }
}

impl Joint {
    /// Whether the joint leaves `number` free.
    #[must_use]
    pub const fn frees(&self, number: Number) -> bool {
        self.kind.leaves(number)
    }
}

impl Assembly {
    /// The changes making the instance `id` `flexible`, or rigid without its positions, that leave
    /// what joints hold on its parts, and on those of its copies, as it lies against them. `built` is a build of this assembly.
    #[must_use]
    pub fn switched(
        &self,
        id: Uuid,
        flexible: bool,
        built: &BuiltAssembly,
    ) -> Vec<AssemblyTransaction> {
        let parts = (built.model.occurrences.iter())
            .filter(|o| o.copy.map_or(o.id, |copy| copy.instance) == id);
        let snaps = parts.flat_map(|part| {
            (self.joints().iter()).flat_map(move |joint| {
                let switched = |snap: &Option<Box<Snap>>| {
                    let snap = snap.as_deref().filter(|snap| snap.instance == part.id)?;
                    Some(Some(Box::new(snap.switched(part, flexible)?)))
                };
                let first = switched(&joint.first).map(JointChange::SetFirst);
                let second = switched(&joint.second).map(JointChange::SetSecond);
                (first.into_iter().chain(second)).map(|change| AssemblyTransaction::EditJoint {
                    id: joint.id,
                    change,
                })
            })
        });
        let change = InstanceChange::SetFlexible(flexible);
        std::iter::once(AssemblyTransaction::EditInstance { id, change })
            .chain(snaps)
            .collect()
    }

    /// The assembly as an instance with `flexible` places it: its joints at those values, held
    /// within their limits, in place of their own and of their expressions. A value of a joint
    /// farther down goes to the instance leading there, unless that one is rigid.
    #[must_use]
    pub fn flexed(&self, flexible: &Flexible) -> Cow<'_, Self> {
        let effective = flexible.effective(self);
        if effective.is_empty() {
            return Cow::Borrowed(self);
        }
        let mut flexed = self.clone();
        for value in &effective.values {
            for number in Number::JOINT {
                let Some(at) = value.get(number) else {
                    continue;
                };
                if let Some((inner, path)) = value.path.split_first() {
                    let inner = flexed.instance_mut(*inner);
                    if let Some(own) = inner.and_then(|i| i.flexible.as_mut()) {
                        own.set(path, value.joint, number, Some(at));
                    }
                } else if let Some(joint) = flexed.joint_mut(value.joint) {
                    joint.set_expression(number, None);
                    joint.set_value(number, at);
                }
            }
        }
        Cow::Owned(flexed)
    }
}

static NO_OVERRIDES: ParameterOverrides = BTreeMap::new();

/// What an instance builds its source with in place of the source's own values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacedWith<'a> {
    /// Values of a placed part's parameters.
    pub overrides: &'a ParameterOverrides,
    /// Where the joints of a placed assembly stand, `None` for a rigid instance.
    pub flexible: Option<&'a Flexible>,
}

impl PlacedWith<'_> {
    /// The source as its document has it.
    pub const NOTHING: PlacedWith<'static> = PlacedWith {
        overrides: &NO_OVERRIDES,
        flexible: None,
    };
}

impl Instance {
    #[must_use]
    pub const fn placed_with(&self) -> PlacedWith<'_> {
        PlacedWith {
            overrides: &self.overrides,
            flexible: self.flexible.as_ref(),
        }
    }
}
