//! The window owns the only live projects. A worker sees a disposable
//! replica and returns a proposal, never a project path or an app handle.

use super::authority::{Authority, Completion, Dispatch, Open, Target};
use super::design;
use crate::App;
use desktop_mcp::policy::{client_name, Call, Error, Role};
use desktop_mcp::transport::Listener;
use model_cache::ModelCache;
use project::{Access, Project};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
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

    /// Keep the host's session, camera and drafts on the current branch.
    /// The ordinary autosave loop observes log growth for background tabs too.
    fn with_assistant_project<T>(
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
        auth.retain(|id, grant| {
            let open = grant.is_none_or(|grant| {
                self.open_for_assistant(&grant.target.path)
                    .is_some_and(|(host, cache, view)| {
                        grant.still_open(host, cache, view, &self.reg)
                    })
            });
            if !open {
                listener.stop(id);
            }
            open
        });
    }

    fn check_assistant(&self, auth: &mut Authority, channel: Uuid) -> Result<(), Error> {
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
        let requests = listener.poll();
        for channel in listener.channels() {
            auth.connect(channel.id, channel.label);
        }
        for (channel, worker) in std::mem::take(&mut auth.workers) {
            if !listener.is_live(channel) {
                continue;
            }
            match worker.try_recv() {
                Err(TryRecvError::Empty) => auth.workers.push((channel, worker)),
                Err(TryRecvError::Disconnected) => respond(listener, channel, Err(Error::Failed)),
                Ok(done) => {
                    let result = self.finish_assistant(auth, listener, channel, done);
                    respond(listener, channel, result);
                }
            }
        }
        for request in requests {
            let channel = request.channel.id;
            if listener.is_live(channel) {
                match self.start_assistant_call(auth, channel, request.value) {
                    Ok(None) => {}
                    Ok(Some(value)) => respond(listener, channel, Ok(value)),
                    Err(error) => respond(listener, channel, Err(error)),
                }
            }
        }
    }

    /// Return a reply immediately for status, a retry, or a refusal. A new
    /// operation completes on a later tick, after another live grant check.
    fn start_assistant_call(
        &self,
        auth: &mut Authority,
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
        let grant = auth.get(channel).ok_or(Error::Denied)?;
        let (host, cache) = self
            .local_assistant_project(&grant.target.path)
            .ok_or(Error::Denied)?;
        match auth.begin(channel, host, cache, &self.reg, call)? {
            Dispatch::Retry(reply) => Ok(Some(reply)),
            Dispatch::Run(work) => {
                // Give this replica its own cache with the window's crash
                // exclusions and build notes, never the host's drafts.
                let worker = work.spawn(self.builds.model_cache(), design::execute)?;
                auth.workers.push((channel, worker));
                Ok(None)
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
            auth.finish(channel, host, cache, reg, done, || {
                locally_owned(&path) && listener.is_live(channel)
            })
        })
    }
}

fn locally_owned(path: &Path) -> bool {
    !std::fs::exists(storage::layout::join_state_path(path)).unwrap_or(true)
}

fn respond(listener: &mut Listener, channel: Uuid, result: Result<Value, Error>) {
    let reply = match result {
        Ok(value) => json!({"result":value}),
        Err(error) => json!({"error":error.to_string()}),
    };
    listener.respond(channel, reply);
}
