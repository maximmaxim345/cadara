//! Window-owned, in-memory grants. Neither a reported name, a project path,
//! nor a tab selection can identify a channel or confer access.
#[path = "authority/branches.rs"]
pub mod branches;
#[path = "authority/changes.rs"]
mod changes;
#[path = "authority/expiry.rs"]
mod expiry;
#[path = "authority/export.rs"]
mod export;
#[path = "authority/jobs.rs"]
mod jobs;
#[path = "authority/replies.rs"]
mod replies;
#[path = "authority/revert.rs"]
pub mod revert;
#[path = "authority/review.rs"]
mod review;
#[path = "authority/scope.rs"]
mod scope;
#[path = "authority/start.rs"]
mod start;
#[path = "authority/typed.rs"]
mod typed;
#[path = "authority/unread.rs"]
mod unread;

use super::design::{inspection::GeometryKey, Listed};
use branches::{Approval, Other};
use desktop_mcp::policy::Selection;

use desktop_mcp::policy::{text, Call, Error, Role, Section, Tool};
use model_cache::{Begun, Halt, ModelCache, PartStep, Shelf};
use modeling_module::expression::LengthUnit;
use project::{
    Access, Branch, BranchId, LogEntry, LogKey, ModuleRegistry, Project, ProjectSource,
    ProjectView, UserId,
};
use serde_json::{json, Value};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use texts::untranslated;
use uuid::Uuid;

const MAX_WORKERS: usize = 4;
/// The most of them one connection has running, so the others get one too.
const MAX_OF_ONE: usize = 2;
/// How long a call may run before a job takes its place, below the 60 s many clients wait.
const ANSWER_WITHIN: Duration = Duration::from_secs(45);

/// The cache moves with the open project when switching tabs. A weak handle
/// prevents address reuse without keeping a closed project alive.
#[derive(Clone, Debug)]
pub struct Target {
    pub path: PathBuf,
    pub name: String,
    pub project: Uuid,
    pub branch: BranchId,
    pub branch_name: String,
    pub main_name: String,
    pub has_documents: bool,
    instance: Weak<ModelCache>,
    owner: UserId,
}

impl Target {
    pub fn new(
        path: PathBuf,
        name: String,
        project: &Project,
        cache: &Arc<ModelCache>,
        view: &project::ProjectView,
    ) -> Option<Self> {
        let branches = project.branch_list_in(view).unwrap_or_default();
        Some(Self {
            path,
            name,
            project: project.uuid(),
            branch: project.current_branch(),
            branch_name: branches.name(project.current_branch())?.to_owned(),
            main_name: branches.name(BranchId::main())?.to_owned(),
            has_documents: view.documents().next().is_some(),
            instance: Arc::downgrade(cache),
            owner: project.user(),
        })
    }

    pub fn matches(&self, project: &Project, cache: &Arc<ModelCache>) -> bool {
        self.instance.ptr_eq(&Arc::downgrade(cache))
            && project.uuid() == self.project
            && project.user() == self.owner
            && project.access() == Access::Edit
            && project.write_refusal_on(self.branch).is_none()
    }

    /// Whether `other` is the same open project, called the same as when a person read it.
    pub fn reads_as(&self, other: &Self) -> bool {
        self.instance.ptr_eq(&other.instance)
            && self.path == other.path
            && self.project == other.project
            && self.owner == other.owner
            && self.branch == other.branch
            && self.name == other.name
            && self.branch_name == other.branch_name
            && self.main_name == other.main_name
    }

    fn branch_name(&self, project: &Project, reg: &ModuleRegistry) -> Result<String, Error> {
        project
            .branches(reg)
            .map_err(|_| Error::Failed)?
            .into_iter()
            .find(|b| b.id == self.branch)
            .map(|b| b.name)
            .ok_or(Error::Denied)
    }
}

/// What one check looks up once for all branches of an approval. The list of branches and the
/// comments on the shared one each take a replay of the log.
#[derive(Default)]
struct Shared {
    branches: OnceCell<Vec<Branch>>,
    written: start::Written,
}

impl Shared {
    /// Empty when the project can not be read.
    fn branches(&self, host: &Project, reg: &ModuleRegistry) -> &[Branch] {
        let list = || host.branches(reg).unwrap_or_default();
        self.branches.get_or_init(list)
    }
}

pub struct Open<'a> {
    pub project: &'a mut Project,
    pub cache: &'a Arc<ModelCache>,
    pub reg: &'a ModuleRegistry,
}

/// The models built for one grant, or for one revert, kept until it ends. The
/// window takes them when it shows the same state, and goes on doing so after.
/// The other way there is only the [`Begun`] taken when a person approves, or
/// starts the revert. Nothing an assistant can cause looks at the window again.
pub struct Models {
    shelf: Arc<Shelf>,
    window: Weak<ModelCache>,
}

impl Models {
    pub fn new(window: &Arc<ModelCache>, begun: Option<&Begun>) -> Self {
        Self {
            shelf: window.shelf(begun),
            window: Arc::downgrade(window),
        }
    }

    /// Those of a branch made from the one of `before`, where it holds `state`.
    fn after(window: &Arc<ModelCache>, before: &Self, state: &ProjectView) -> Self {
        Self {
            shelf: window.shelf_after(&before.shelf, state),
            window: Arc::downgrade(window),
        }
    }
}

impl Drop for Models {
    fn drop(&mut self) {
        if let Some(window) = self.window.upgrade() {
            window.retire(&self.shelf);
        }
    }
}

/// What one approval allows on one branch. The grants of its other branches
/// share the ID and nothing issued here, see `branches::Approval`.
pub struct Grant {
    pub id: Uuid,
    pub target: Target,
    pub role: Role,
    author: UserId,
    checked: usize,
    observed: usize,
    // Two assistants can edit independent branches of the same project.
    // Remember the log length at the last change to this branch. Other
    // branches, user state and session-only entries do not expire reads.
    version: usize,
    applied: BTreeSet<LogKey>,
    halts: HashMap<PartStep, Halt>,
    models: Models,
    // The state an edit may build on. A read hands it out, and so does the
    // write that led to it.
    read: Option<Uuid>,
    expired: Option<expiry::Expired>,
    unread: unread::Unread,
    /// Set with Own branch only.
    start: Option<start::Start>,
    files: BTreeSet<project::AttachmentId>,
    available: BTreeSet<project::AttachmentId>,
    scope: scope::Scope,
    pub export: Option<export::Export>,
    job: Option<jobs::Job>,
    /// The job before it, which is over.
    finished: Option<jobs::Job>,
    reserved: BTreeSet<Uuid>,
    batches: BTreeSet<LogKey>,
    // Replaying the latest response is sufficient. Earlier identical writes
    // necessarily carry an expired revision, so cannot be applied twice.
    last: Option<scope::Receipt>,
    /// Its changes to the project, the last one at the end.
    pub writes: Vec<LogKey>,
}

impl Grant {
    /// `target` as it is in `host`, with the `models` its calls begin with there.
    fn new(
        id: Uuid,
        target: Target,
        role: Role,
        author: UserId,
        models: impl FnOnce(&Arc<ProjectView>) -> Models,
        (host, cache, reg): (&Project, &Arc<ModelCache>, &ModuleRegistry),
    ) -> Result<Self, Error> {
        let (applied, files) = scope::branch_files(host, reg, target.branch)?;
        let mut unread = unread::Unread::default();
        let view = host
            .create_view_at(reg, target.branch, u64::MAX)
            .map_err(|_| Error::Failed)?;
        let view = Arc::new(view);
        unread.refresh(&view, author);
        Ok(Self {
            start: None,
            unread,
            available: scope::available(host, &files),
            files,
            scope: scope::Scope::default(),
            job: None,
            finished: None,
            export: None,
            reserved: BTreeSet::new(),
            batches: BTreeSet::new(),
            id,
            applied,
            halts: cache.shared_halts(),
            models: models(&view),
            target,
            role,
            author,
            checked: host.log_len(),
            observed: host.log_len(),
            version: host.log_len(),
            read: None,
            expired: None,
            last: None,
            writes: Vec::new(),
        })
    }

    /// Refuses an edit of a grant that only looks.
    fn check_role(&self, tool: &Tool) -> Result<(), Error> {
        let writes = tool.writes() || matches!(tool, Tool::StageChunk { preview: false, .. });
        if self.role == Role::View && writes {
            return Err(Error::ReadOnly);
        }
        Ok(())
    }

    /// Whether the branch is still there. Reads expire with what they showed.
    fn refresh(
        &mut self,
        host: &Project,
        cache: &Arc<ModelCache>,
        reg: &ModuleRegistry,
        shared: &Shared,
    ) -> Result<bool, Error> {
        // A crash and Build Again change what the project can build without
        // appending to the log, even between a preview and its edit.
        let halts = cache.shared_halts();
        if self.halts != halts {
            self.halts = halts;
            // The models built so far may leave out other steps.
            self.models = Models::new(cache, None);
            self.expire(expiry::Cause::Build);
        }
        let available = scope::available(host, &self.files);
        if self.available != available {
            self.available = available;
            self.expire(expiry::Cause::File);
        }
        if !host.changes_since(self.checked) {
            self.checked = host.log_len();
            return Ok(true);
        }
        let mut listed = shared.branches(host, reg).iter();
        let Some(listed) = listed.find(|b| b.id == self.target.branch) else {
            return Ok(false);
        };
        let applied = host.applied_changes(reg, self.target.branch);
        if applied != self.applied
            || listed.name != self.target.branch_name
            || scope::history_changed(host, self.checked, self.target.branch)
        {
            self.expire(expiry::Cause::Edit {
                since: self.checked,
            });
            let view = host
                .create_view_at(reg, self.target.branch, u64::MAX)
                .map_err(|_| Error::Failed)?;
            self.files = scope::files(host, &view, &applied);
            self.unread.refresh(&view, self.author);
            self.available = scope::available(host, &self.files);
            // Ideas still begin with the design as it was shared, whatever happened to it since.
            if self.role != Role::Own {
                self.models.shelf.retain(&view);
            }
            self.applied = applied;
            self.target.branch_name.clone_from(&listed.name);
        }
        if let Some(start) = &mut self.start {
            start.refresh(host, reg, self.checked, shared);
        }
        self.checked = host.log_len();
        Ok(true)
    }

    /// Whether it changed the project.
    pub const fn wrote(&self) -> bool {
        !self.writes.is_empty()
    }

    /// This runs on every window update. No disk or socket I/O, and only
    /// check for branch deletion if new entries reached this project.
    pub fn still_open(
        &mut self,
        host: &Project,
        cache: &Arc<ModelCache>,
        view: &project::ProjectView,
        reg: &ModuleRegistry,
    ) -> bool {
        if host.log_len() < self.observed || !self.target.matches(host, cache) {
            return false;
        }
        let since = std::mem::replace(&mut self.observed, host.log_len());
        if !host.changes_since(since) {
            return true;
        }
        let list = host.branch_list_in(view).unwrap_or_default();
        let branch = self.target.branch;
        // An edit concurrent with deletion keeps a branch on the list.
        // Consult the history only for branches with a deletion marker.
        if list.deleted.contains(&branch) {
            self.target.branch_name(host, reg).is_ok()
        } else {
            list.name(branch).is_some()
        }
    }
}

type Generation = (Uuid, Vec<(BranchId, usize)>);

pub struct Connection {
    pub id: Uuid,
    pub label: String,
    pub client: Option<String>,
    // The helper connects as soon as the assistant app starts, long before
    // anybody asked for anything. The first call is what a person answers.
    called: bool,
    grant: Option<Approval>,
    // The branches the one outstanding call shows.
    answering: Vec<BranchId>,
    // Captured at serialization. An approval or another writer can invalidate
    // this before the next poll even if that poll observes no new changes.
    reply: Option<Generation>,
    // One more reference per worker it started, held like `Authority::slots`.
    running: Arc<()>,
}

impl Connection {
    /// Whether it waits for a person to give it access.
    pub const fn asks(&self) -> bool {
        self.called && self.grant.is_none()
    }
}

#[derive(Default)]
pub struct Authority {
    // Keep the cards in arrival order so an incoming connection cannot
    // displace the approval or Stop button under the pointer.
    connections: Vec<Connection>,
    pub workers: Vec<(Uuid, Worker)>,
    pub background: Vec<(Uuid, Uuid, Worker)>,
    // One strong reference per dispatched job. Only this window issues
    // them. Jobs retain their place across Stop and disable until they exit.
    slots: Arc<()>,
    // When a channel last sent a call or was sent its answer.
    called: Option<Instant>,
}

/// The id a call commits a whole batch under.
fn batch_id(call: &Call) -> Option<Uuid> {
    call.edit()
        .filter(|_| matches!(call.tool(), Tool::Batch { .. } | Tool::FinalizeBatch { .. }))
        .map(|(_, id)| id)
}

impl Authority {
    /// Whether another call is likely to come soon.
    pub fn called_lately(&self) -> bool {
        self.called
            .is_some_and(|called| called.elapsed() < Duration::from_secs(2))
    }

    pub fn note_call(&mut self) {
        self.called = Some(Instant::now());
    }

    pub fn connections(&self) -> impl Iterator<Item = &Connection> {
        self.connections.iter()
    }

    pub fn connect(&mut self, channel: Uuid, label: String) {
        if self.connection(channel).is_some() {
            return;
        }
        self.connections.push(Connection {
            id: channel,
            label,
            client: None,
            called: false,
            grant: None,
            answering: Vec::new(),
            reply: None,
            running: Arc::default(),
        });
    }

    fn connection(&self, channel: Uuid) -> Option<&Connection> {
        self.connections.iter().find(|c| c.id == channel)
    }

    fn connection_mut(&mut self, channel: Uuid) -> Option<&mut Connection> {
        self.connections.iter_mut().find(|c| c.id == channel)
    }

    /// Drops the branches refused by `keep`, and a connection with its last one.
    pub fn retain(&mut self, mut keep: impl FnMut(Uuid, Option<&mut Grant>) -> bool) {
        self.connections.retain_mut(|c| {
            let Some(approval) = &mut c.grant else {
                return keep(c.id, None);
            };
            approval.branches.retain_mut(|g| keep(c.id, Some(g)));
            !approval.branches.is_empty()
        });
    }

    pub fn report(&mut self, channel: Uuid, client: Option<String>) {
        if let Some(connection) = self.connection_mut(channel) {
            connection.answering.clear();
            // The name of the first call stays, also when it had none. A person may
            // be reading the request, and it must not turn into another one.
            if !std::mem::replace(&mut connection.called, true) {
                connection.client = client;
            }
        }
    }

    pub fn stop(&mut self, channel: Uuid) {
        self.connections.retain(|c| c.id != channel);
    }

    pub fn clear(&mut self) {
        self.connections.clear();
        // Drop the reply channels, which stops their builds. Counted kernel
        // jobs keep their slots until they end, but cannot deliver old
        // results after re-enabling the listener.
        self.workers.clear();
        self.background.clear();
    }

    /// The grant of the current branch, or of another one after that was deleted.
    pub fn get(&self, channel: Uuid) -> Option<&Grant> {
        Some(self.approval(channel)?.front())
    }

    pub fn approval(&self, channel: Uuid) -> Option<&Approval> {
        self.connection(channel)?.grant.as_ref()
    }

    pub fn respond(
        &mut self,
        listener: &mut desktop_mcp::transport::Listener,
        channel: Uuid,
        reply: Value,
    ) {
        let generation = self.generation(channel);
        self.note_call();
        if let Some(connection) = self.connection_mut(channel) {
            connection.reply = generation;
            listener.respond(channel, reply);
        }
    }

    /// The listener can flush more bytes on every poll. Compare with the
    /// generation saved when the reply began, even if a different check
    /// already observed the intervening edit.
    pub fn guard_replies(
        &mut self,
        listener: &mut desktop_mcp::transport::Listener,
        mut check: impl FnMut(&mut Self, Uuid) -> Result<(), Error>,
    ) {
        for channel in listener.channels() {
            let id = channel.id;
            if !listener.sending(id) {
                continue;
            }
            if (self.get(id).is_some() && check(self, id).is_err())
                || self
                    .connection(id)
                    .is_none_or(|c| c.reply != self.generation(id))
            {
                listener.stop(id);
                self.stop(id);
            }
        }
    }

    // An edit on a branch the reply is not about leaves it alone.
    fn generation(&self, channel: Uuid) -> Option<Generation> {
        let connection = self.connection(channel)?;
        let approval = connection.grant.as_ref()?;
        let shown = approval.branches.iter();
        let shown = shown.filter(|g| connection.answering.contains(&g.target.branch));
        let on = shown.map(|g| (g.target.branch, g.version)).collect();
        Some((approval.id(), on))
    }

    pub fn status(&self, channel: Uuid) -> Result<Value, Error> {
        let connection = self.connection(channel).ok_or(Error::Denied)?;
        let Some(approval) = &connection.grant else {
            return Ok(json!({"label":connection.label, "approved":false}));
        };
        let grant = approval.front();
        let target = &grant.target;
        let current = approval.current().map(|g| &g.target);
        let mut status = json!({
            "label":connection.label, "approved":true, "grant":grant.id, "role":grant.role,
            "project":target.project, "project_name":text(&target.name),
            "branch":current.map(|t| t.branch), "branch_name":current.map(|t| text(&t.branch_name)),
        });
        approval.tell_unread(&mut status);
        Ok(status)
    }

    pub fn approve(
        &mut self,
        channel: Uuid,
        target: &Target,
        role: Role,
        open: Open<'_>,
        live: impl Fn() -> bool,
    ) -> Result<(), Error> {
        if role == Role::Main {
            return Err(Error::Denied);
        }
        self.issue(channel, target.clone(), role, open, live)
    }

    pub fn confirm_main(
        &mut self,
        channel: Uuid,
        target: &Target,
        open: Open<'_>,
        live: impl Fn() -> bool,
    ) -> Result<(), Error> {
        let mut main = target.clone();
        main.branch = BranchId::main();
        main.branch_name.clone_from(&target.main_name);
        self.issue(channel, main, Role::Main, open, live)
    }

    fn issue(
        &mut self,
        channel: Uuid,
        mut target: Target,
        role: Role,
        open: Open<'_>,
        live: impl Fn() -> bool,
    ) -> Result<(), Error> {
        let connection = self.connection_mut(channel).ok_or(Error::Denied)?;
        let Open {
            project: host,
            cache,
            reg,
        } = open;
        if !live() || connection.grant.is_some() || !target.matches(host, cache) {
            return Err(Error::Denied);
        }
        if target.branch_name != target.branch_name(host, reg)? {
            return Err(Error::Denied);
        }
        let author = UserId::new();
        let from = target.branch;
        let shared = (from, host.heads());
        let id = Uuid::new_v4();
        // The one look at what the window built, on the branch the person approves.
        let mut taken = None;
        let models = |view: &Arc<ProjectView>| {
            let begun = if role == Role::View {
                cache.begun_of(view, from)
            } else {
                cache.begun_for_edits(Arc::clone(view), from)
            };
            Models::new(cache, Some(taken.insert(begun)))
        };
        let grant = if role == Role::Own {
            let start = start::Start::new(from, BranchId::new());
            let mut replica = replica(host, author, &connection.label, target.branch);
            target.branch = start.own();
            let base = author_name(&connection.label);
            let mut name = base.clone();
            let mut number = 2;
            let branches = host.branches(reg).map_err(|_| Error::Failed)?;
            while branches.iter().any(|b| b.name.eq_ignore_ascii_case(&name)) {
                name = format!("{base} {number}");
                number += 1;
            }
            replica
                .create_branch(target.branch, &name, reg)
                .map_err(|_| Error::Failed)?;
            target.branch_name = name;
            // Everything that can fail does so before the project gets the branch.
            let entries = &replica.log()[host.log_len()..];
            changes::receive_checked(host, entries, reg, live, |trial| {
                let mut grant = Grant::new(id, target, role, author, models, (trial, cache, reg))?;
                grant.start = Some(start);
                Ok(grant)
            })?
        } else {
            Grant::new(id, target, role, author, models, (host, cache, reg))?
        };
        connection.grant = Some(Approval::new(grant, shared, taken));
        Ok(())
    }

    /// Check the live target before disclosure as well as before dispatch
    /// and commit. Once lost, a grant does not come back with its branch.
    pub fn check(
        &mut self,
        channel: Uuid,
        host: &Project,
        cache: &Arc<ModelCache>,
        reg: &ModuleRegistry,
    ) -> Result<(), Error> {
        self.check_on(channel, |_| true, host, cache, reg)
    }

    // A call checks the branches it uses. The others are checked with theirs.
    fn check_on(
        &mut self,
        channel: Uuid,
        used: impl Fn(BranchId) -> bool,
        host: &Project,
        cache: &Arc<ModelCache>,
        reg: &ModuleRegistry,
    ) -> Result<(), Error> {
        let connection = self.connection_mut(channel).ok_or(Error::Denied)?;
        let approval = connection.grant.as_mut().ok_or(Error::Denied)?;
        let mut result = Ok(());
        let shared = Shared::default();
        approval.branches.retain_mut(|grant| {
            if host.log_len() < grant.checked || !grant.target.matches(host, cache) {
                return false;
            }
            if !used(grant.target.branch) {
                return true;
            }
            let there = grant.refresh(host, cache, reg, &shared);
            there.unwrap_or_else(|error| {
                result = Err(error);
                true
            })
        });
        if approval.branches.is_empty() {
            connection.grant = None;
            return Err(Error::Denied);
        }
        result
    }

    pub fn begin(
        &mut self,
        channel: Uuid,
        host: &Project,
        cache: &Arc<ModelCache>,
        reg: &ModuleRegistry,
        call: Call,
    ) -> Result<Dispatch, Error> {
        let approval = self.approval(channel).ok_or(Error::Denied)?;
        let branch = approval.branch_of(&call)?;
        let call = call.on(branch.uuid());
        let mut dispatch = self.begin_on(channel, branch, host, cache, reg, call)?;
        if let (Dispatch::Retry(reply), Some(approval)) = (&mut dispatch, self.approval(channel)) {
            approval.name(branch, reply);
        }
        Ok(dispatch)
    }

    fn begin_on(
        &mut self,
        channel: Uuid,
        branch: BranchId,
        host: &Project,
        cache: &Arc<ModelCache>,
        reg: &ModuleRegistry,
        call: Call,
    ) -> Result<Dispatch, Error> {
        let with = match call.tool() {
            Tool::CompareBranches { with } => with.map(BranchId::from_uuid),
            _ => None,
        };
        let used = |b| b == branch || Some(b) == with;
        self.check_on(channel, used, host, cache, reg)?;
        let connection = self
            .connections
            .iter_mut()
            .find(|c| c.id == channel)
            .ok_or(Error::Denied)?;
        connection.answering = std::iter::once(branch).chain(with).collect();
        let approval = connection
            .grant
            .as_mut()
            .filter(|a| a.id() == call.grant())
            .ok_or(Error::Denied)?;
        if matches!(call.tool(), Tool::SwitchBranch) {
            return approval.switch(branch).map(Dispatch::Retry);
        }
        let other = approval.other(&call)?;
        let listed = matches!(call.tool(), Tool::Branches { .. }).then(|| approval.listed());
        // The person decides on one file at a time.
        let waiting = |g: &Grant| g.target.branch != branch && g.export.is_some();
        if matches!(call.tool(), Tool::RequestExport { .. })
            && approval.branches.iter().any(waiting)
        {
            return Err(Error::ExportWaiting);
        }
        let grant = approval.on(branch)?;
        if let Some((revision, request)) = call.edit() {
            grant.check_role(call.tool())?;
            if let Some(last) = grant
                .last
                .as_ref()
                .filter(|last| last.call.edit().is_some_and(|(_, id)| id == request))
            {
                return last.retry(&call, grant, host, reg).map(Dispatch::Retry);
            }
            if grant.read != Some(revision) {
                return Err(Error::Stale);
            }
        }
        if let Some(value) = grant.export_request(call.tool(), host, reg)? {
            return Ok(Dispatch::Retry(value));
        }
        if let Some(value) = approval.control(branch, &call)? {
            return Ok(Dispatch::Retry(value));
        }
        let grant = approval.on(branch)?;
        // A cancelled worker counts until it ends, since it still takes a core.
        if Arc::strong_count(&self.slots) > MAX_WORKERS
            || Arc::strong_count(&connection.running) > MAX_OF_ONE
        {
            return Err(Error::Busy);
        }
        let (token, geometry) = grant.scope.page(call.tool())?;
        let batch_id = batch_id(&call);
        if batch_id.is_some_and(|id| revert::committed_on(host, branch, id)) {
            return Err(Error::Reused);
        }
        let (mut tool, keys) = grant.prepare(&call)?;
        scope::hide_images(host, reg, branch, &mut tool)?;
        let author = batch_id.map_or(grant.author, |request| {
            if typed::operations(&tool).is_some() {
                revert::typed_author(host.uuid(), branch, request)
            } else {
                revert::author(host.uuid(), branch, request)
            }
        });
        let mut project = host.fork_with_files(author, &grant.available);
        project.set_user(author, Some(author_name(&connection.label)));
        project.switch_branch(branch);
        // Even a Main grant is limited to one branch. Previews may make
        // changes on this disposable copy. Only a write can return entries.
        project.set_access(Access::OwnBranch(branch));
        // The materials of that branch go with it, never beyond what the person may write.
        if grant.role != Role::View && host.access() == Access::Edit {
            project.allow_material_library();
        }
        Ok(Dispatch::Run(Box::new(Work {
            planner: planner((grant.id, branch), grant.read, &tool),
            _slot: Arc::clone(&self.slots),
            _of_one: Arc::clone(&connection.running),
            export: grant.start_export(&tool)?,
            batches: matches!(tool, Tool::History { .. }).then(|| grant.batches.clone()),
            other,
            listed,
            channel,
            sent: grant.sent(&call),
            call,
            tool,
            geometry,
            keys,
            token,
            version: grant.version,
            halts: grant.halts.clone(),
            signature: (grant.author, author_name(&connection.label)),
            shelf: Arc::clone(&grant.models.shelf),
            project,
        })))
    }

    pub fn finish(
        &mut self,
        channel: Uuid,
        host: &mut Project,
        cache: &Arc<ModelCache>,
        reg: &ModuleRegistry,
        mut done: Completion,
        live: impl Fn() -> bool,
    ) -> Result<Value, Error> {
        if channel != done.channel || !live() {
            return Err(Error::Denied);
        }
        // The branch the call started on, wherever the assistant works by now.
        let branch = done.call.branch().map(BranchId::from_uuid);
        let branch = branch.ok_or(Error::Denied)?;
        let used = |b| b == branch || matches!(&done.other, Some(Other::Branch(o, _)) if *o == b);
        self.check_on(channel, used, host, cache, reg)?;
        let approval = self
            .connection_mut(channel)
            .and_then(|c| c.grant.as_mut())
            .filter(|a| a.id() == done.call.grant())
            .ok_or(Error::Denied)?;
        if !approval.holds(done.other.as_ref()) {
            return Err(Error::Stale);
        }
        let grant = approval.on(branch)?;
        if grant.version != done.version || grant.halts != done.halts {
            return Err(Error::Stale);
        }
        if let Tool::ExportFile { handle } = done.call.tool() {
            let file = done.file.ok_or(Error::Failed)?;
            let mut reply = grant.deliver_export(*handle, file, live)?;
            approval.name(branch, &mut reply);
            return Ok(reply);
        }
        let job = done.job;
        if job.is_some_and(|id| !grant.running(id)) {
            return Err(Error::Cancelled);
        }
        let (result, entries) = std::mem::replace(&mut done.result, Err(Error::Failed))?;
        if done
            .call
            .edit()
            .is_some_and(|(read, _)| grant.read != Some(read))
        {
            return Err(Error::Stale);
        }
        if !done.call.tool().writes() {
            scope::still_shown(host, reg, branch, &done.tool)?;
            let mut response = grant.answer(done, &result, live)?;
            approval.after_read(branch, &mut response);
            return Ok(response);
        }
        if let Some((read, _)) = done.call.edit() {
            if grant.role == Role::View || grant.read != Some(read) {
                return Err(Error::Stale);
            }
            let revision = Uuid::new_v4();
            let mut response = json!({"grant":grant.id,"branch":grant.target.branch.uuid(),
                "branch_name":text(&grant.target.branch_name),"revision":revision,"result":result});
            if matches!(
                done.call.tool(),
                Tool::Batch { .. } | Tool::FinalizeBatch { .. }
            ) {
                response["request_id"] = json!(done.call.edit().map(|e| e.1));
            }
            grant.tell_unread(&mut response);
            preflight(&response)?;
            // Check the resulting branch on the delivery replica before the
            // live write. A batch can remove file references, never grant new ones.
            let before = host.log_len();
            let (applied, files) = changes::receive_checked(
                host,
                &entries,
                reg,
                || live() && job.is_none_or(|id| grant.running(id)),
                |trial| {
                    let (applied, files) = scope::branch_files(trial, reg, grant.target.branch)?;
                    if !files.is_subset(&grant.files) {
                        return Err(Error::Denied);
                    }
                    Ok((applied, files))
                },
            )?;
            if matches!(
                done.call.tool(),
                Tool::Batch { .. } | Tool::FinalizeBatch { .. }
            ) {
                grant.batches.insert(entries[1].key());
            }
            let active = job.and_then(|_| grant.job.take());
            grant.expire(expiry::Cause::Own);
            // The project is borrowed since the check above, and equal logs
            // apply equally. The next check compares what applies again.
            let exact = host.log_len() == before + entries.len() && host.waiting().next().is_none();
            grant.hand_out(revision, exact, &mut response);
            grant.applied = applied;
            grant.files = files;
            grant.available = scope::available(host, &grant.files);
            grant.checked = host.log_len();
            grant.job = active;
            grant.writes.push(entries[1].key());
            grant.last = Some(scope::Receipt {
                call: done.call,
                value: response.clone(),
                key: entries[1].key(),
                files: grant.available.clone(),
            });
            Ok(response)
        } else {
            Err(Error::Invalid)
        }
    }

    /// Drop the workers of jobs that were cancelled or ran out of time, and of
    /// channels that are not `live`, which stops their builds.
    pub fn drop_abandoned(&mut self, live: impl Fn(Uuid) -> bool) {
        let background = std::mem::take(&mut self.background);
        self.background = background
            .into_iter()
            .filter(|(channel, job, _)| {
                live(*channel) && self.approval(*channel).is_some_and(|a| a.running(*job))
            })
            .collect();
    }

    /// The job that takes the place of the call `worker` runs since long before `now`, with the
    /// reply that names it. A client gives up on a call without a reply after a minute or two, and
    /// nobody has to know beforehand that an edit is slow.
    pub fn overdue(
        &mut self,
        channel: Uuid,
        worker: &Worker,
        now: Instant,
    ) -> Option<(Uuid, Value)> {
        if now.saturating_duration_since(worker.started) < ANSWER_WITHIN {
            return None;
        }
        let approval = self.connection_mut(channel)?.grant.as_mut()?;
        if approval.id() != worker.call.grant() {
            return None;
        }
        let branch = BranchId::from_uuid(worker.call.branch()?);
        let grant = approval.on(branch).ok()?;
        let job = grant.keep_as_job(&worker.call, now)?;
        let next = untranslated(
            "This takes longer. Call job_status with this job until it is complete, then job_result.",
        );
        let mut reply =
            json!({"grant":grant.id,"result":{"job":job,"state":"running","next":next}});
        approval.name(branch, &mut reply);
        Some((job, reply))
    }

    pub fn complete(&mut self, channel: Uuid, id: Uuid, result: Result<Value, Error>) {
        let approval = self.connection_mut(channel).and_then(|c| c.grant.as_mut());
        // Only the branch that started the job knows its ID.
        let mut branches = approval.into_iter().flat_map(|a| &mut a.branches);
        if let Some(grant) = branches.find(|grant| grant.running(id)) {
            grant.complete(id, result);
        }
    }
}

impl Grant {
    /// The reply to a read. The branch is given what the reply names only
    /// once the reply is known to fit.
    fn answer(
        &mut self,
        done: Completion,
        result: &Value,
        live: impl Fn() -> bool,
    ) -> Result<Value, Error> {
        let revision = self.read.get_or_insert_with(Uuid::new_v4);
        let mut response = json!({"grant":self.id,"branch":self.target.branch.uuid(),
            "revision":revision,"result":result});
        if let Some(token) = done.token {
            response["snapshot"] = json!(token);
        }
        preflight(&response)?;
        if !live() {
            return Err(Error::Denied);
        }
        if done.token.is_some() {
            self.scope
                .publish(done.picks, done.call.tool(), &mut response["result"])?;
        }
        self.note_read(done.call.tool(), &response["result"]);
        Ok(response)
    }
}

fn preflight(value: &Value) -> Result<(), Error> {
    desktop_mcp::transport::fits_reply(&json!({"result":value}))
        .then_some(())
        .ok_or_else(desktop_mcp::transport::reply_too_large)
}

/// Refuses `tool` before its work when one of its replies answers no open thread.
fn check_replies(project: &Project, tool: &Tool) -> Result<(), Error> {
    if tool.replies().is_empty() {
        return Ok(());
    }
    let view = project.create_view(&modules::registry());
    replies::check(&view.map_err(|_| Error::Failed)?, tool.replies())
}

/// Who plans `tool` for `grant` on `branch` in the state `read` names: the same for a preview and the edit
/// after it, and never the same for two writes, since a write ends its revision. Items an edit
/// makes are named after them, so nothing a grant may not read goes into their names.
fn planner((grant, branch): (Uuid, BranchId), read: Option<Uuid>, tool: &Tool) -> UserId {
    let (Some(read), Tool::Batch { operations, .. }) = (read, tool) else {
        return UserId::new();
    };
    let plan = format!("{} {read} {operations:?}", branch.uuid());
    UserId::from_uuid(Uuid::new_v5(&grant, plan.as_bytes()))
}

fn author_name(label: &str) -> String {
    format!("{} {label}", texts::untranslated("Assistant"))
}

/// Whether `name` is one [`author_name`] gives. A person of that name counts as an assistant.
fn is_assistant(name: &str) -> bool {
    name.starts_with(&author_name(""))
}

fn replica(host: &Project, author: UserId, label: &str, branch: BranchId) -> Project {
    let mut project = host.fork_going_on(author);
    project.set_user(author, Some(author_name(label)));
    project.switch_branch(branch);
    project
}

pub enum Dispatch {
    Retry(Value),
    Run(Box<Work>),
}

pub struct Work {
    _slot: Arc<()>,
    _of_one: Arc<()>,
    export: Option<export::Stage>,
    batches: Option<BTreeSet<LogKey>>,
    other: Option<Other>,
    listed: Option<Listed>,
    tool: Tool,
    /// The operations of `tool` in the words of the client.
    sent: Vec<Value>,
    geometry: Option<scope::Geometry>,
    keys: BTreeMap<Uuid, GeometryKey>,
    token: Option<Uuid>,
    channel: Uuid,
    call: Call,
    version: usize,
    halts: HashMap<PartStep, Halt>,
    /// Who the assistant writes comments as. A batch has an author of its own.
    signature: (UserId, String),
    planner: UserId,
    shelf: Arc<Shelf>,
    project: Project,
}

/// Where the answer of a call arrives. Dropped, nobody takes it anymore, so
/// the builds for it stop.
pub struct Worker {
    done: Receiver<Completion>,
    cache: Arc<ModelCache>,
    call: Call,
    started: Instant,
}

impl std::ops::Deref for Worker {
    type Target = Receiver<Completion>;

    fn deref(&self) -> &Self::Target {
        &self.done
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cache.stop_builds();
    }
}

pub struct Completion {
    job: Option<Uuid>,
    file: Option<Result<Arc<export::Staged>, Error>>,
    token: Option<Uuid>,
    picks: Vec<(Selection, scope::Evidence)>,
    channel: Uuid,
    call: Call,
    /// What ran, with what `begin` added to the call.
    tool: Tool,
    version: usize,
    halts: HashMap<PartStep, Halt>,
    other: Option<Other>,
    result: Result<(Value, Vec<LogEntry>), Error>,
}

impl Grant {
    fn note_read(&mut self, tool: &Tool, result: &Value) {
        if let Tool::Inspect {
            section: Section::Comments,
            ..
        } = tool
        {
            self.unread.saw(result);
        }
    }

    fn tell_unread(&self, answer: &mut Value) {
        if let Some(unread) = self.unread.summary() {
            answer["unread_comments"] = unread;
        }
        self.tell_started(answer);
    }

    fn tell_started(&self, answer: &mut Value) {
        if let Some(count) = self.start.as_ref().and_then(start::Start::told) {
            answer["comments_on_start_branch"] = json!(count);
        }
    }
}

impl Completion {
    /// The result of a call that went on as `job`.
    #[must_use]
    pub const fn of_job(mut self, job: Uuid) -> Self {
        self.job = Some(job);
        self
    }
    /// The revision an edit built on.
    pub fn revision(&self) -> Option<Uuid> {
        self.call.edit().map(|(revision, _)| revision)
    }
    pub const fn branch(&self) -> Option<Uuid> {
        self.call.branch()
    }
}
const fn job_id(call: &Call) -> Option<Uuid> {
    if let Tool::FinalizeBatch { job, .. } = call.tool() {
        Some(*job)
    } else {
        None
    }
}

impl Work {
    pub const fn job(&self) -> Option<Uuid> {
        job_id(&self.call)
    }

    pub const fn branch(&self) -> BranchId {
        self.project.current_branch()
    }

    /// Count all tools as kernel work. This protects kernel teardown even
    /// if the listener has stopped and no longer expects a completion.
    pub fn spawn(
        self,
        cache: Arc<ModelCache>,
        new_document_length: LengthUnit,
        execute: impl FnOnce(&mut Project, &Tool, &ModelCache, LengthUnit) -> Result<Value, Error>
            + Send
            + 'static,
    ) -> Result<Worker, Error> {
        self.spawn_with_sync(
            cache,
            new_document_length,
            execute,
            cap_std::fs::File::sync_all,
        )
    }

    pub fn spawn_with_sync(
        self,
        mut cache: Arc<ModelCache>,
        new_document_length: LengthUnit,
        execute: impl FnOnce(&mut Project, &Tool, &ModelCache, LengthUnit) -> Result<Value, Error>
            + Send
            + 'static,
        sync: impl FnOnce(&cap_std::fs::File) -> std::io::Result<()> + Send + 'static,
    ) -> Result<Worker, Error> {
        let own = Arc::get_mut(&mut cache).ok_or(Error::Failed)?;
        own.inherit_halts(&self.halts);
        own.build_on(&self.shelf);
        let (send, done) = channel();
        let worker = Worker {
            done,
            cache: Arc::clone(&cache),
            call: self.call.clone(),
            started: Instant::now(),
        };
        workspace_kit::background::spawn_kernel_work(move || {
            let _ = send.send(self.run_with_cache(
                &cache,
                new_document_length,
                sync,
                |project, tool| execute(project, tool, &cache, new_document_length),
            ));
            workspace_kit::background::wake();
        });
        Ok(worker)
    }

    fn run_with_cache(
        mut self,
        cache: &ModelCache,
        new_document_length: LengthUnit,
        sync: impl FnOnce(&cap_std::fs::File) -> std::io::Result<()>,
        execute: impl FnOnce(&mut Project, &Tool) -> Result<Value, Error>,
    ) -> Completion {
        let tool = &self.tool;
        let project = &mut self.project;
        // Overridden builds an earlier call left count for as many different values as it tried.
        if let Ok(committed) = project.create_view(&modules::registry()) {
            cache.retain(&committed);
        }
        let start = project.log_len();
        let author = project.user();
        let branch = project.current_branch();
        let typed = typed::operations(tool);
        let before = (typed.is_none() && (tool.writes() || matches!(tool, Tool::Batch { .. })))
            .then(|| project.create_view(&modules::registry()));
        let (planner, keys) = (self.planner, &self.keys);
        let mut picks = Vec::new();
        let mut file = None;
        let value = if let Err(refused) = check_replies(project, tool) {
            Err(refused)
        } else if let Some(stage) = self.export {
            file = Some(stage.run(project, cache, sync));
            Ok(Value::Null)
        } else if let Some((operations, preview)) = typed {
            typed::apply(project, cache, operations, preview, planner, keys)
        } else if let (Tool::History { offset }, Some(keys)) = (tool, self.batches) {
            super::design::history(project, &modules::registry(), *offset, &keys)
        } else if let (Tool::Branches { offset }, Some(listed)) = (tool, self.listed) {
            super::design::branches(project, &modules::registry(), *offset, &listed)
        } else if let Some(other) = &self.other {
            other.read(project, &modules::registry())
        } else if let Some(query) = self.geometry {
            query.read(project, cache, tool, &mut picks)
        } else if let (
            Tool::DrawingItems {
                document, offset, ..
            },
            Some(token),
        ) = (tool, self.token)
        {
            scope::drawing_page(project, cache, *document, token, *offset, &mut picks)
        } else if let Some(token) = self.token {
            scope::page(project, &modules::registry(), tool, token, &mut picks)
        } else {
            execute(project, tool)
        };
        let result = value.and_then(|mut value| {
            let mut entries = if let Some(view) = before {
                let delta = project.log().get(start..).ok_or(Error::Failed)?;
                changes::validate(
                    delta,
                    (author, branch),
                    tool,
                    new_document_length,
                    &value,
                    &view.map_err(|_| Error::Failed)?,
                    project,
                )?;
                if tool.writes() {
                    delta.to_vec()
                } else {
                    Vec::new()
                }
            } else if typed.is_some() && tool.writes() {
                project.log()[start..].to_vec()
            } else {
                Vec::new()
            };
            if !tool.replies().is_empty() {
                value["replies"] = tool.replies().iter().map(|r| json!(r.thread)).collect();
            }
            if matches!(tool, Tool::Batch { .. }) {
                review::describe(&mut value, &self.sent, tool);
            }
            if tool.writes() {
                let replies = tool.replies();
                entries.extend(replies::write(
                    project,
                    &modules::registry(),
                    self.signature,
                    replies,
                )?);
            }
            Ok((value, entries))
        });
        Completion {
            job: job_id(&self.call),
            file,
            token: self.token,
            picks,
            channel: self.channel,
            call: self.call,
            tool: self.tool,
            version: self.version,
            halts: self.halts,
            other: self.other,
            result,
        }
    }
}
