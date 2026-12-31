//! Answers that stand on another branch only, so nobody who asked on this one misses them.

use crate::{
    threads_about, Annotations, AnnotationsChange, AnnotationsModule, Comment, Listed, Thread,
};
use module::DataSection;
use project::{
    BranchId, DataId, LogKey, LogPayload, ModuleRegistry, Project, ProjectView, SessionId,
};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

/// An answer to a thread that another branch holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherAnswer {
    /// The branch it was written on.
    pub branch: BranchId,
    /// The comment of the thread here it follows in the log, as it would after a merge.
    pub after: Uuid,
    /// As it reads on its branch.
    pub comment: Comment,
}

/// A change of a thread in the log and the branch it was written on.
struct Written<'p> {
    key: LogKey,
    branch: BranchId,
    change: &'p AnnotationsChange,
}

/// The answers `view` does not show to each thread about `data`, in the order of the log, for the
/// threads that have some.
///
/// `view` shows the newest state of the open branch of `project`. An answer deleted later and
/// one on a deleted branch don't count, and a merge brings the others here.
#[must_use]
pub fn answers_elsewhere(
    project: &Project,
    reg: &ModuleRegistry,
    view: &ProjectView,
    data: DataId,
) -> HashMap<Uuid, Vec<OtherAnswer>> {
    let threads = threads_about(view, data);
    if threads.is_empty() {
        return HashMap::new();
    }
    let written = written(project, &threads);
    let list = project.branch_list_in(view).unwrap_or_default();
    let open = project.current_branch();
    let holds = |on| on != open && !list.deleted.contains(&on) && list.name(on).is_some();
    let mut applied = HashMap::new();
    threads
        .iter()
        .filter_map(|listed| {
            let written = written.get(&(listed.saved_in, listed.thread.id))?;
            let mut answers = missing(listed.thread, written, holds);
            answers.retain_mut(|answer| {
                let applied = applied
                    .entry(answer.branch)
                    .or_insert_with(|| project.applied_changes(reg, answer.branch));
                read_there(listed.thread, written, applied, answer)
            });
            (!answers.is_empty()).then_some((listed.thread.id, answers))
        })
        .collect()
}

/// What the log says to each of `threads` in the order it applies, by the data it is saved in and its id. A copy of a
/// document has threads of the same ids.
fn written<'p>(
    project: &'p Project,
    threads: &[Listed<'_>],
) -> HashMap<(DataId, Uuid), Vec<Written<'p>>> {
    let mut written: HashMap<_, Vec<_>> = threads
        .iter()
        .map(|listed| ((listed.saved_in, listed.thread.id), Vec::new()))
        .collect();
    let mut branches: HashMap<SessionId, BranchId> = HashMap::new();
    for entry in project.log() {
        let key = entry.key();
        match entry.payload() {
            LogPayload::NewSession { branch, .. } => {
                branches.insert(key.session, *branch);
            }
            LogPayload::Changes(changes) => {
                let Some(branch) = branches.get(&key.session).copied() else {
                    continue;
                };
                for change in changes {
                    let Some((data, change)) = change.transaction::<AnnotationsModule>() else {
                        continue;
                    };
                    if let Some(written) = written.get_mut(&(data, change.thread())) {
                        written.push(Written {
                            key,
                            branch,
                            change,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    // The log holds them as they arrived. They apply in the order of their keys.
    for written in written.values_mut() {
        written.sort_by_key(|written| written.key);
    }
    written
}

/// The answers `thread` lacks on the branches that `holds` names.
fn missing(
    thread: &Thread,
    written: &[Written<'_>],
    holds: impl Fn(BranchId) -> bool,
) -> Vec<OtherAnswer> {
    let here = |id| thread.comments.iter().any(|comment| comment.id == id);
    let Some(mut after) = thread.comments.first().map(|comment| comment.id) else {
        return Vec::new();
    };
    let mut answers = Vec::new();
    for Written { branch, change, .. } in written {
        match change {
            AnnotationsChange::Answer { comment, .. } if here(comment.id) => after = comment.id,
            AnnotationsChange::Answer { comment, .. } if holds(*branch) => {
                answers.push(OtherAnswer {
                    branch: *branch,
                    after,
                    comment: comment.clone(),
                });
            }
            _ => {}
        }
    }
    answers
}

/// Takes `answer` as it reads on its branch, which `applied` the changes with these keys. `false`
/// when it shows no more there.
fn read_there(
    thread: &Thread,
    written: &[Written<'_>],
    applied: &BTreeSet<LogKey>,
    answer: &mut OtherAnswer,
) -> bool {
    let mut there = Annotations::holding(thread.clone());
    for Written { key, change, .. } in written {
        if applied.contains(key) {
            there.apply((*change).clone());
        }
    }
    let comment = there
        .thread(thread.id)
        .and_then(|thread| thread.comments.iter().find(|c| c.id == answer.comment.id));
    match comment {
        Some(comment) if !comment.deleted => {
            answer.comment = comment.clone();
            true
        }
        _ => false,
    }
}
