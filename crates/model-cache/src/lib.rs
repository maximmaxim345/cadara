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
mod reads;

use assembly_module::build::{BuiltAssembly, SourceError};
use assembly_module::AssemblyModule;
use inputs::{Chain, Inputs};
use modeling_module::expression::ParameterOverrides;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::session_data::Rollback;
use modeling_module::ModelingModule;
use project::{CacheValidator, DataId, ProjectView, TrackedProjectView};
use reads::Read;
use std::collections::{HashMap, HashSet};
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

/// What one entry builds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    data: DataId,
    build: Build,
    /// Only those that change a parameter of a part, so equal builds share one entry.
    overrides: ParameterOverrides,
}

impl Key {
    /// The key of `data` built as `build` with the overrides of `overrides` that change it on `view`.
    fn new(view: &ProjectView, data: DataId, build: Build, overrides: &ParameterOverrides) -> Self {
        let overrides = view
            .open_data_by_id::<ModelingModule>(data)
            .map_or_default(|part| part.persistent.effective_overrides(overrides));
        Self {
            data,
            build,
            overrides,
        }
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
    sources: Vec<(Key, Built)>,
    /// What the build and the builds of its sources read.
    reads: Arc<[Read]>,
    /// Built while placing one of the data being built, which never holds again.
    looped: bool,
    value: Built,
}

/// An entry's value, whether its build ran into a loop above its data, and every read it depends on.
struct Found {
    value: Built,
    looped: bool,
    reads: Arc<[Read]>,
}

#[derive(Debug, Default)]
pub struct ModelCache {
    entries: Mutex<HashMap<Key, Entry>>,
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
        let key = Key::new(view, data, Build::Built, &ParameterOverrides::new());
        self.entry(view, key, &Chain::default())
            .value
            .map(|shown| Arc::clone(shown.model()))
    }

    /// As this session shows it: draft, rollback bar, hidden parts. `None`
    /// when `data` is neither a part nor an assembly of `view`.
    #[must_use]
    pub fn shown(&self, view: &Arc<ProjectView>, data: DataId) -> Option<Shown> {
        let key = Key::new(
            view,
            data,
            shown_build(view, data)?,
            &ParameterOverrides::new(),
        );
        self.entry(view, key, &Chain::default()).value.ok()
    }

    /// Like [`Self::shown`], also making every read the result depends on
    /// through `view`, so a cache keyed on its recorder sees when it changes.
    #[must_use]
    pub fn shown_tracked(&self, view: &TrackedProjectView, data: DataId) -> Option<Shown> {
        Read::Data(data).repeat(view);
        Read::Session(data).repeat(view);
        let build = shown_build(view.untracked(), data)?;
        let key = Key::new(view.untracked(), data, build, &ParameterOverrides::new());
        let found = self.entry(view.untracked(), key, &Chain::default());
        for read in found.reads.iter() {
            read.repeat(view);
        }
        found.value.ok()
    }

    /// Drops the entries of data `view` no longer holds, those of the
    /// session views `view` shows as built, and overridden builds no entry places.
    pub fn retain(&self, view: &ProjectView) {
        let mut entries = self.lock();
        let placed: HashSet<Key> = entries
            .values()
            .flat_map(|e| e.sources.iter().map(|(key, _)| key.clone()))
            .collect();
        entries.retain(|key, _| {
            plain_session(view, key.data).is_some_and(|plain| key.build == Build::Built || !plain)
                && (key.overrides.is_empty() || placed.contains(key))
        });
    }

    /// The valid entry of `key`, else a new build.
    fn entry(&self, view: &Arc<ProjectView>, key: Key, chain: &Chain) -> Found {
        let Some(depth) = chain.enter(key.data) else {
            return Found {
                value: Err(SourceError::Loop),
                looped: true,
                reads: Arc::from([]),
            };
        };
        let cached = {
            let entries = self.lock();
            valid(&entries, &key, view, &mut HashMap::new())
                .map(|value| (value, Arc::clone(&entries[&key].reads)))
        };
        if let Some((value, reads)) = cached {
            chain.leave();
            return Found {
                value,
                looped: false,
                reads,
            };
        }
        let (tracked, recorder) = TrackedProjectView::new(Arc::clone(view));
        let inputs = Inputs::new(self, key.data, view, &tracked, chain);
        let value = build_data(&tracked, &key, &inputs);
        let (sources, reads) = inputs.into_parts();
        let reads: Arc<[Read]> = reads.into();
        let looped = chain.leave();
        self.lock().insert(
            key,
            Entry {
                view: Arc::clone(view),
                validator: recorder.freeze(),
                sources,
                reads: Arc::clone(&reads),
                looped: looped.is_some(),
                value: value.clone(),
            },
        );
        Found {
            value,
            looped: looped.is_some_and(|start| start < depth),
            reads,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Entry>> {
        self.entries
            .lock()
            .expect("no build panics while holding the lock")
    }
}

fn build_data(tracked: &TrackedProjectView, key: &Key, inputs: &Inputs) -> Built {
    let (data, build) = (key.data, key.build);
    inputs.note(Read::Data(data));
    if build == Build::Shown {
        inputs.note(Read::Session(data));
    }
    if let Some(part) = tracked.open_data_by_id::<ModelingModule>(data) {
        let model = match build {
            Build::Built if key.overrides.is_empty() => part.persistent().build_with(inputs),
            Build::Built => part
                .persistent()
                .overridden(&key.overrides)
                .build_with(inputs),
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
    entries: &HashMap<Key, Entry>,
    key: &Key,
    view: &ProjectView,
    checked: &mut HashMap<Key, Option<Built>>,
) -> Option<Built> {
    let entry = entries.get(key)?;
    if entry.looped || !entry.validator.is_cache_valid(&entry.view, view) {
        return None;
    }
    for (source, used) in &entry.sources {
        if !checked.contains_key(source) {
            // A source met again while its own check runs is on a loop, which never holds.
            checked.insert(source.clone(), None);
            let current = valid(entries, source, view, checked);
            checked.insert(source.clone(), current);
        }
        if !same(checked[source].as_ref()?, used) {
            return None;
        }
    }
    Some(entry.value.clone())
}

fn shown_build(view: &ProjectView, data: DataId) -> Option<Build> {
    Some(if plain_session(view, data)? {
        Build::Built
    } else {
        Build::Shown
    })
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
    Some(session.draft.is_none() && session.drag.is_none() && session.hidden.is_empty())
}
