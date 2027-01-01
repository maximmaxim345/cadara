//! Moving the joints inside a flexible instance, which stand elsewhere there than in their document.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use crate::build::BuiltAssembly;
use crate::flexible::{self, Flexible};
use crate::joint::Joint;
use crate::linkage::JointValue;
use crate::names::instance_name;
use crate::number::{Number, Numbered};
use crate::session::DraftItem;
use crate::swing::BallTurn;
use crate::tool::ItemTool;
use crate::AssemblyModule;
use modeling_module::expression::Values;
use project::{DataId, ProjectView};
use std::borrow::Cow;
use std::sync::Arc;
use uuid::Uuid;

pub use crate::held::FOLLOWED;

/// The numbers of a joint in dialog order.
const POSITIONS: [Number; 6] = [
    Number::Across(0),
    Number::Across(1),
    Number::Tilt,
    Number::Direction,
    Number::Angle,
    Number::Offset,
];

/// A joint of a placed assembly that can move, as the Positions dialog lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovingJoint {
    /// See [`PlacedNumber::path`].
    pub path: Vec<Uuid>,
    /// The joint with the values of its document.
    pub own: Joint,
    /// The joint with the values of the instance.
    pub set: Joint,
    /// The joint's name, after those of the instances leading to it.
    pub name: String,
}

impl MovingJoint {
    /// The numbers the joint leaves free, the shifts and turns in the order of the joint dialog.
    pub fn positions(&self) -> impl Iterator<Item = PlacedNumber> + '_ {
        let free = POSITIONS.into_iter().filter(|n| self.own.frees(*n));
        free.map(|number| PlacedNumber {
            path: self.path.clone(),
            joint: self.own.id,
            number,
        })
    }

    /// What the joint calls `number`.
    #[must_use]
    pub fn label(&self, number: Number) -> &'static str {
        self.own.label(number)
    }

    /// The value of `number` in the document and for the instance.
    #[must_use]
    pub fn values(&self, number: Number) -> [f64; 2] {
        [&self.own, &self.set].map(|joint| joint.value(number).unwrap_or_default())
    }
}

/// Adds the joints that can move of the assembly `source`, which the instances of `path` place,
/// with the values its document `own` and the instance `set` give them.
fn collect(
    view: &ProjectView,
    source: DataId,
    [own, set]: [&Flexible; 2],
    (path, within): (&[Uuid], &str),
    moving: &mut Vec<MovingJoint>,
    ancestors: &mut Vec<DataId>,
) {
    let Some(document) = view.open_data_by_id::<AssemblyModule>(source) else {
        return;
    };
    // A merge can close a loop, which the build refuses. Only the assemblies around this one
    // count, since a sibling can place the same assembly again.
    if ancestors.contains(&source) {
        return;
    }
    ancestors.push(source);
    let assembly = document.persistent;
    let [own, set]: [Cow<'_, Assembly>; 2] = [own, set].map(|values| assembly.flexed(values));
    let named = |name: String| {
        if within.is_empty() {
            name
        } else {
            format!("{within}, {name}")
        }
    };
    for joint in assembly.joints() {
        let frees = Number::JOINT.into_iter().any(|n| joint.frees(n));
        let (Some(of_own), Some(of_set)) = (own.joint(joint.id), set.joint(joint.id)) else {
            continue;
        };
        if frees {
            moving.push(MovingJoint {
                path: path.to_vec(),
                own: resolved(&own, of_own),
                set: resolved(&set, of_set),
                name: named(joint.name.clone()),
            });
        }
    }
    for instance in assembly.instances() {
        let positions = |of: &Assembly| of.instance(instance.id)?.flexible.clone();
        if let (Some(own), Some(set)) = (positions(&own), positions(&set)) {
            let path = [path, &[instance.id]].concat();
            let name = named(instance_name(view, assembly.instances(), instance.id));
            collect(
                view,
                instance.source,
                [&own, &set],
                (&path, &name),
                moving,
                ancestors,
            );
        }
    }
    ancestors.pop();
}

/// The joints `instance` moves for itself, or would once it is flexible, none for a part.
#[must_use]
pub fn moving_joints(view: &ProjectView, instance: &Instance) -> Vec<MovingJoint> {
    let document = Flexible::default();
    let set = instance.flexible.as_ref().unwrap_or(&document);
    let mut moving = Vec::new();
    let source = instance.source;
    collect(
        view,
        source,
        [&document, set],
        (&[], ""),
        &mut moving,
        &mut Vec::new(),
    );
    moving
}

/// A number of a joint inside a flexible instance.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlacedNumber {
    /// The flexible instances from the placed assembly down to the one holding the joint.
    pub path: Vec<Uuid>,
    pub joint: Uuid,
    pub number: Number,
}

/// The builds a caller has of the assembly holding a flexible instance and of what it places.
#[derive(Clone, Copy)]
pub struct PlacedBuilds<'a> {
    /// The assembly with the open draft, `None` until it is built.
    pub around: Option<&'a BuiltAssembly>,
    /// The build of a placed assembly as its document has it, asked for before the instance is
    /// first built with positions.
    pub source: &'a dyn Fn(DataId) -> Option<Arc<BuiltAssembly>>,
}

impl BuiltAssembly {
    /// The build of the assembly that the flexible instances of `path` place in `instance`.
    #[must_use]
    pub fn inside_at(&self, instance: Uuid, path: &[Uuid]) -> Option<&Arc<Self>> {
        path.iter()
            .try_fold(self.inside(instance)?, |built, inner| built.inside(*inner))
    }

    /// Where the joints around the flexible `instance` hold the joint of `position`, `None` where
    /// they move none inside.
    #[must_use]
    pub fn held_at(&self, instance: Uuid, position: &PlacedNumber) -> Option<f64> {
        if !self.opens(instance) {
            return None;
        }
        let built = self.inside_at(instance, &position.path)?;
        Some(built.stands(position.joint)?.get(position.number))
    }
}

/// Whether a joint lies the same way at `a` and `b`, whole turns apart or not.
fn same_place(a: &JointValue, b: &JointValue) -> bool {
    let turned = [a, b].map(|at| {
        let turn = BallTurn {
            swing: at.swing,
            angle_deg: at.angle_deg,
        };
        turn.rotation()
    });
    let shifts = [Number::Offset, Number::Across(0), Number::Across(1)];
    turned[0].angle_to(&turned[1]).to_degrees() <= FOLLOWED
        && (shifts.iter()).all(|n| near(a.get(*n), b.get(*n)))
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= FOLLOWED
}

/// `joint` of `assembly` at the values its expressions have.
#[must_use]
pub fn resolved(assembly: &Assembly, joint: &Joint) -> Joint {
    joint
        .resolved(&Values::new(assembly.parameters()))
        .0
        .into_owned()
}

/// The data and the assembly that the flexible instances of `path` lead to from `source`, placed
/// with `positions`.
fn flexed_inside(
    view: &ProjectView,
    source: DataId,
    positions: &Flexible,
    path: &[Uuid],
) -> Option<(DataId, Assembly)> {
    let document = view.open_data_by_id::<AssemblyModule>(source)?;
    let around = document.persistent.flexed(positions);
    let Some((inner, path)) = path.split_first() else {
        return Some((source, around.into_owned()));
    };
    let inner = around.instance(*inner)?;
    flexed_inside(view, inner.source, inner.flexible.as_ref()?, path)
}

/// The value the joint of `position` has in its document, placed by `source`.
fn in_document(view: &ProjectView, source: DataId, position: &PlacedNumber) -> Option<f64> {
    let (_, document) = flexed_inside(view, source, &Flexible::default(), &position.path)?;
    resolved(&document, document.joint(position.joint)?).value(position.number)
}

/// The positions of the flexible `instance` once the joint of `position` is at `value`, `None`
/// back where its document has it, and the joints of its loops where they follow. A joint at the
/// value of its document has no position.
fn moved(
    view: &ProjectView,
    instance: &Instance,
    position: &PlacedNumber,
    value: Option<f64>,
    built: PlacedBuilds<'_>,
) -> Option<Flexible> {
    let PlacedNumber {
        path,
        joint: moved,
        number: typed,
    } = position;
    let mut flexible = instance.flexible.clone()?;
    let inside = |positions| flexed_inside(view, instance.source, positions, path);
    let (source, around) = inside(&flexible)?;
    let (_, document) = inside(&Flexible::default())?;
    let in_document =
        |joint: Uuid, number| resolved(&document, document.joint(joint)?).value(number);
    let mut edited = around.joint(*moved)?.clone();
    edited.set_expression(*typed, None);
    edited.set_value(*typed, value.or_else(|| in_document(*moved, *typed))?);

    // The parts are the same before the instance is first built with positions.
    let placed = built.around.and_then(|b| b.inside_at(instance.id, path));
    let parts = placed.cloned().or_else(|| (built.source)(source));
    let settled = |assembly: &Assembly, joint: &Joint| {
        (parts.as_ref()).map_or_else(Vec::new, |parts| assembly.settled(joint, parts))
    };
    let after = settled(&around, &edited);
    if value.is_none() && !after.is_empty() {
        let home = settled(&document, document.joint(*moved)?);
        let back = after.iter().all(|at| {
            home.iter()
                .any(|home| home.joint == at.joint && same_place(at, home))
        });
        if back {
            for at in &after {
                for number in Number::JOINT {
                    flexible.set(path, at.joint, number, None);
                }
            }
            return Some(flexible);
        }
    }
    let own = (after.iter().find(|at| at.joint == *moved))
        .map_or_else(|| edited.value(*typed), |at| Some(at.get(*typed)))?;
    // The typed joint, and those of its loops that stand off the value they have so far.
    let mut set = vec![(*moved, *typed, own)];
    for at in &after {
        let joint = resolved(&around, around.joint(at.joint)?);
        for number in Number::JOINT.into_iter().filter(|n| joint.frees(*n)) {
            let to = at.get(number);
            if (at.joint, number) != (*moved, *typed) && !near(to, joint.value(number)?) {
                set.push((at.joint, number, to));
            }
        }
    }
    for (joint, number, to) in set {
        let follows = in_document(joint, number).is_some_and(|own| near(own, to));
        flexible.set(path, joint, number, (!follows).then_some(to));
    }
    Some(flexible)
}

/// The edits moving the joints inside the instance `id` from the positions `from` to `to`.
fn moves(id: Uuid, from: &Flexible, to: &Flexible) -> Vec<AssemblyTransaction> {
    let changes = from.changes_to(to).into_iter();
    changes
        .map(|change| AssemblyTransaction::EditInstance { id, change })
        .collect()
}

impl ItemTool<'_> {
    /// The edits moving the joint of `position` inside the instance of the open Positions dialog
    /// to `value`, `None` back to where its document has it, and the joints of its loops with it.
    ///
    /// Where the edit before is one of the same field, `typing` starts them from where they stood
    /// before it, so what they end at does not depend on the text in between.
    #[must_use]
    pub fn with_position(
        &self,
        view: &ProjectView,
        position: &PlacedNumber,
        value: Option<f64>,
        typing: bool,
        built: PlacedBuilds<'_>,
    ) -> Vec<AssemblyTransaction> {
        let (Some(draft), Some(now)) = (self.draft(), self.instance()) else {
            return Vec::new();
        };
        let before = (draft.draft.history.last())
            .filter(|_| typing)
            .map_or(&draft.draft.item, |checkpoint| &checkpoint.snapshot);
        let (DraftItem::Instance(before), Some(from)) = (before, &now.flexible) else {
            return Vec::new();
        };
        let Some(to) = moved(view, before, position, value, built) else {
            return Vec::new();
        };
        let mut edits = moves(now.id, from, &to);
        let again = set_again(view, now, position, &to, built.around);
        let set = |again: &AssemblyTransaction| {
            let mut made = edits.iter().chain(draft.positions());
            made.any(|edit| edit == again)
        };
        let again = again.filter(|again| !set(again));
        edits.extend(again);
        edits
    }

    /// The edits storing where a drag left `joint`, which stands at `path` inside the flexible
    /// instance `id`, for that instance alone. One per number the drag changed.
    #[allow(
        clippy::float_cmp,
        reason = "a drag that ends where it started hands back the values themselves"
    )]
    #[must_use]
    pub fn dragged_inside(
        &self,
        id: Uuid,
        path: &[Uuid],
        joint: &Joint,
        to: &JointValue,
    ) -> Vec<AssemblyTransaction> {
        let instance = self.assembly.instance(id);
        let Some(stored) = instance.and_then(|i| i.flexible.as_ref()) else {
            return Vec::new();
        };
        let mut flexible = stored.clone();
        for number in Number::JOINT {
            let at = to.get(number);
            if joint.frees(number) && joint.value(number) != Some(at) {
                flexible.set(path, joint.id, number, Some(at));
            }
        }
        moves(id, stored, &flexible)
    }
}

/// The edit setting `position` of `now` to the value the draft has for it and `to` keeps,
/// where the joints `around` hold it elsewhere, so that they follow it.
fn set_again(
    view: &ProjectView,
    now: &Instance,
    position: &PlacedNumber,
    to: &Flexible,
    around: Option<&BuiltAssembly>,
) -> Option<AssemblyTransaction> {
    let PlacedNumber {
        path,
        joint,
        number,
    } = position;
    let value = to.get(path, *joint, *number);
    let asked = value.or_else(|| in_document(view, now.source, position))?;
    let at = around?.held_at(now.id, position)?;
    (!near(at, asked)).then(|| AssemblyTransaction::EditInstance {
        id: now.id,
        change: InstanceChange::SetPosition(flexible::Position {
            path: path.clone(),
            joint: *joint,
            number: *number,
            value,
        }),
    })
}
