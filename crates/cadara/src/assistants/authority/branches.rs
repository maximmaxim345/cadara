//! The branches of one approval. Each has a `Grant` of its own, which holds
//! everything issued on it, so nothing of one branch is known on another.
use super::jobs::gone;
use super::{
    author_name, changes, json, preflight, replica, text, Authority, BranchId, Call, Error, Grant,
    Listed, LogKey, Models, ModuleRegistry, Open, Project, Role, Tool, Uuid, Value,
};
use design_tools::commands::quoted;
use desktop_mcp::policy::{IDEA, MAX_BRANCHES};
use model_cache::Begun;
use project::{CreateBranchError, ProjectView};
use std::sync::Arc;
use texts::untranslated;

texts::area!(words, "assistants");

pub struct Approval {
    /// Never empty. They share the ID, the role, the author and the project.
    pub branches: Vec<Grant>,
    /// Calls that name no branch use this one. It can be deleted.
    current: BranchId,
    /// The branch the owner shared and its history then.
    shared: (BranchId, Vec<LogKey>),
    /// What the window had built of the shared branch then, for the ideas made from it. The window
    /// is never asked again, so none of them tells what the owner did meanwhile. `None` where no
    /// idea can be made.
    begun: Option<Begun>,
    /// Replies name their branch from the second one on, also once it is alone again.
    several: bool,
}

impl Approval {
    pub(super) fn new(grant: Grant, shared: (BranchId, Vec<LogKey>), begun: Option<Begun>) -> Self {
        Self {
            begun: begun.filter(|_| grant.role == Role::Own),
            current: grant.target.branch,
            branches: vec![grant],
            shared,
            several: false,
        }
    }

    pub const fn several(&self) -> bool {
        self.several
    }

    /// The branch it works on, `None` after that one was deleted.
    pub fn current(&self) -> Option<&Grant> {
        self.branches
            .iter()
            .find(|g| g.target.branch == self.current)
    }

    pub(super) fn front(&self) -> &Grant {
        self.current().unwrap_or(&self.branches[0])
    }

    pub fn id(&self) -> Uuid {
        self.branches[0].id
    }

    pub(super) fn on(&mut self, branch: BranchId) -> Result<&mut Grant, Error> {
        self.branches
            .iter_mut()
            .find(|g| g.target.branch == branch)
            .ok_or(Error::Denied)
    }

    /// The branch `call` works on. Never replace a deleted one by another idea.
    pub(super) fn branch_of(&self, call: &Call) -> Result<BranchId, Error> {
        if let Some(branch) = call.branch() {
            return Ok(BranchId::from_uuid(branch));
        }
        if self.current().is_none() && !matches!(call.tool(), Tool::Branches { .. }) {
            return Err(Error::Design(
                untranslated("The current branch was deleted. Call branches, then switch_branch.")
                    .into(),
            ));
        }
        Ok(self.front().target.branch)
    }

    pub(super) fn switch(&mut self, branch: BranchId) -> Result<Value, Error> {
        let grant = self.on(branch)?;
        let reply = json!({"grant":grant.id,"branch":branch,
            "branch_name":text(&grant.target.branch_name),"result":{"current":true}});
        self.current = branch;
        Ok(reply)
    }

    fn own(&self) -> Result<(), Error> {
        if self.branches[0].role == Role::Own {
            return Ok(());
        }
        Err(Error::Design(
            untranslated("Only a connection approved with Own branch has branches of its own.")
                .into(),
        ))
    }

    /// What `call` compares its branch with.
    pub(super) fn other(&self, call: &Call) -> Result<Option<Other>, Error> {
        let Tool::CompareBranches { with } = call.tool() else {
            return Ok(None);
        };
        self.own()?;
        let Some(with) = with.map(BranchId::from_uuid) else {
            let (branch, heads) = self.shared.clone();
            return Ok(Some(Other::Shared(branch, heads)));
        };
        let other = self.branches.iter().find(|g| g.target.branch == with);
        let other = other.ok_or(Error::Denied)?;
        Ok(Some(Other::Branch(with, other.version)))
    }

    pub(super) fn holds(&self, other: Option<&Other>) -> bool {
        let Some(Other::Branch(branch, version)) = other else {
            return true;
        };
        let mut branches = self.branches.iter();
        branches.any(|g| g.target.branch == *branch && g.version == *version)
    }

    pub(super) fn listed(&self) -> Listed {
        Listed {
            branches: self.branches.iter().map(|g| g.target.branch).collect(),
            current: self.current,
            shared: (self.branches[0].role == Role::Own).then_some(self.shared.0),
        }
    }

    pub(super) fn running(&self, job: Uuid) -> bool {
        self.branches.iter().any(|g| g.running(job))
    }

    /// Answers a call about a job from the slot of `branch`.
    pub(super) fn control(
        &mut self,
        branch: BranchId,
        call: &Call,
    ) -> Result<Option<Value>, Error> {
        let answer = self.on(branch)?.control(call);
        answer.map_err(|error| match error {
            Error::Stale => self.no_job(branch, call),
            error => error,
        })
    }

    /// Why `branch` answers nothing about the job of `call`: another own branch has it, which this
    /// names, or it is gone. A job it has can itself have failed on an old revision.
    fn no_job(&self, branch: BranchId, call: &Call) -> Error {
        let (Tool::JobStatus { job }
        | Tool::JobResult { job }
        | Tool::CancelJob { job }
        | Tool::FinalizeBatch { job, .. }) = call.tool()
        else {
            return Error::Stale;
        };
        match self.branches.iter().find(|g| g.has_job(*job)) {
            Some(own) if own.target.branch == branch => Error::Stale,
            Some(other) => Error::Outdated(format!(
                "{} {}. {}",
                untranslated("This job is from your branch"),
                quoted(&other.target.branch_name),
                untranslated("Name that branch in the call."),
            )),
            None if matches!(call.tool(), Tool::FinalizeBatch { .. }) => Error::Stale,
            None => gone(),
        }
    }

    /// Finishes the reply to a read on `from`. Comments read there are read on every branch.
    pub(super) fn after_read(&mut self, from: BranchId, reply: &mut Value) {
        // The size was checked with the branch, which a later retry can name.
        if !self.several {
            if let Some(fields) = reply.as_object_mut() {
                fields.remove("branch");
            }
        }
        let Some(at) = self.branches.iter().position(|g| g.target.branch == from) else {
            return;
        };
        let (before, rest) = self.branches.split_at_mut(at);
        if let Some((read, after)) = rest.split_first_mut() {
            for grant in before.iter_mut().chain(after) {
                grant.unread.read_like(&read.unread);
            }
        }
    }

    /// What people wrote that it has not read, on the current branch and on the others. The count
    /// for the shared branch is there without a current one too.
    pub(super) fn tell_unread(&self, status: &mut Value) {
        if let Some(current) = self.current() {
            current.tell_unread(status);
        } else {
            self.front().tell_started(status);
        }
        let others = self
            .branches
            .iter()
            .filter(|g| g.target.branch != self.current);
        let others: Vec<Value> = others
            .filter_map(|g| {
                let mut unread = g.unread.summary()?;
                unread["branch"] = json!(g.target.branch);
                Some(unread)
            })
            .collect();
        if !others.is_empty() {
            status["unread_on_other_branches"] = json!(others);
        }
    }

    /// Names the branch in a reply that may not say it yet.
    pub fn name(&self, branch: BranchId, reply: &mut Value) {
        if self.several {
            reply["branch"] = json!(branch);
        }
    }
}

/// The other side of a comparison.
#[derive(Clone, Debug)]
pub(super) enum Other {
    Branch(BranchId, usize),
    Shared(BranchId, Vec<LogKey>),
}

impl Other {
    pub fn read(&self, project: &Project, reg: &ModuleRegistry) -> Result<Value, Error> {
        let here = project.applied_changes(reg, project.current_branch());
        let (id, there) = match self {
            Self::Branch(branch, _) => (json!(branch), project.applied_changes(reg, *branch)),
            Self::Shared(branch, heads) => (
                json!("shared"),
                project.applied_changes_at(reg, *branch, heads),
            ),
        };
        let mut result = super::super::design::compare(project, reg, &here, &there)?;
        result["with"] = id;
        Ok(result)
    }
}

/// Whether an idea holds the words the connections box has for the current branch.
fn says_current(name: &str) -> bool {
    let mark = words::assistants_works_on("").to_lowercase();
    let mark = mark.trim_start_matches(|c: char| !c.is_alphanumeric());
    name.to_lowercase().contains(mark)
}

impl Authority {
    /// The window makes the branch, like the first one at approval. The
    /// assistant chooses words and a branch it already has, never entries.
    pub fn create_branch(
        &mut self,
        channel: Uuid,
        open: Open<'_>,
        call: &Call,
        live: impl Fn() -> bool,
    ) -> Result<Value, Error> {
        let Open {
            project: host,
            cache,
            reg,
        } = open;
        self.check(channel, host, cache, reg)?;
        let connection = self.connection_mut(channel).ok_or(Error::Denied)?;
        let approval = connection.grant.as_mut();
        let approval = approval
            .filter(|a| a.id() == call.grant())
            .ok_or(Error::Denied)?;
        let Tool::CreateBranch { name, from } = call.tool() else {
            return Err(Error::Invalid);
        };
        approval.own()?;
        if says_current(name) {
            return Err(Error::Design(IDEA.into()));
        }
        if approval.branches.len() >= MAX_BRANCHES {
            return Err(Error::Design(
                untranslated("This connection has 8 branches. Go on with one of them or ask the owner to delete one in History.")
                    .into(),
            ));
        }
        let before = from.map(BranchId::from_uuid);
        let (from, taken) = match before {
            Some(from) => (approval.on(from)?.target.branch, host.heads()),
            None => approval.shared.clone(),
        };
        let front = approval.front();
        let (id, author, mut target) = (front.id, front.author, front.target.clone());
        target.branch = BranchId::new();
        target.branch_name = format!("{}: {name}", author_name(&connection.label));
        let mut replica = replica(host, author, &connection.label, from);
        replica
            .create_branch_at(target.branch, &target.branch_name, from, taken, reg)
            .map_err(|error| match error {
                CreateBranchError::Name => {
                    let hint = untranslated("Call branches, it may exist already.");
                    Error::Design(format!("{error} {hint}"))
                }
                _ => Error::Failed,
            })?;
        let branch = target.branch;
        let reply = json!({"grant":id,"branch":branch,"branch_name":text(&target.branch_name),
            "result":{"current":true}});
        preflight(&reply)?;
        // Everything that can fail does so before the project gets the branch.
        let entries = &replica.log()[host.log_len()..];
        let grant = changes::receive_checked(host, entries, reg, live, |trial| {
            let mut branches = approval.branches.iter();
            let before = before.and_then(|id| branches.find(|g| g.target.branch == id));
            let models = |view: &Arc<ProjectView>| match before {
                Some(before) => Models::after(cache, &before.models, view),
                None => Models::new(cache, approval.begun.as_ref()),
            };
            let open = (trial, cache, reg);
            let mut grant = Grant::new(id, target, Role::Own, author, models, open)?;
            let front = approval.front();
            grant.start = front.start.as_ref().map(|s| s.of(branch, trial, reg));
            grant.unread.read_like(&front.unread);
            Ok(grant)
        })?;
        approval.branches.push(grant);
        approval.current = branch;
        approval.several = true;
        connection.answering = vec![branch];
        Ok(reply)
    }
}
