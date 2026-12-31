//! How many comments people wrote on the branch an own branch started from, since it did.
//!
//! The assistant has no access to that branch. It is told this number and nothing else of it, so it
//! can ask for what they say. Every limit here narrows a permission: the documents its own branch
//! holds, comments on open threads, written by people and after the start.

use super::is_assistant;
use annotations::AnnotationsModule;
use project::{BranchId, BranchesModule, Change, LogEntry, LogPayload, ModuleRegistry, Project};

pub(super) struct Start {
    branch: BranchId,
    own: BranchId,
    /// When the own branch started, by the clock of this device.
    at: u64,
    count: usize,
}

impl Start {
    /// The start of the branch `own` from `branch`, now.
    pub fn new(branch: BranchId, own: BranchId) -> Self {
        Self {
            branch,
            own,
            at: project::now_wall_clock(),
            count: 0,
        }
    }

    /// Counts again when an entry of `host` from position `since` on can change the number.
    pub fn refresh(&mut self, host: &Project, reg: &ModuleRegistry, since: usize) {
        if host.log()[since..].iter().any(matters) {
            self.count = self.counted(host, reg).unwrap_or(0);
        }
    }

    /// `None` once the branch is gone.
    fn counted(&self, host: &Project, reg: &ModuleRegistry) -> Option<usize> {
        let mut listed = host.branches(reg).ok()?.into_iter();
        listed.find(|branch| branch.id == self.branch)?;
        let view = |branch| host.create_view_at(reg, branch, u64::MAX).ok();
        let (there, own) = (view(self.branch)?, view(self.own)?);
        let names = host.user_names();
        let mut count = 0;
        for document in own.documents() {
            let Some(comments) = annotations::annotations(&there, document.id) else {
                continue;
            };
            let here = annotations::annotations(&own, document.id);
            for (_, thread) in comments.threads().filter(|(_, t)| !t.is_resolved()) {
                // Also a comment that was deleted on the own branch is known there.
                let known = here.and_then(|here| here.thread(thread.id));
                let known = |id| known.is_some_and(|t| t.comments.iter().any(|c| c.id == id));
                let new = thread.comments.iter().filter(|comment| {
                    let by = names.get(&comment.by);
                    !comment.deleted
                        && comment.at >= self.at
                        && !known(comment.id)
                        && !by.is_some_and(|name| is_assistant(name))
                });
                count += new.count();
            }
        }
        Some(count)
    }

    /// The number while there is something to ask for.
    pub fn told(&self) -> Option<usize> {
        Some(self.count).filter(|count| *count > 0)
    }
}

/// Whether `entry` can change which comments a branch shows.
fn matters(entry: &LogEntry) -> bool {
    match entry.payload() {
        LogPayload::Undo | LogPayload::Redo | LogPayload::MergeBranch { .. } => true,
        LogPayload::Changes(changes) => changes.iter().any(|change| {
            matches!(change, Change::DeleteDocument(_))
                || change.transaction::<AnnotationsModule>().is_some()
                || change.transaction::<BranchesModule>().is_some()
        }),
        _ => false,
    }
}
