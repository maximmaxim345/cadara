//! What the cache needs of each kind of document to build its data, and to
//! send a build from a replica to the page.

use crate::inputs::Inputs;
use crate::{Build, ModelCache, Shown};
use assembly_module::build::{SourceError, Sources};
use modeling_module::expression::ParameterOverrides;
use modeling_module::inputs::ProjectInputs;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use project::{DataId, ModuleId, ProjectView, TrackedProjectView};
use std::cell::Cell;
use std::sync::Arc;

/// How the data of one module builds, registered with the cache in [`Kinds`].
pub trait Kind: Send + Sync + std::fmt::Debug {
    /// The module whose data this kind builds.
    fn module(&self) -> ModuleId;

    /// Builds the data of `build`, reading the project only through [`KindBuild::view`]
    /// and [`KindBuild::inputs`], so the cache knows when the result no longer holds.
    ///
    /// # Errors
    /// Returns [`SourceError`] when the data can't be built.
    fn build(&self, build: &KindBuild<'_>) -> Result<Shown, SourceError>;

    /// Whether the session of `data` shows it as built to its end, `None` when `view` holds no such data.
    fn plain_session(&self, view: &ProjectView, data: DataId) -> Option<bool>;

    /// Whether the session of `data` shows the same on `built` and on `view`, for a shown build made on `built`.
    fn same_session(&self, built: &ProjectView, view: &ProjectView, data: DataId) -> bool;

    /// Reads through `view` what a build of `data` depends on: its persistent data, or its session for `session`.
    fn read(&self, view: &TrackedProjectView, data: DataId, session: bool);

    /// What stands in for the first build of a data while it runs.
    fn empty(&self) -> Shown;

    /// `shown` as a replica sends it to the page, its models kept by `writer`.
    fn write(&self, shown: &Shown, writer: &mut Writer) -> serde_json::Value {
        serde_json::to_value(writer.model(shown.model())).expect("a model index serializes to JSON")
    }

    /// What [`Kind::write`] wrote, with the models of `reader`, `None` when it does not read back.
    fn read_written(&self, written: serde_json::Value, reader: &Reader) -> Option<Shown> {
        let index: ModelIndex = serde_json::from_value(written).ok()?;
        Some(Shown::new(Arc::clone(reader.model(index)?)))
    }
}

/// The kinds a cache builds, one per module.
#[derive(Debug, Clone, Default)]
pub struct Kinds(Vec<Arc<dyn Kind>>);

impl Kinds {
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// These kinds and `kind`, which replaces a kind of the same module.
    #[must_use]
    pub fn with(mut self, kind: impl Kind + 'static) -> Self {
        self.0.retain(|known| known.module() != kind.module());
        self.0.push(Arc::new(kind));
        self
    }

    /// The kind building the data of `module`.
    #[must_use]
    pub fn of(&self, module: ModuleId) -> Option<&dyn Kind> {
        self.0
            .iter()
            .find(|kind| kind.module() == module)
            .map(AsRef::as_ref)
    }

    /// The kind of `data` of `view`.
    #[must_use]
    pub fn of_data(&self, view: &ProjectView, data: DataId) -> Option<&dyn Kind> {
        self.of(view.module_of(data)?)
    }
}

/// One build of a data, as [`Kind::build`] makes it.
pub struct KindBuild<'a> {
    pub(crate) cache: &'a ModelCache,
    pub(crate) view: &'a TrackedProjectView,
    pub(crate) data: DataId,
    pub(crate) build: Build,
    pub(crate) overrides: &'a ParameterOverrides,
    pub(crate) inputs: &'a Inputs<'a>,
    pub(crate) prepared: Cell<bool>,
}

impl KindBuild<'_> {
    /// The project, which records what the build reads.
    #[must_use]
    pub const fn view(&self) -> &TrackedProjectView {
        self.view
    }

    #[must_use]
    pub const fn data(&self) -> DataId {
        self.data
    }

    /// Whether the build shows the data as its session does, else it builds to the end ignoring the session.
    #[must_use]
    pub const fn shown(&self) -> bool {
        self.build.shown()
    }

    /// The instance a build behind a part edited in place leaves out, `None` for every other build.
    #[must_use]
    pub const fn hosted_instance(&self) -> Option<uuid::Uuid> {
        match self.build {
            Build::Hosting { instance, .. } => Some(instance),
            _ => None,
        }
    }

    /// The part edited in place in front of a build behind it, `None` for every other build.
    #[must_use]
    pub(crate) const fn hosted_part(&self) -> Option<DataId> {
        match self.build {
            Build::Hosting { edited, .. } => Some(edited),
            _ => None,
        }
    }

    /// The built models of other data and the attachments of the project, read through the cache.
    #[must_use]
    pub const fn inputs(&self) -> &(impl ProjectInputs + Sources + '_) {
        self.inputs
    }

    /// Triangulates `model` now, for a build that shares its shapes before it returns.
    /// The cache readies the model of every other build once it returns.
    pub fn prepare(&self, model: &BuiltModel) {
        self.cache.prepare(model);
        self.prepared.set(true);
    }
}
