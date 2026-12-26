//! The assemblies flexible instances place, whose joints this assembly moves for its own instance,
//! and the parts and joints in them.

use crate::dialogs::edit_joint_unbinding;
use crate::{AssemblyWorkspace, ViewCx};
use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::{BallFrame, BuiltAssembly};
use assembly_module::flexible::Flexible;
use assembly_module::joint::Joint;
use assembly_module::linkage::JointValue;
use assembly_module::number::{Number, Numbered};
use assembly_module::AssemblyModule;
use modeling_module::expression::Values;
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
        Some(joint.resolved(&Values::new(self.assembly.parameters())).0)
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

    /// The assembly that the instances of `way` lead to, each inside the one before it.
    pub(crate) fn placed_at<'v>(
        &self,
        cx: &ViewCx<'v>,
        way: &[Uuid],
    ) -> Option<PlacedAssembly<'v>> {
        (way.iter()).try_fold(self.edited(cx)?, |around, instance| {
            around.inside(cx, *instance)
        })
    }

    /// The last instance of `path`, each inside the one before it, with the joints that move it.
    /// `None` where the one before it holds it.
    pub(crate) fn moving_part<'v>(&self, cx: &ViewCx<'v>, path: &[Uuid]) -> Option<MovingPart<'v>> {
        let mut around = self.edited(cx)?;
        for depth in 0..path.len() {
            let (way, inside) = path.split_at(depth);
            if inside.len() == 1 || around.built.opens(inside[0]) {
                return Some(MovingPart {
                    part: around.built.part_at(inside)?,
                    way: way.to_vec(),
                    around,
                });
            }
            around = around.inside(cx, inside[0])?;
        }
        None
    }

    /// The joint that `built`, the build of the assembly at `way`, knows as `known`.
    pub(crate) fn joint_at<'v>(
        &self,
        cx: &ViewCx<'v>,
        way: &[Uuid],
        built: &BuiltAssembly,
        known: Uuid,
    ) -> Option<PlacedJoint<'v>> {
        let (inside, joint) = built.joint_path(known);
        let way = [way, inside].concat();
        Some(PlacedJoint {
            known,
            joint,
            placed: self.placed_at(cx, &way)?,
            way,
        })
    }
}

/// A part of the view that joints move.
pub struct MovingPart<'v> {
    /// The assembly whose joints are solved with those that hold the part.
    pub around: PlacedAssembly<'v>,
    /// The instances down to that assembly.
    pub way: Vec<Uuid>,
    /// What its build calls the part.
    pub part: Uuid,
}

/// A joint of the edited assembly or of one a flexible instance places.
pub struct PlacedJoint<'v> {
    /// What the build that moves it calls it.
    pub known: Uuid,
    joint: Uuid,
    pub placed: PlacedAssembly<'v>,
    way: Vec<Uuid>,
}

impl PlacedJoint<'_> {
    /// The joint, inside an instance at the values it is built with.
    pub fn joint(&self) -> Option<Cow<'_, Joint>> {
        if self.way.is_empty() {
            self.placed.assembly.joint(self.joint).map(Cow::Borrowed)
        } else {
            self.placed.joint(self.joint)
        }
    }

    /// The edits storing where a drag left it, one per number it changed. Inside an instance of
    /// `assembly` it goes there for that instance alone.
    #[allow(
        clippy::float_cmp,
        reason = "a drag that ends where it started hands back the values themselves"
    )]
    pub fn dragged(&self, assembly: &Assembly, to: JointValue) -> Vec<AssemblyTransaction> {
        let Some(joint) = self.joint() else {
            return Vec::new();
        };
        let Some((id, path)) = self.way.split_first() else {
            return edit_joint_unbinding(&joint, joint.moved_to(&to));
        };
        let Some(stored) = assembly.instance(*id).and_then(|i| i.flexible.as_ref()) else {
            return Vec::new();
        };
        let mut flexible = stored.clone();
        for number in Number::JOINT {
            let at = to.get(number);
            if joint.frees(number) && joint.value(number) != Some(at) {
                flexible.set(path, self.joint, number, Some(at));
            }
        }
        edit_positions(*id, stored, &flexible)
    }
}

/// The edits moving the joints of the instance `id` from the positions `from` to `to`.
pub fn edit_positions(id: Uuid, from: &Flexible, to: &Flexible) -> Vec<AssemblyTransaction> {
    (from.changes_to(to).into_iter())
        .map(|change| AssemblyTransaction::EditInstance { id, change })
        .collect()
}
