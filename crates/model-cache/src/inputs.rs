//! What a build reads from the rest of its project, built through the cache.

use crate::reads::Read;
use crate::shelf::Counts;
use crate::PartStep;
use crate::{Build, Built, ModelCache};
use assembly_module::build::{BuiltAssembly, Failure, SourceError, Sources};
use assembly_module::flexible::PlacedWith;
use assembly_module::references::insertable;
use modeling_module::expression::Parameter;
use modeling_module::inputs::{Halt, ProjectInputs, WalkedStep};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::ModelingModule;
use project::{Attachment, AttachmentId, DataId, ProjectView, TrackedProjectView};
use std::cell::RefCell;
use std::sync::Arc;

/// Hears the step a build walks, `None` once its walk ended.
pub type Report = Arc<dyn Fn(Option<PartStep>) + Send + Sync>;

/// The data a build is building right now, outermost first, to refuse
/// placing one inside itself where [`insertable`] can't see the loop.
#[derive(Default)]
pub struct Chain {
    building: RefCell<Vec<DataId>>,
    /// Per build in `building`, the shallowest depth a loop inside it reached back to.
    loops: RefCell<Vec<Option<usize>>>,
    report: Option<Report>,
}

impl std::fmt::Debug for Chain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Chain")
            .field("building", &self.building)
            .field("loops", &self.loops)
            .finish_non_exhaustive()
    }
}

impl Chain {
    pub fn reporting(report: Report) -> Self {
        Self {
            report: Some(report),
            ..Self::default()
        }
    }

    pub fn report(&self, step: Option<PartStep>) {
        if let Some(report) = &self.report {
            report(step);
        }
    }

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

/// A source build a build placed, with what it held then.
pub type Source = ((DataId, Build), Built);

/// The sources and attachments of one build, recording the source entries it used.
pub struct Inputs<'a> {
    cache: &'a ModelCache,
    /// The data being built.
    host: DataId,
    /// The claim the build runs in, whose step only a build still holding it notes.
    claim: Option<u64>,
    /// Whether the build notice may name the step this build walks.
    named: bool,
    view: &'a Arc<ProjectView>,
    tracked: &'a TrackedProjectView,
    chain: &'a Chain,
    /// Whether a build let go of leaves out the steps it has not walked, since it keeps none.
    ends_early: bool,
    /// The source placed with its open draft, with the overrides of each instance.
    showing: Option<DataId>,
    sources: RefCell<Vec<Source>>,
    reads: RefCell<Vec<Read>>,
    outer: RefCell<Option<OuterRead>>,
}

impl<'a> Inputs<'a> {
    pub const fn new(
        cache: &'a ModelCache,
        host: DataId,
        claim: Option<u64>,
        named: bool,
        view: &'a Arc<ProjectView>,
        tracked: &'a TrackedProjectView,
        chain: &'a Chain,
    ) -> Self {
        Self {
            cache,
            host,
            claim,
            named,
            view,
            tracked,
            chain,
            ends_early: false,
            showing: None,
            sources: RefCell::new(Vec::new()),
            reads: RefCell::new(Vec::new()),
            outer: RefCell::new(None),
        }
    }

    /// These inputs placing `showing` with its open draft at every instance.
    pub const fn showing(mut self, showing: Option<DataId>) -> Self {
        self.showing = showing;
        self
    }

    /// These inputs ending the walk at its next step once the build was let go of, if `ends`.
    pub const fn ending_early(mut self, ends: bool) -> Self {
        self.ends_early = ends;
        self
    }

    /// Notes that the walk of the data being built ended.
    pub fn walked(&self) {
        self.chain.report(None);
        if self.named && self.current() {
            self.cache.walking_now().remove(&self.host);
        }
    }

    /// Whether no stop abandoned the build, which a fresh build then replaces.
    fn current(&self) -> bool {
        self.claim
            .is_none_or(|claim| self.cache.building.holds(claim))
    }

    /// The outer parameters the build read, `None` when it read none.
    pub fn take_outer(&self) -> Option<OuterRead> {
        self.outer.take()
    }

    /// The source entries, and the reads of this build and of its sources.
    pub fn into_parts(self) -> (Vec<Source>, Vec<Read>) {
        (self.sources.into_inner(), self.reads.into_inner())
    }

    pub fn note(&self, read: Read) {
        let mut reads = self.reads.borrow_mut();
        if !reads.contains(&read) {
            reads.push(read);
        }
    }

    fn source(&self, data: DataId, with: PlacedWith<'_>) -> Built {
        if let Some(edited) = self.showing {
            // Whether a draft is open decides the build, so a draft opening or closing is a change.
            self.note(Read::Session(edited));
        }
        let build = crate::shown_source_build(self.view, data, with, self.showing);
        let found = self.cache.entry(self.view, data, build, with, self.chain);
        for read in found.reads.iter() {
            self.note(*read);
        }
        let mut sources = self.sources.borrow_mut();
        if sources
            .iter()
            .all(|(recorded, _)| *recorded != (data, build))
        {
            sources.push(((data, build), found.value.clone()));
        }
        drop(sources);
        if found.looped {
            Err(SourceError::Loop)
        } else {
            found.value
        }
    }
}

impl Sources for Inputs<'_> {
    fn built(&self, data: DataId, with: PlacedWith<'_>) -> Result<Arc<BuiltModel>, SourceError> {
        self.note(Read::Placeable {
            host: self.host,
            source: data,
        });
        insertable(self.tracked, self.host, data)?;
        self.source(data, with)
            .map(|shown| Arc::clone(shown.model()))
    }

    fn attachment(&self, id: AttachmentId) -> Option<Arc<Attachment>> {
        ProjectInputs::attachment(self, id)
    }

    fn failures(&self, data: DataId) -> Vec<Failure> {
        let sources = self.sources.borrow();
        sources
            .iter()
            .filter(|((source, _), _)| *source == data)
            .find_map(|(_, built)| built.as_ref().ok()?.output::<BuiltAssembly>())
            .map_or_default(|assembly| assembly.failures.clone())
    }

    fn assembly(&self, data: DataId, with: PlacedWith<'_>) -> Option<Arc<BuiltAssembly>> {
        self.source(data, with).ok()?.output()
    }
}

impl ProjectInputs for Inputs<'_> {
    fn attachment(&self, id: AttachmentId) -> Option<Arc<Attachment>> {
        self.note(Read::Attachment(id));
        self.tracked.attachment(id).cloned()
    }

    fn walking(&self, step: WalkedStep) {
        let step = PartStep {
            part: self.host,
            step,
        };
        if self.current() {
            self.cache.note(self.claim, Some(step));
            if self.named {
                let mut walking = self.cache.walking_now();
                // A walk waiting for this step notes it too, which must not make it look newer.
                if walking.get(&self.host).is_none_or(|(now, _)| *now != step) {
                    walking.insert(self.host, (step, web_time::Instant::now()));
                }
            }
        }
        self.chain.report(Some(step));
    }

    fn ended(&self) -> bool {
        self.cache.building.ended()
    }

    fn names_read(&self) {
        let names = Read::Names(self.host);
        self.note(names);
        names.repeat(self.tracked, &self.cache.kinds);
    }

    fn halted(&self, step: WalkedStep) -> Option<Halt> {
        let building = &self.cache.building;
        if building.ended() || (self.ends_early && building.stopped()) {
            return Some(Halt::Stopped);
        }
        Counts::add(&self.cache.counts.steps);
        let step = PartStep {
            part: self.host,
            step,
        };
        self.cache.halts().get(&step).copied()
    }

    fn outer_parameters(&self, names: &[String]) -> Vec<Parameter> {
        if names.is_empty() {
            return Vec::new();
        }
        self.note(Read::Outer(self.host));
        let read = OuterRead::new(self.view, self.host, names.to_vec());
        let values = read.values.clone();
        *self.outer.borrow_mut() = Some(read);
        values
    }
}

/// The names a part build read from the assembly around it, and what they held.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OuterRead {
    names: Vec<String>,
    values: Vec<Parameter>,
}

impl OuterRead {
    fn new(view: &ProjectView, part: DataId, names: Vec<String>) -> Self {
        let values = assembly_module::host_parameters(view, part)
            .map_or_default(|(_, table)| table.as_outer_of(&names));
        Self { names, values }
    }

    /// Whether the names still hold the same in `view`.
    pub fn holds(&self, view: &ProjectView, part: DataId) -> bool {
        Self::new(view, part, self.names.clone()) == *self
    }
}

/// The parameters the steps and parameters of `part` read of the assembly it sits inline in.
pub fn outer_read(view: &ProjectView, part: DataId) -> Vec<Parameter> {
    let names = view
        .open_data_by_id::<ModelingModule>(part)
        .map_or_default(|part| part.persistent.outer_names(part.persistent.steps()));
    OuterRead::new(view, part, names).values
}

/// The parameters of the assembly `part` sits inline in, as the part reads them.
#[must_use]
pub fn outer_parameters(view: &ProjectView, part: DataId) -> Vec<Parameter> {
    assembly_module::host_parameters(view, part).map_or_default(|(_, table)| table.as_outer())
}
