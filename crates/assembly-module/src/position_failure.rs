//! Why the joints of a flexible instance don't hold at the positions it sets.

use crate::assembly::Instance;
use crate::build::{BuiltAssembly, JointError};
use crate::motion_link::LinkError;
use crate::names::instance_name;
use crate::AssemblyModule;
use project::ProjectView;
use uuid::Uuid;

/// The name of `joint`, or of a motion link, inside `instance`, after those of the instances of
/// `path` leading to it.
#[must_use]
pub fn joint_inside(
    view: &ProjectView,
    instance: &Instance,
    path: &[Uuid],
    joint: Uuid,
) -> Option<String> {
    let open = |source| Some(view.open_data_by_id::<AssemblyModule>(source)?.persistent);
    let mut assembly = open(instance.source)?;
    let mut way = String::new();
    for inner in path {
        let name = instance_name(view, assembly.instances(), *inner);
        way = format!("{way}{name}, ");
        assembly = open(assembly.instance(*inner)?.source)?;
    }
    let name = (assembly.joint(joint).map(|joint| &joint.name))
        .or_else(|| Some(&assembly.motion_link(joint)?.name))?;
    Some(format!("{way}{name}"))
}

impl BuiltAssembly {
    /// Why the joints or motion links of `instance`, or of a flexible one in it, don't hold at its
    /// positions where they hold in their document.
    #[must_use]
    pub fn position_failure(&self, view: &ProjectView, instance: &Instance) -> Option<String> {
        let (path, failed) =
            (self.position_failures.iter()).find(|(path, _)| path.first() == Some(&instance.id))?;
        let inside = (path.iter()).try_fold(self, |around, inner| {
            around.inside(*inner).map(std::convert::AsRef::as_ref)
        })?;
        let name = joint_inside(view, instance, &path[1..], *failed)?;
        if inside.displacing.contains(failed) {
            return Some(format!(
                "{name} keeps a joint off its position. Give one of them another value or Reset it."
            ));
        }
        let conflicts = |others: &str| format!("It conflicts with {others}.");
        let limited = |limits: &str| format!("It can't hold within {limits}.");
        // They hold in their own document, so its way out would be the wrong one.
        let joint = (inside.joint_errors.iter()).find(|(joint, _)| joint == failed);
        let why = if let Some((_, error)) = joint {
            match error {
                JointError::Conflict(others) => conflicts(others),
                JointError::Limits(limits) => limited(limits),
                error => error.to_string(),
            }
        } else {
            match &(inside.link_errors.iter())
                .find(|(link, _)| link == failed)?
                .1
            {
                LinkError::Conflict(others) => conflicts(others),
                LinkError::Limits(limits) => limited(limits),
                error => error.to_string(),
            }
        };
        Some(format!(
            "{name} fails with these positions. {why} Give it another value or Reset it."
        ))
    }
}
