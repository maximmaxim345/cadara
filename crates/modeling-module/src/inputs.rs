//! What a walk reads from the rest of its project.

use crate::number::words;
use crate::operation::sketch::Sketch;
use crate::persistent_data::Step;
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use uuid::Uuid;

/// A step with the values one walk resolved for it and for the steps it
/// applied before it, the same in every walk and every instance of the same
/// build that resolves the same values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WalkedStep {
    pub step: Uuid,
    /// The hash of the resolved operation and expressions of this step and
    /// of the steps applied before it.
    pub values: u64,
}

impl WalkedStep {
    /// `step` applied after the steps whose last `values` are `before`, 0 when none.
    pub(crate) fn after(before: u64, step: &Step) -> Self {
        let mut hasher = DefaultHasher::new();
        before.hash(&mut hasher);
        step.operation.hash(&mut hasher);
        step.expressions.hash(&mut hasher);
        step.merged.hash(&mut hasher);
        Self {
            step: step.id,
            values: hasher.finish(),
        }
    }
}

/// Why a walk leaves a step out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, thiserror::Error)]
pub enum Halt {
    #[error("{}", words::fields_step_stopped())]
    Stopped,
    #[error("{}", words::fields_step_crashed())]
    Crashed,
    #[error("{}", words::fields_step_closed())]
    Closed,
}

/// Reads the files attached to the project and the time.
pub trait ProjectInputs {
    /// The bytes of a file attached to the project, `None` when the project lacks them.
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        None
    }

    /// The time now, which bounds how long the walk spends explaining a failed step.
    fn now(&self) -> web_time::Instant {
        web_time::Instant::now()
    }

    /// Notes that the walk starts building `step`, so a build that never ends can name it.
    fn walking(&self, _step: WalkedStep) {}

    /// Why the walk leaves `step` out, `None` to build it.
    fn halted(&self, _step: WalkedStep) -> Option<Halt> {
        None
    }

    /// Whether nobody takes the model any more. The walk then leaves out the steps from here on
    /// ([`Self::halted`]), and the cache keeps those before.
    fn ended(&self) -> bool {
        false
    }

    /// Notes that messages of the walk name steps or bodies, so its result holds only while those
    /// keep their names.
    fn names_read(&self) {}

    /// The parameters among `names` of the assembly the built part sits inline in.
    fn outer_parameters(&self, _names: &[String]) -> Vec<crate::expression::Parameter> {
        Vec::new()
    }
}

/// [`ProjectInputs`] without a project, for building a model alone.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoProject;

impl ProjectInputs for NoProject {}

impl ProjectInputs for project::ProjectView {
    fn attachment(&self, id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Self::attachment(self, id).cloned()
    }
}

/// The files a sketch reads, kept to draw it away from its project. Equal while the project holds the same ones.
#[derive(Debug, Clone, Default)]
pub struct HeldFiles(Vec<(project::AttachmentId, Arc<project::Attachment>)>);

impl HeldFiles {
    /// The font files of the texts of `sketch` as far as `inputs` has them. Nothing is looked up without one.
    #[must_use]
    pub fn of(sketch: &Sketch, inputs: &dyn ProjectInputs) -> Self {
        let mut held: Vec<(project::AttachmentId, Arc<project::Attachment>)> = Vec::new();
        for id in sketch.font_files() {
            if let Some(file) = inputs.attachment(id) {
                held.push((id, file));
            }
        }
        Self(held)
    }
}

impl PartialEq for HeldFiles {
    fn eq(&self, other: &Self) -> bool {
        let ids = |files: &Self| files.0.iter().map(|(id, _)| *id).collect::<Vec<_>>();
        ids(self) == ids(other)
    }
}

impl Eq for HeldFiles {}

impl ProjectInputs for HeldFiles {
    fn attachment(&self, id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        let (_, file) = self.0.iter().find(|(held, _)| *held == id)?;
        Some(Arc::clone(file))
    }
}

/// Notes what it reads, so a viewport node runs again once a file it missed arrives.
impl ProjectInputs for project::TrackedProjectView {
    fn attachment(&self, id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Self::attachment(self, id).cloned()
    }
}
