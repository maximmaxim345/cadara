//! The assemblies flexible instances place, whose joints this assembly moves for its own instance.

use crate::{AssemblyWorkspace, ViewCx};
use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::{BallFrame, BuiltAssembly};
use assembly_module::flexible::Flexible;
use assembly_module::joint::Joint;
use assembly_module::linkage::JointValue;
use assembly_module::number::{Number, Numbered};
use assembly_module::AssemblyModule;
use nalgebra::{Isometry3, Vector3};
use std::borrow::Cow;
use std::sync::Arc;
use uuid::Uuid;

/// An assembly whose parts the view moves: the edited one, or one a flexible instance places.
pub struct PlacedAssembly<'v> {
    /// As the instance has it, its joints at that instance's values.
    pub assembly: Cow<'v, Assembly>,
    pub built: Arc<BuiltAssembly>,
    /// From its frame to the edited assembly's.
    pub placement: Isometry3<f64>,
}

impl PlacedAssembly<'_> {
    /// The assembly the flexible `instance` places, `None` for a part and a rigid instance.
    pub fn inside<'v>(&self, cx: &ViewCx<'v>, instance: Uuid) -> Option<PlacedAssembly<'v>> {
        let built = self.built.inside(instance)?.clone();
        let occurrence = (self.built.model.occurrences.iter()).find(|o| o.id == instance)?;
        let instance = self.assembly.instance(instance)?;
        let document = cx.view.open_data_by_id::<AssemblyModule>(instance.source)?;
        Some(PlacedAssembly {
            assembly: document.persistent.flexed(instance.flexible.as_ref()?),
            built,
            placement: self.placement * occurrence.placement,
        })
    }

    /// `joint` at the values it is built with.
    pub fn joint(&self, joint: Uuid) -> Option<Cow<'_, Joint>> {
        let joint = self.assembly.joint(joint)?;
        Some(joint.resolved(self.assembly.parameters()).0)
    }

    /// See [`BuiltAssembly::joint_axis`], in the frame of the edited assembly.
    pub fn joint_axis(&self, joint: Uuid) -> Option<Isometry3<f64>> {
        Some(self.placement * self.built.joint_axis(joint)?)
    }

    /// See [`BuiltAssembly::joint_across`], in the frame of the edited assembly.
    pub fn joint_across(&self, joint: Uuid) -> Option<[Vector3<f64>; 2]> {
        let directions = self.built.joint_across(joint)?;
        Some(directions.map(|direction| self.placement * direction))
    }

    /// See [`BuiltAssembly::joint_ball`], in the frame of the edited assembly.
    pub fn joint_ball(&self, joint: Uuid) -> Option<BallFrame> {
        let ball = self.built.joint_ball(joint)?;
        Some(BallFrame {
            frame: self.placement * ball.frame,
            ..ball
        })
    }
}

impl AssemblyWorkspace {
    /// The assembly this workspace edits, `None` until it is built.
    pub(crate) fn edited<'v>(&self, cx: &ViewCx<'v>) -> Option<PlacedAssembly<'v>> {
        Some(PlacedAssembly {
            assembly: Cow::Borrowed(Self::assembly(cx)),
            built: self.built(cx)?,
            placement: Isometry3::identity(),
        })
    }

    /// The assembly in which the last instance of `path` is, each inside the one before it.
    pub(crate) fn assembly_around<'v>(
        &self,
        cx: &ViewCx<'v>,
        path: &[Uuid],
    ) -> Option<PlacedAssembly<'v>> {
        let mut around = self.edited(cx)?;
        let (_, outer) = path.split_last()?;
        for instance in outer {
            around = around.inside(cx, *instance)?;
        }
        Some(around)
    }
}

/// The edits storing where a drag left joints of the assembly `around` the last instance of `path`
/// in the instance of `assembly` the path starts with, one per value it changed.
#[allow(
    clippy::float_cmp,
    reason = "a drag that ends where it started hands back the values themselves"
)]
pub fn store_positions(
    assembly: &Assembly,
    path: &[Uuid],
    around: &PlacedAssembly<'_>,
    values: &[JointValue],
) -> Vec<AssemblyTransaction> {
    let [id, outer @ .., _] = path else {
        return Vec::new();
    };
    let Some(stored) = assembly.instance(*id).and_then(|i| i.flexible.as_ref()) else {
        return Vec::new();
    };
    let mut flexible = stored.clone();
    for value in values {
        let Some(joint) = around.joint(value.joint) else {
            continue;
        };
        for number in Number::JOINT {
            let to = value.get(number);
            if joint.frees(number) && joint.value(number) != Some(to) {
                flexible.set(outer, value.joint, number, Some(to));
            }
        }
    }
    edit_positions(*id, stored, &flexible)
}

/// The edits moving the joints of the instance `id` from the positions `from` to `to`.
pub fn edit_positions(id: Uuid, from: &Flexible, to: &Flexible) -> Vec<AssemblyTransaction> {
    (from.changes_to(to).into_iter())
        .map(|change| AssemblyTransaction::EditInstance { id, change })
        .collect()
}
