//! How many comments people wrote on the branch an own branch started from, since it did.
//!
//! The assistant has no access to that branch. It is told this number and nothing else of it, so it
//! can ask for what they say. Every limit here narrows a permission: the documents its own branch
//! holds, comments on open threads, written by people and after the start.
//!
//! Every branch of one approval has the start of the first, also one made later or from another own
//! branch. What such a branch lacks is what people wrote since the approval.

use super::{is_assistant, Shared};
use annotations::{Annotations, AnnotationsModule};
use project::{
    BranchId, BranchesModule, Change, DocumentId, LogEntry, LogPayload, ModuleRegistry, Project,
};
use std::cell::OnceCell;
use uuid::Uuid;

pub(super) struct Start {
    branch: BranchId,
    own: BranchId,
    /// When the first own branch started, by the clock of this device.
    at: u64,
    count: usize,
}

/// The comments people wrote on the shared branch since the approval. All own branches of an
/// approval share them, so one check of them looks once.
#[derive(Default)]
pub(super) struct Written(OnceCell<Vec<Place>>);

struct Place {
    document: DocumentId,
    thread: Uuid,
    comment: Uuid,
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

    /// The same start for `own`, another branch of the approval, as `host` with both counts it.
    pub fn of(&self, own: BranchId, host: &Project, reg: &ModuleRegistry) -> Self {
        let mut start = Self { own, ..*self };
        start.count = start.counted(host, reg, &Shared::default());
        start
    }

    pub const fn own(&self) -> BranchId {
        self.own
    }

    /// Counts again when an entry of `host` from position `since` on can change the number.
    pub fn refresh(&mut self, host: &Project, reg: &ModuleRegistry, since: usize, shared: &Shared) {
        if host.log()[since..].iter().any(matters) {
            self.count = self.counted(host, reg, shared);
        }
    }

    /// The comments on the shared branch that the own branch lacks in documents it holds.
    fn counted(&self, host: &Project, reg: &ModuleRegistry, shared: &Shared) -> usize {
        let written = shared
            .written
            .0
            .get_or_init(|| self.written(host, reg, shared));
        if written.is_empty() {
            return 0;
        }
        let Ok(own) = host.create_view_at(reg, self.own, u64::MAX) else {
            return 0;
        };
        let new = written.iter().filter(|place| {
            // Also a comment that was deleted on the own branch is known there.
            let here = annotations::annotations(&own, place.document);
            let known = here.and_then(|here| here.thread(place.thread));
            let known = known.is_some_and(|t| t.comments.iter().any(|c| c.id == place.comment));
            !known && own.open_document(place.document).is_some()
        });
        new.count()
    }

    /// Nothing once the shared branch is gone.
    fn written(&self, host: &Project, reg: &ModuleRegistry, shared: &Shared) -> Vec<Place> {
        let mut listed = shared.branches(host, reg).iter();
        if !listed.any(|branch| branch.id == self.branch) {
            return Vec::new();
        }
        let Ok(there) = host.create_view_at(reg, self.branch, u64::MAX) else {
            return Vec::new();
        };
        let names = host.user_names();
        let mut written = Vec::new();
        for document in there.documents() {
            let comments = annotations::annotations(&there, document.id);
            let threads = comments.into_iter().flat_map(Annotations::threads);
            for (_, thread) in threads.filter(|(_, thread)| !thread.is_resolved()) {
                let new = thread.comments.iter().filter(|comment| {
                    let by = names.get(&comment.by);
                    !comment.deleted
                        && comment.at >= self.at
                        && !by.is_some_and(|name| is_assistant(name))
                });
                written.extend(new.map(|comment| Place {
                    document: document.id,
                    thread: thread.id,
                    comment: comment.id,
                }));
            }
        }
        written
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
