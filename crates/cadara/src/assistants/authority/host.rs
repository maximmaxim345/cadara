//! The window owns the only live projects. A worker sees a disposable
//! replica and returns a proposal, never a project path or an app handle.

use super::authority::{Authority, Completion, Dispatch, Open, Target};
use super::design;
use crate::App;
use desktop_mcp::policy::{client_name, Call, Error, Role, Tool};
use desktop_mcp::transport::Listener;
use model_cache::ModelCache;
use project::{Access, Project};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;
use workspace_kit::ui::library::project_name;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    name: String,
    arguments: Value,
    client: Option<String>,
}

impl App {
    pub(crate) fn revert_assistant(&mut self, key: project::LogKey) -> Result<(), Error> {
        if self.assistants.revert.is_some() {
            return Err(Error::Busy);
        }
        let path = self.project_path().ok_or(Error::Denied)?;
        let (host, cache) = self.local_assistant_project(path).ok_or(Error::Denied)?;
        let target = Target::new(
            path.to_owned(),
            project_name(path),
            host,
            cache,
            &self.project_view,
        )
        .ok_or(Error::Denied)?;
        self.assistants.revert = Some(super::authority::revert::Revert::start(
            target,
            host,
            cache,
            self.builds.model_cache(),
            key,
        )?);
        Ok(())
    }

    pub(super) fn finish_revert(
        &mut self,
        revert: &super::authority::revert::Revert,
        result: Result<Vec<project::LogEntry>, Error>,
    ) -> Result<(), Error> {
        let path = &revert.target.path;
        let entries = result?;
        self.write_assistant_project(path, |host, cache, reg| {
            revert.finish(host, cache, reg, &entries, || locally_owned(path))
        })
    }

    /// Include projects a person has open in a document tab or the project
    /// browser. Exclude background loads, guests (even editors) and history copies.
    fn open_for_assistant(
        &self,
        path: &Path,
    ) -> Option<(&Project, &Arc<ModelCache>, &project::ProjectView)> {
        let (project, view) = self.project_of(path)?;
        if !(self.tabs.iter().any(|tab| tab.path == path)
            || self.home_view.project_path() == Some(path))
            || view.is_read_only_copy()
            || project.access() != Access::Edit
            || project.write_refusal().is_some()
            || self.sessions.guest(path).is_some()
            || self.sessions.keeping.contains_key(path)
        {
            return None;
        }
        Some((project, self.model_cache_of(path)?, view))
    }

    // A guest file may be unreadable, or another window may have added
    // one. Check it at each access boundary, never on a frame tick.
    fn local_assistant_project(&self, path: &Path) -> Option<(&Project, &Arc<ModelCache>)> {
        let (host, cache, _) = self.open_for_assistant(path)?;
        locally_owned(path).then_some((host, cache))
    }

    pub(super) fn assistant_targets(&self) -> Vec<Target> {
        self.autosaves()
            .filter_map(|save| {
                let path = save.path();
                let (project, cache, view) = self.open_for_assistant(path)?;
                Target::new(path.to_owned(), project_name(path), project, cache, view)
            })
            .collect()
    }

    pub(super) fn approve_assistant(
        &mut self,
        auth: &mut Authority,
        listener: &Listener,
        channel: Uuid,
        target: &Target,
        role: Role,
    ) -> Result<(), Error> {
        self.with_assistant_project(&target.path, |host, cache, reg| {
            auth.approve(
                channel,
                target,
                role,
                Open {
                    project: host,
                    cache,
                    reg,
                },
                || locally_owned(&target.path) && listener.is_live(channel),
            )
        })
    }

    /// The separate confirmation in the window names this target and channel.
    pub(super) fn confirm_assistant_main(
        &mut self,
        auth: &mut Authority,
        listener: &Listener,
        channel: Uuid,
        target: &Target,
    ) -> Result<(), Error> {
        self.with_assistant_project(&target.path, |host, cache, reg| {
            auth.confirm_main(
                channel,
                target,
                Open {
                    project: host,
                    cache,
                    reg,
                },
                || locally_owned(&target.path) && listener.is_live(channel),
            )
        })
    }

    /// Runs what an assistant asked for, and keeps what the user typed for something it deletes.
    pub(crate) fn with_assistant_project<T>(
        &mut self,
        path: &Path,
        apply: impl FnOnce(&mut Project, &Arc<ModelCache>, &project::ModuleRegistry) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let typed = self.typed_before(path);
        let result = self.write_assistant_project(path, apply)?;
        self.tell_lost_texts(path, typed);
        Ok(result)
    }

    /// Keep the host's session, camera and drafts on the current branch.
    /// The ordinary autosave loop observes log growth for background tabs too.
    fn write_assistant_project<T>(
        &mut self,
        path: &Path,
        apply: impl FnOnce(&mut Project, &Arc<ModelCache>, &project::ModuleRegistry) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let (_, cache) = self.local_assistant_project(path).ok_or(Error::Denied)?;
        let cache = Arc::clone(cache);
        let reg = self.reg.clone();
        let (host, view, _) = self.open_project_mut(path).ok_or(Error::Denied)?;
        let len = host.log_len();
        let result = apply(host, &cache, &reg)?;
        if host.log_len() != len {
            let before = Arc::clone(view);
            *view = Arc::new(
                host.create_view(&reg)
                    .expect("applied assistant changes use registered modules"),
            );
            self.refresh_outdated(path, &before);
            self.rescan();
        }
        Ok(result)
    }

    pub(crate) fn prune_assistants(&self, auth: &mut Authority, listener: &mut Listener) {
        let before: Vec<Uuid> = auth.connections().map(|c| c.id).collect();
        auth.retain(|_, grant| {
            grant.is_none_or(|grant| {
                let now = Instant::now();
                grant.expire_job(now);
                grant.expire_export(now);
                self.open_for_assistant(&grant.target.path)
                    .is_some_and(|(host, cache, view)| {
                        grant.still_open(host, cache, view, &self.reg)
                    })
            })
        });
        // A connection ends with its last branch.
        for channel in before {
            if !auth.connections().any(|c| c.id == channel) {
                listener.stop(channel);
            }
        }
    }

    pub(super) fn check_assistant(&self, auth: &mut Authority, channel: Uuid) -> Result<(), Error> {
        let grant = auth.get(channel).ok_or(Error::Denied)?;
        let (host, cache) = self
            .local_assistant_project(&grant.target.path)
            .ok_or(Error::Denied)?;
        auth.check(channel, host, cache, &self.reg)
    }

    pub(super) fn poll_assistants(&mut self, auth: &mut Authority, listener: &mut Listener) {
        // Prune before polling, since a socket can still have part of a
        // previous response buffered. A revoked channel must not flush it.
        self.prune_assistants(auth, listener);
        auth.retain(|id, grant| {
            let live = listener.is_live(id) && grant.is_none_or(|g| locally_owned(&g.target.path));
            if !live {
                listener.stop(id);
            }
            live
        });
        auth.guard_replies(listener, |auth, id| self.check_assistant(auth, id));
        let requests = listener.poll();
        for channel in listener.channels() {
            auth.connect(channel.id, channel.label);
        }
        for (channel, worker) in std::mem::take(&mut auth.workers) {
            if !listener.is_live(channel) {
                continue;
            }
            match worker.try_recv() {
                Err(TryRecvError::Empty) => {
                    if let Some((job, reply)) = auth.overdue(channel, &worker, Instant::now()) {
                        respond(auth, listener, channel, Ok(reply));
                        auth.background.push((channel, job, worker));
                    } else {
                        auth.workers.push((channel, worker));
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    respond(auth, listener, channel, Err(Error::Failed));
                }
                Ok(done) => {
                    let result = self.finish_assistant(auth, listener, channel, done);
                    respond(auth, listener, channel, result);
                }
            }
        }
        for request in requests {
            auth.note_call();
            let channel = request.channel.id;
            if listener.is_live(channel) {
                match self.start_assistant_call(auth, listener, channel, request.value) {
                    Ok(None) => {}
                    Ok(Some(value)) => respond(auth, listener, channel, Ok(value)),
                    Err(error) => respond(auth, listener, channel, Err(error)),
                }
            }
        }
        // A cancellation already read from the channel wins over a ready job.
        // Never change a grant's version while another reply is half sent.
        auth.drop_abandoned(|channel| listener.is_live(channel));
        for (channel, job, worker) in std::mem::take(&mut auth.background) {
            if listener.sending(channel) {
                auth.background.push((channel, job, worker));
                continue;
            }
            let result = match worker.try_recv() {
                Err(TryRecvError::Empty) => {
                    auth.background.push((channel, job, worker));
                    continue;
                }
                Err(TryRecvError::Disconnected) => Err(Error::Failed),
                Ok(done) => self.finish_assistant(auth, listener, channel, done.of_job(job)),
            };
            auth.complete(channel, job, result);
        }
    }

    /// Return a reply immediately for status, a retry, or a refusal. A new
    /// operation completes on a later tick, after another live grant check.
    fn start_assistant_call(
        &mut self,
        auth: &mut Authority,
        listener: &Listener,
        channel: Uuid,
        request: Value,
    ) -> Result<Option<Value>, Error> {
        let request: Request = serde_json::from_value(request).map_err(|_| Error::Invalid)?;
        auth.report(channel, request.client.as_deref().and_then(client_name));
        if request.name == "status" {
            if !request
                .arguments
                .as_object()
                .is_some_and(serde_json::Map::is_empty)
            {
                return Err(Error::Invalid);
            }
            if auth.get(channel).is_some() {
                self.check_assistant(auth, channel)?;
            }
            return auth.status(channel).map(Some);
        }
        let call = Call::parse(&request.name, request.arguments)?;
        let path = auth.get(channel).ok_or(Error::Denied)?.target.path.clone();
        if let Tool::CreateBranch { .. } = call.tool() {
            let created = self.with_assistant_project(&path, |project, cache, reg| {
                let open = Open {
                    project,
                    cache,
                    reg,
                };
                auth.create_branch(channel, open, &call, || {
                    locally_owned(&path) && listener.is_live(channel)
                })
            });
            return created.map(Some);
        }
        let (host, cache) = self.local_assistant_project(&path).ok_or(Error::Denied)?;
        let revision = call.edit().map(|(revision, _)| revision);
        let on = call.branch();
        let dispatch = auth
            .begin(channel, host, cache, &self.reg, call)
            .map_err(|e| auth.explain(channel, on, revision, e, host, &self.reg))?;
        match dispatch {
            Dispatch::Retry(reply) => Ok(Some(reply)),
            Dispatch::Run(work) => {
                // Give this replica its own cache with the window's crash
                // exclusions and build notes, never the host's drafts.
                let (job, branch) = (work.job(), work.branch());
                let worker = work.spawn(
                    self.builds.assistant_cache(),
                    self.new_document_length,
                    design::execute,
                )?;
                if let Some(job) = job {
                    auth.background.push((channel, job, worker));
                    let approval = auth.approval(channel).ok_or(Error::Denied)?;
                    let mut reply =
                        json!({"grant":approval.id(),"result":{"job":job,"state":"running"}});
                    approval.name(branch, &mut reply);
                    Ok(Some(reply))
                } else {
                    auth.workers.push((channel, worker));
                    Ok(None)
                }
            }
        }
    }

    fn finish_assistant(
        &mut self,
        auth: &mut Authority,
        listener: &Listener,
        channel: Uuid,
        done: Completion,
    ) -> Result<Value, Error> {
        let path = auth.get(channel).ok_or(Error::Denied)?.target.path.clone();
        self.with_assistant_project(&path, |host, cache, reg| {
            let (on, revision) = (done.branch(), done.revision());
            auth.finish(channel, host, cache, reg, done, || {
                locally_owned(&path) && listener.is_live(channel)
            })
            .map_err(|e| auth.explain(channel, on, revision, e, host, reg))
        })
    }
}

fn locally_owned(path: &Path) -> bool {
    !std::fs::exists(storage::layout::join_state_path(path)).unwrap_or(true)
}

fn respond(
    auth: &mut Authority,
    listener: &mut Listener,
    channel: Uuid,
    result: Result<Value, Error>,
) {
    let reply = match result {
        Ok(value) => json!({"result":value}),
        Err(error) => {
            let mut reply =
                json!({"error":error.to_string(),"code":error.code(),"next":error.next()});
            if let Some(limit) = error.limit() {
                let what = limit.what;
                reply["limit"] = json!({"what":what,"most":limit.most});
                if let Some(needs) = limit.needs {
                    reply["limit"]["needs"] = json!(needs);
                }
                if let Some(step) = limit.step {
                    reply["limit"]["step"] = json!(step);
                }
            }
            if let Error::Operation { index, .. } = error {
                reply["operation_index"] = json!(index);
            }
            reply
        }
    };
    auth.respond(listener, channel, reply);
}
