//! Exact picks on a committed model. The authority owns the snapshot and the
//! opaque handle. Only the worker handling the call holds the actual shapes.

mod build;
pub use build::{build, complete};
mod measure;
pub use measure::Properties;
mod topology;

use assembly_module::{host_of, AssemblyModule};
use model_cache::ModelCache;
use modeling_module::{
    occurrence::CopyOf,
    persistent_data::{BuiltModel, PersistentData, Step},
    step_error::{StepError, StepNote, StepWarning},
    ModelingModule,
};
use nalgebra::Isometry3;
use project::{DataId, DocumentId, ProjectView};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

use modeling_module::{inputs::ProjectInputs, session_data::Rollback};
pub use topology::exact_subshape;
pub(crate) use topology::same_name;
pub use topology::{Datum, Item, Kind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    End,
    Before(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LookupError {
    #[error("{}", untranslated("The selected object or its inputs changed."))]
    Stale,
    #[error("{}", untranslated("Several objects match this selection."))]
    Ambiguous,
    #[error("{}", untranslated("The selection exceeds the inspection limit."))]
    TooLarge,
    #[error("{}", untranslated("The geometry could not be built or measured."))]
    Unavailable,
    #[error(
        "{}",
        untranslated("Datum axes cannot be measured. Select a line, point or plane.")
    )]
    UnsupportedAxis,
}

use LookupError::{Ambiguous, Stale, TooLarge, Unavailable};

fn unique<T>(mut matches: impl Iterator<Item = T>) -> Result<T, LookupError> {
    let first = matches.next().ok_or(Stale)?;
    if matches.next().is_some() {
        return Err(Ambiguous);
    }
    Ok(first)
}

impl Stage {
    /// Resolve the consumer anew. An unknown step must never mean the end of the walk.
    ///
    /// # Errors
    /// The consumer is missing or its ID identifies several steps.
    pub fn rollback(self, part: &PersistentData) -> Result<Rollback, LookupError> {
        let Self::Before(id) = self else {
            return Ok(Rollback::End);
        };
        let steps = part.steps();
        let (index, _) = unique(steps.iter().enumerate().filter(|(_, s)| s.id == id))?;
        Ok(steps[..index]
            .last()
            .map_or(Rollback::Start, |s| Rollback::After(s.id)))
    }
}

/// A definition has no placement. A placement always starts at the inspected
/// document, even when the last part is inline in a nested assembly.
#[derive(Clone, Copy, Debug)]
pub enum Source<'a> {
    Definition(DataId),
    Occurrence(&'a [Uuid]),
}

#[derive(Clone, Debug, PartialEq)]
struct Hop {
    id: Uuid,
    copy: Option<CopyOf>,
    source: DataId,
    owner: DocumentId,
    placement: Isometry3<f64>,
    // Includes the instance target, overrides, pattern and flexible configuration.
    assembly_state: [u8; 32],
}

#[derive(Clone, Debug, PartialEq)]
struct Context {
    document: DocumentId,
    primary: DataId,
    source: DataId,
    owner: DocumentId,
    path: Box<[Hop]>,
    stage: Stage,
    source_state: [u8; 32],
    inline_host_state: Option<[u8; 32]>,
}

impl Context {
    /// Whether both look at the same placement of the same source, wherever it stands. The numbers
    /// a placement gives its source can still differ.
    fn same_source(&self, other: &Self) -> bool {
        let placed = |context: &Self| {
            let hops = context.path.iter();
            hops.map(|hop| (hop.id, hop.copy, hop.source))
                .collect::<Vec<_>>()
        };
        (self.document, self.source, self.stage, self.source_state)
            == (
                other.document,
                other.source,
                other.stage,
                other.source_state,
            )
            && placed(self) == placed(other)
    }
}

/// Kept only in the desktop. No kernel pointers or mesh ordinals cross calls.
#[derive(Clone, Debug, PartialEq)]
pub struct GeometryKey {
    context: Context,
    item: Item,
}

impl GeometryKey {
    /// The original selection. Call `Inspection::resolve` before using it again.
    #[must_use]
    pub const fn item(&self) -> &Item {
        &self.item
    }

    #[must_use]
    pub const fn document(&self) -> DocumentId {
        self.context.document
    }

    #[must_use]
    pub const fn source(&self) -> DataId {
        self.context.source
    }

    #[must_use]
    pub const fn owner(&self) -> DocumentId {
        self.context.owner
    }

    pub fn path(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.context.path.iter().map(|hop| hop.id)
    }

    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.item.kind()
    }

    #[must_use]
    pub fn retained_bytes(&self) -> usize {
        size_of::<Self>() + size_of_val(&*self.context.path) + self.item.heap_size()
    }
}

/// Kept local so the caller can project only permitted fields into the result.
#[derive(Clone, Copy, Debug)]
pub enum Diagnostic<'a> {
    Error(&'a StepError),
    Warning(&'a StepWarning),
    Note(&'a StepNote),
}

fn page<T>(rows: impl Iterator<Item = T>, offset: usize) -> (Vec<T>, Option<usize>) {
    let mut rows = rows.skip(offset);
    let items = rows
        .by_ref()
        .take(design_commands::PAGE_SIZE)
        .collect::<Vec<_>>();
    let next = rows.next().map(|_| offset + items.len());
    (items, next)
}

/// A page of steps that build on one step, and where the next page starts.
pub type Dependents<'a> = (Vec<(Uuid, &'a str, bool)>, Option<usize>);

/// The steps `step` reads directly.
fn inputs(step: &Step) -> Vec<Uuid> {
    let mut ids = step.operation.referenced_steps();
    ids.extend(step.operation.read_sketches());
    ids.extend(step.operation.bodies().iter().map(|body| body.step));
    ids.retain(|id| !id.is_nil());
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// One model in its local frame. Construct a fresh one at each use in a batch.
pub struct Inspection<'a> {
    view: &'a ProjectView,
    context: Context,
    model: Arc<BuiltModel>,
    placement: Isometry3<f64>,
}

impl<'a> Inspection<'a> {
    /// Inspect a definition or a visible occurrence in this document.
    ///
    /// # Errors
    /// The source is unavailable, the path is too long or a step along it
    /// does not identify exactly one visible occurrence.
    pub fn open(
        view: &'a Arc<ProjectView>,
        cache: &ModelCache,
        document: DocumentId,
        source: Source<'_>,
    ) -> Result<Self, LookupError> {
        let primary = view.open_document(document).ok_or(Stale)?.primary();
        let (mut data, ids) = match source {
            Source::Definition(id) => (id, &[][..]),
            Source::Occurrence(ids) if !ids.is_empty() => (primary, ids),
            Source::Occurrence(_) => return Err(Stale),
        };
        if data != primary && host_of(view, data).is_none_or(|(host, _)| host != primary) {
            return Err(Stale);
        }
        if ids.len() > 128 {
            return Err(TooLarge);
        }
        let mut model = cache.built(view, data).map_err(|_| Unavailable)?;
        let mut placement = Isometry3::identity();
        let mut path = Vec::with_capacity(ids.len());
        for &id in ids {
            let placed = unique(model.occurrences.iter().filter(|o| o.id == id))?;
            let assembly = view
                .open_data_by_id::<AssemblyModule>(data)
                .ok_or(Stale)?
                .persistent;
            let original = placed.copy.map_or(id, |copy| copy.instance);
            let instance = unique(assembly.instances().iter().filter(|i| i.id == original))?;
            let owner = view.owner_of(placed.data).ok_or(Stale)?;
            let standalone = view.open_document(owner).ok_or(Stale)?.primary() == placed.data;
            if instance.source != placed.data
                || !placed.shown
                || (!standalone && host_of(view, placed.data).is_none_or(|(host, _)| host != data))
            {
                return Err(Stale);
            }
            path.push(Hop {
                id,
                source: placed.data,
                owner,
                copy: placed.copy,
                placement: placed.placement,
                assembly_state: view.persistent_hash(data).ok_or(Stale)?,
            });
            placement *= placed.placement;
            data = placed.data;
            model = Arc::clone(&placed.source);
        }
        let owner = view.owner_of(data).ok_or(Stale)?;
        let inline_host_state = if view.open_document(owner).ok_or(Stale)?.primary() == data {
            None
        } else {
            Some(
                view.persistent_hash(host_of(view, data).ok_or(Stale)?.0)
                    .ok_or(Stale)?,
            )
        };
        let context = Context {
            document,
            primary,
            source: data,
            owner,
            path: path.into_boxed_slice(),
            stage: Stage::End,
            source_state: view.persistent_hash(data).ok_or(Stale)?,
            inline_host_state,
        };
        Ok(Self {
            view,
            context,
            model,
            placement,
        })
    }

    /// Build a definition with the worker's filtered attachments, outer parameters
    /// and inherited stops. A placement's overridden model is not its definition.
    ///
    /// # Errors
    /// The source is a placement, the part is missing or the consumer ID
    /// does not identify exactly one step.
    pub fn before(
        mut self,
        consumer: Uuid,
        inputs: &dyn ProjectInputs,
    ) -> Result<Self, LookupError> {
        if !self.context.path.is_empty() {
            return Err(Stale);
        }
        let part = self.part().ok_or(Stale)?;
        let stage = Stage::Before(consumer);
        let rollback = stage.rollback(part)?;
        self.model = Arc::new(part.build_until_with(rollback, inputs));
        self.context.stage = stage;
        Ok(self)
    }

    /// The Part the model is of, `None` for an assembly.
    #[must_use]
    pub fn part(&self) -> Option<&PersistentData> {
        Some(
            self.view
                .open_data_by_id::<ModelingModule>(self.context.source)?
                .persistent,
        )
    }

    /// The texts a message of the model can repeat.
    #[must_use]
    pub fn names(&self) -> crate::part_edit::Names {
        crate::part_edit::Names::of(self.view, self.context.source)
    }

    /// The active steps that build on `step`, in timeline order, each with its name and whether it
    /// reads `step` itself. The others read one of those.
    ///
    /// # Errors
    /// The Part does not hold the step.
    pub fn dependents(&self, step: Uuid, offset: usize) -> Result<Dependents<'_>, LookupError> {
        let part = self.part().ok_or(Stale)?;
        let steps = part.steps();
        let held = steps.iter().any(|s| s.id == step);
        let affected = if held {
            part.dependents(&[step])
        } else {
            return Err(Stale);
        };
        let rows = steps
            .iter()
            .filter(|s| affected.contains(&s.id))
            .map(|s| (s.id, s.name.as_str(), inputs(s).contains(&step)));
        Ok(page(rows, offset))
    }

    /// Direct consumer and input IDs in the inspected portion of the timeline.
    pub fn dependencies(&self, offset: usize) -> (Vec<(Uuid, Uuid)>, Option<usize>) {
        let edges = self
            .part()
            .into_iter()
            .flat_map(PersistentData::steps)
            .take_while(|step| self.context.stage != Stage::Before(step.id))
            .flat_map(|step| inputs(step).into_iter().map(move |id| (step.id, id)));
        page(edges, offset)
    }

    pub fn diagnostics(&self, offset: usize) -> (Vec<Diagnostic<'_>>, Option<usize>) {
        let errors = self.model.errors.iter().map(Diagnostic::Error);
        let warnings = self.model.warnings.iter().map(Diagnostic::Warning);
        let notes = self.model.notes.iter().map(Diagnostic::Note);
        page(errors.chain(warnings).chain(notes), offset)
    }

    #[must_use]
    pub fn model(&self) -> &BuiltModel {
        &self.model
    }

    #[must_use]
    pub const fn placement(&self) -> &Isometry3<f64> {
        &self.placement
    }

    fn check(&self, key: &GeometryKey, kind: Kind) -> Result<(), LookupError> {
        if self.context != key.context || kind != key.kind() {
            return Err(Stale);
        }
        Ok(())
    }
}
