//! What a build reads from the rest of its project, built through the cache.

use crate::{Build, Built, ModelCache};
use assembly_module::build::{SourceError, Sources};
use assembly_module::references::insertable;
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::insert::InsertError;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::ModelingModule;
use project::{Attachment, AttachmentId, DataId, DocumentId, ProjectView, TrackedProjectView};
use std::cell::RefCell;
use std::sync::Arc;

/// The data a build is building right now, outermost first, to refuse
/// placing one inside itself where [`insertable`] can't see the loop.
#[derive(Debug, Default)]
pub struct Chain {
    building: RefCell<Vec<DataId>>,
    /// Per build in `building`, the shallowest depth a loop inside it reached back to.
    loops: RefCell<Vec<Option<usize>>>,
}

impl Chain {
    /// Starts building `data` and returns its depth, `None` when `data` is already being built.
    pub fn enter(&self, data: DataId) -> Option<usize> {
        let mut building = self.building.borrow_mut();
        if let Some(depth) = building.iter().position(|d| *d == data) {
            if let Some(innermost) = self.loops.borrow_mut().last_mut() {
                *innermost = Some(innermost.map_or(depth, |start| start.min(depth)));
            }
            return None;
        }
        building.push(data);
        self.loops.borrow_mut().push(None);
        Some(building.len() - 1)
    }

    /// Ends the innermost build and returns the shallowest depth a loop inside it reached.
    pub fn leave(&self) -> Option<usize> {
        self.building.borrow_mut().pop();
        let mut loops = self.loops.borrow_mut();
        let start = loops.pop().flatten();
        if let (Some(start), Some(outer)) = (start, loops.last_mut()) {
            *outer = Some(outer.map_or(start, |o| o.min(start)));
        }
        start
    }
}

/// The sources and attachments of one build, recording the source entries it used.
pub struct Inputs<'a> {
    cache: &'a ModelCache,
    /// The data being built.
    host: DataId,
    view: &'a Arc<ProjectView>,
    tracked: &'a TrackedProjectView,
    chain: &'a Chain,
    sources: RefCell<Vec<(DataId, Built)>>,
}

impl<'a> Inputs<'a> {
    pub const fn new(
        cache: &'a ModelCache,
        host: DataId,
        view: &'a Arc<ProjectView>,
        tracked: &'a TrackedProjectView,
        chain: &'a Chain,
    ) -> Self {
        Self {
            cache,
            host,
            view,
            tracked,
            chain,
            sources: RefCell::new(Vec::new()),
        }
    }

    pub fn into_sources(self) -> Vec<(DataId, Built)> {
        self.sources.into_inner()
    }

    fn source(&self, data: DataId) -> Built {
        let (value, looped) = self.cache.entry(self.view, data, Build::Built, self.chain);
        let mut sources = self.sources.borrow_mut();
        if sources.iter().all(|(recorded, _)| *recorded != data) {
            sources.push((data, value.clone()));
        }
        drop(sources);
        if looped {
            Err(SourceError::Loop)
        } else {
            value
        }
    }
}

impl Sources for Inputs<'_> {
    fn built(&self, data: DataId) -> Result<Arc<BuiltModel>, SourceError> {
        insertable(self.tracked, self.host, data)?;
        self.source(data).map(|shown| Arc::clone(shown.model()))
    }
}

impl ProjectInputs for Inputs<'_> {
    fn built(&self, document: DocumentId) -> Result<Arc<BuiltModel>, InsertError> {
        let document = self
            .tracked
            .open_document(document)
            .ok_or(InsertError::Missing)?;
        let data = document
            .open_data_by_type::<ModelingModule>()
            .next()
            .map(DataId::from)
            .ok_or(InsertError::Missing)?;
        match self.source(data) {
            Ok(shown) => Ok(Arc::clone(shown.model())),
            Err(SourceError::Loop) => Err(InsertError::Cycle),
            Err(_) => Err(InsertError::Missing),
        }
    }

    fn attachment(&self, id: AttachmentId) -> Option<Arc<Attachment>> {
        self.tracked.attachment(id).cloned()
    }
}
