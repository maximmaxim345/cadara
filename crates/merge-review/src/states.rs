//! The three states of a merge with what tells whose change is whose.

use crate::{Author, Fields};
use assembly_module::assembly::Assembly;
use assembly_module::names::{instance_name, source_name};
use assembly_module::AssemblyModule;
use project::{
    BranchId, DataId, DocumentId, LogEntry, LogKey, LogPayload, MergeProposal, MergeSide,
    ModuleRegistry, Project, ProjectView, ProjectViewError, SessionId, UserId,
};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

/// The names of the branches of a project.
pub struct BranchNames(HashMap<BranchId, String>);

impl BranchNames {
    pub fn of(&self, branch: BranchId) -> String {
        let name = self.0.get(&branch).cloned();
        name.unwrap_or_else(|| "the other branch".into())
    }
}

pub fn branch_names(
    project: &Project,
    reg: &ModuleRegistry,
) -> Result<BranchNames, ProjectViewError> {
    let branches = project.branches(reg)?.into_iter();
    Ok(BranchNames(branches.map(|b| (b.id, b.name)).collect()))
}

/// Who wrote each entry of a project.
#[derive(Debug)]
pub struct Writers {
    sessions: HashMap<SessionId, (UserId, Option<String>)>,
    times: HashMap<LogKey, SystemTime>,
}

impl Writers {
    pub fn of(project: &Project) -> Self {
        let mut sessions = HashMap::new();
        for entry in project.log() {
            if let LogPayload::NewSession { user, name, .. } = entry.payload() {
                sessions
                    .entry(entry.key().session)
                    .or_insert_with(|| (*user, name.clone()));
            }
        }
        let times = project.log().iter().map(|e| (e.key(), e.time()));
        Self {
            sessions,
            times: times.collect(),
        }
    }

    pub fn author(&self, key: &LogKey) -> Author {
        let session = self.sessions.get(&key.session);
        Author {
            user: session.map(|(user, _)| *user),
            name: session.and_then(|(_, name)| name.clone()),
            time: self.times.get(key).copied(),
        }
    }
}

/// The changes a branch lost already, by their data, entry and object.
pub type Known = HashSet<(DataId, LogKey, String)>;

/// The two branches of a merge, which stay the same while the user chooses.
#[derive(Debug)]
pub struct Branches {
    pub before: Arc<ProjectView>,
    pub source: Arc<ProjectView>,
    /// The changes each branch applied.
    into: BTreeSet<LogKey>,
    from: BTreeSet<LogKey>,
    /// The place of each entry in the log of the open branch before the merge.
    entries: HashMap<LogKey, usize>,
    into_name: String,
    from_name: String,
    writers: Writers,
    /// What the two lost without the merge, once a list asked for it.
    lost: OnceLock<Known>,
}

impl Branches {
    pub fn of(proposal: &MergeProposal, reg: &ModuleRegistry) -> Result<Self, ProjectViewError> {
        let names = branch_names(proposal.before(), reg)?;
        let entries = proposal.before().log().iter().enumerate();
        Ok(Self {
            before: Arc::new(proposal.before().create_view(reg)?),
            source: Arc::new(proposal.source().create_view(reg)?),
            into: proposal.before().applied_changes(reg, proposal.into()),
            from: proposal.source().applied_changes(reg, proposal.from()),
            entries: entries.map(|(at, entry)| (entry.key(), at)).collect(),
            into_name: names.of(proposal.into()),
            from_name: names.of(proposal.from()),
            writers: Writers::of(proposal.before()),
            lost: OnceLock::new(),
        })
    }
}

/// A merge as its review reads it.
#[derive(Clone, Copy)]
pub struct States<'s> {
    pub proposal: &'s MergeProposal,
    pub before: &'s Arc<ProjectView>,
    pub source: &'s Arc<ProjectView>,
    pub result: &'s Arc<ProjectView>,
    branches: &'s Branches,
}

impl<'s> States<'s> {
    pub const fn of(
        proposal: &'s MergeProposal,
        branches: &'s Branches,
        result: &'s Arc<ProjectView>,
    ) -> Self {
        Self {
            proposal,
            before: &branches.before,
            source: &branches.source,
            result,
            branches,
        }
    }

    /// The views to find an object in, the result first.
    pub fn views(&self) -> [&'s ProjectView; 3] {
        [self.result, self.before, self.source]
    }

    pub fn fields(&self) -> Fields<'_> {
        Fields {
            view: self.result,
            writers: &self.branches.writers,
            sides: Box::new(|key| self.side(key)),
            into: &self.branches.into_name,
            from: Some(&self.branches.from_name),
        }
    }

    /// What the two branches lost without the merge.
    pub fn known_lost(&self, reg: &ModuleRegistry) -> Result<&'s Known, ProjectViewError> {
        if let Some(known) = self.branches.lost.get() {
            return Ok(known);
        }
        let merge = self.proposal;
        let mut lost = merge.before().lost_edits(reg, merge.into())?;
        lost.extend(merge.source().lost_edits(reg, merge.from())?);
        let lost = lost.into_iter();
        let known = lost.map(|lost| (lost.data, lost.entry, lost.object.to_string()));
        Ok(self.branches.lost.get_or_init(|| known.collect()))
    }

    pub fn side(&self, key: &LogKey) -> Option<MergeSide> {
        let Branches { into, from, .. } = self.branches;
        match (into.contains(key), from.contains(key)) {
            (true, true) => Some(MergeSide::Both),
            (true, false) => Some(MergeSide::Into),
            (false, true) => Some(MergeSide::From),
            (false, false) => None,
        }
    }

    pub fn entry(&self, key: &LogKey) -> Option<&'s LogEntry> {
        let at = *self.branches.entries.get(key)?;
        self.proposal.before().log().get(at)
    }

    /// The entries only one branch had, in key order, those of the open branch first.
    pub fn apart(&self) -> [Vec<&'s LogEntry>; 2] {
        let only = |a: &BTreeSet<LogKey>, b: &BTreeSet<LogKey>| {
            a.difference(b).filter_map(|key| self.entry(key)).collect()
        };
        let Branches { into, from, .. } = self.branches;
        [only(into, from), only(from, into)]
    }

    /// The entries both branches have, in key order.
    pub fn shared(&self) -> Vec<&'s LogEntry> {
        let shared = self.branches.into.intersection(&self.branches.from);
        shared.filter_map(|key| self.entry(key)).collect()
    }

    pub fn branch(&self, side: MergeSide) -> Option<&'s str> {
        match side {
            MergeSide::Into => Some(&self.branches.into_name),
            MergeSide::From => Some(&self.branches.from_name),
            MergeSide::Both => None,
        }
    }
}

/// The document of `data` with its path, in the first of `views` that has it.
pub fn document_of(views: &[&ProjectView], data: DataId) -> (Option<DocumentId>, String) {
    let found = views.iter().find_map(|view| {
        let document = view.owner_of(data)?;
        let path = view
            .open_document(document)?
            .path()
            .map(ToString::to_string);
        Some((Some(document), path.unwrap_or_default()))
    });
    found.unwrap_or_default()
}

/// The name of `object` of `data`, in the first of `views` that has it.
pub fn object_name(
    views: &[&ProjectView],
    reg: &ModuleRegistry,
    data: DataId,
    object: &Value,
) -> Option<String> {
    if object.is_null() {
        return None;
    }
    views.iter().find_map(|view| {
        view.object_name(reg, data, object)
            .or_else(|| placed_name(view, data, object))
    })
}

/// The name of a placement that is named after what it places.
fn placed_name(view: &ProjectView, data: DataId, object: &Value) -> Option<String> {
    let id = serde_json::from_value(object.get("instance")?.clone()).ok()?;
    let assembly = assembly(view, data)?;
    assembly.instance(id)?;
    Some(instance_name(view, assembly.instances(), id))
}

pub fn assembly(view: &ProjectView, data: DataId) -> Option<&Assembly> {
    let assembly = view.open_data_by_id::<AssemblyModule>(data)?;
    Some(assembly.persistent)
}

/// The name of the document or inline part that `data` is.
pub fn data_name(views: &[&ProjectView], data: DataId) -> String {
    let holds = views.iter().find(|view| view.owner_of(data).is_some());
    holds.map_or_else(|| "A part".into(), |view| source_name(view, data))
}
