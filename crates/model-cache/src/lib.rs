#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The built parts and assemblies of one project, shared by every tab,
//! instance, thumbnail and export that shows them.
//!
//! An entry stays valid while the data its build read through a
//! [`project::TrackedProjectView`] is unchanged and the entries of the
//! sources it placed still hold what it used.

mod inputs;

use assembly_module::build::{BuiltAssembly, SourceError};
use assembly_module::AssemblyModule;
use inputs::{Chain, Inputs};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::session_data::Rollback;
use modeling_module::ModelingModule;
use project::{CacheValidator, DataId, ProjectView, TrackedProjectView};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A data as built, by its module.
#[derive(Debug, Clone)]
pub enum Shown {
    Part(Arc<BuiltModel>),
    Assembly(Arc<BuiltAssembly>),
}

impl Shown {
    #[must_use]
    pub fn model(&self) -> &Arc<BuiltModel> {
        match self {
            Self::Part(model) => model,
            Self::Assembly(assembly) => &assembly.model,
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Part(a), Self::Part(b)) => Arc::ptr_eq(a, b),
            (Self::Assembly(a), Self::Assembly(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

type Built = Result<Shown, SourceError>;

fn same(a: &Built, b: &Built) -> bool {
    match (a, b) {
        (Ok(a), Ok(b)) => a.same(b),
        (Err(a), Err(b)) => a == b,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Build {
    /// To its end, ignoring the session.
    Built,
    /// As its session shows it.
    Shown,
}

#[derive(Debug)]
struct Entry {
    view: Arc<ProjectView>,
    validator: CacheValidator,
    /// The built entries of the sources this build placed, with what each held then.
    sources: Vec<(DataId, Built)>,
    value: Built,
}

#[derive(Debug, Default)]
pub struct ModelCache {
    entries: Mutex<HashMap<(DataId, Build), Entry>>,
}

impl ModelCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Built to its end, ignoring the session: what instances, thumbnails and export use.
    ///
    /// # Errors
    /// Returns [`SourceError::Missing`] when `data` is neither a part nor an assembly of `view`.
    pub fn built(
        &self,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Result<Arc<BuiltModel>, SourceError> {
        self.entry(view, data, Build::Built, &Chain::default())
            .0
            .map(|shown| Arc::clone(shown.model()))
    }

    /// As this session shows it: draft, rollback bar, hidden parts. `None`
    /// when `data` is neither a part nor an assembly of `view`.
    #[must_use]
    pub fn shown(&self, view: &Arc<ProjectView>, data: DataId) -> Option<Shown> {
        let plain = plain_session(view, data)?;
        let build = if plain { Build::Built } else { Build::Shown };
        self.entry(view, data, build, &Chain::default()).0.ok()
    }

    /// Drops the entries of data `view` no longer holds, and those of the
    /// session views `view` shows as built.
    pub fn retain(&self, view: &ProjectView) {
        self.lock().retain(|(data, build), _| {
            plain_session(view, *data).is_some_and(|plain| *build == Build::Built || !plain)
        });
    }

    /// The valid entry of `data`, else a new build stored unless it ran into
    /// a loop. Also returns whether the build ran into a loop above `data`.
    fn entry(
        &self,
        view: &Arc<ProjectView>,
        data: DataId,
        build: Build,
        chain: &Chain,
    ) -> (Built, bool) {
        let Some(depth) = chain.enter(data) else {
            return (Err(SourceError::Loop), true);
        };
        let cached = valid(&self.lock(), (data, build), view, &mut HashMap::new());
        if let Some(value) = cached {
            chain.leave();
            return (value, false);
        }
        let (tracked, recorder) = TrackedProjectView::new(Arc::clone(view));
        let inputs = Inputs::new(self, data, view, &tracked, chain);
        let value = build_data(&tracked, data, build, &inputs);
        let sources = inputs.into_sources();
        let looped = chain.leave();
        if looped.is_none() {
            self.lock().insert(
                (data, build),
                Entry {
                    view: Arc::clone(view),
                    validator: recorder.freeze(),
                    sources,
                    value: value.clone(),
                },
            );
        }
        (value, looped.is_some_and(|start| start < depth))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(DataId, Build), Entry>> {
        self.entries
            .lock()
            .expect("no build panics while holding the lock")
    }
}

fn build_data(tracked: &TrackedProjectView, data: DataId, build: Build, inputs: &Inputs) -> Built {
    if let Some(part) = tracked.open_data_by_id::<ModelingModule>(data) {
        let model = match build {
            Build::Built => part.persistent().build_with(inputs),
            Build::Shown => part
                .persistent()
                .build_session_with(part.session_data(), inputs),
        };
        return Ok(Shown::Part(Arc::new(model)));
    }
    let assembly = tracked
        .open_data_by_id::<AssemblyModule>(data)
        .ok_or(SourceError::Missing)?;
    let session = (build == Build::Shown).then(|| *assembly.session_data());
    Ok(Shown::Assembly(Arc::new(
        assembly.persistent().build(session, inputs),
    )))
}

/// The value of the entry at `key` when it and its sources still hold on
/// `view`, `checked` holding the sources already checked.
fn valid(
    entries: &HashMap<(DataId, Build), Entry>,
    key: (DataId, Build),
    view: &ProjectView,
    checked: &mut HashMap<DataId, Option<Built>>,
) -> Option<Built> {
    let entry = entries.get(&key)?;
    if !entry.validator.is_cache_valid(&entry.view, view) {
        return None;
    }
    for (source, used) in &entry.sources {
        if !checked.contains_key(source) {
            // A source met again while its own check runs is on a loop, which never holds.
            checked.insert(*source, None);
            let current = valid(entries, (*source, Build::Built), view, checked);
            checked.insert(*source, current);
        }
        if !same(checked[source].as_ref()?, used) {
            return None;
        }
    }
    Some(entry.value.clone())
}

/// Whether the session of `data` shows it as built, `None` when `data` is
/// neither a part nor an assembly of `view`.
fn plain_session(view: &ProjectView, data: DataId) -> Option<bool> {
    if let Some(part) = view.open_data_by_id::<ModelingModule>(data) {
        let session = part.session_data;
        return Some(
            session.draft.is_none()
                && session.rollback == Rollback::End
                && session.hidden_parts.is_empty(),
        );
    }
    let session = view.open_data_by_id::<AssemblyModule>(data)?.session_data;
    Some(session.draft.is_none() && session.hidden.is_empty())
}
