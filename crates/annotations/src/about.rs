//! Which comments a tab shows: those about its data, whichever document holds them.

use crate::{annotations, Annotations, AnnotationsModule, Thread};
use project::fixed::ANNOTATIONS_MODULE;
use project::{DataId, DocumentId, ProjectView};
use std::collections::HashMap;

/// A thread with the number it shows and the annotations data it is saved in.
#[derive(Debug, Clone, Copy)]
pub struct Listed<'v> {
    pub number: usize,
    pub saved_in: DataId,
    pub thread: &'v Thread,
}

/// The threads about `data` that show, in order.
///
/// A part moved to its own document leaves its comments in the document it came from. They keep
/// their numbers, and those of the part's own document count on from there. Undo of the move takes
/// that document away and leaves the comments written in it, which count on after all others.
#[must_use]
pub fn threads_about(view: &ProjectView, data: DataId) -> Vec<Listed<'_>> {
    let own = view.owner_of(data);
    let mut saved: Vec<_> = commented(view)
        .filter(|(_, comments)| comments.last_about(data) > 0)
        .map(|(id, comments)| (view.owner_of(id), id, comments))
        .collect();
    saved.sort_by_key(|(owner, id, _)| (owner.is_none(), *owner == own, *id));
    let mut listed = Vec::new();
    let mut before = 0;
    for (_, saved_in, comments) in saved {
        listed.extend(
            comments
                .threads()
                .filter(|(_, thread)| thread.pin.data == data)
                .map(|(number, thread)| Listed {
                    number: before + number,
                    saved_in,
                    thread,
                }),
        );
        before += comments.last_about(data);
    }
    listed
}

/// How many comments that are not resolved are about each data that has any.
#[must_use]
pub fn open_counts(view: &ProjectView) -> HashMap<DataId, usize> {
    let mut counts = HashMap::new();
    for (_, thread) in commented(view).flat_map(|(_, comments)| comments.threads()) {
        if !thread.is_resolved() {
            *counts.entry(thread.pin.data).or_default() += 1;
        }
    }
    counts
}

/// The data outside of `documents` that comments saved in them are about, each with how many.
/// They are lost with these documents.
#[must_use]
pub fn lost_with(view: &ProjectView, documents: &[DocumentId]) -> Vec<(DataId, usize)> {
    let mut lost: Vec<(DataId, usize)> = Vec::new();
    for comments in documents.iter().filter_map(|id| annotations(view, *id)) {
        for (_, thread) in comments.threads() {
            let data = thread.pin.data;
            if view
                .owner_of(data)
                .is_none_or(|owner| documents.contains(&owner))
            {
                continue;
            }
            match lost.iter_mut().find(|(known, _)| *known == data) {
                Some((_, count)) => *count += 1,
                None => lost.push((data, 1)),
            }
        }
    }
    lost
}

/// The data holding comments, also the ones no document owns.
fn commented(view: &ProjectView) -> impl Iterator<Item = (DataId, &Annotations)> {
    view.data_ids()
        .filter(|id| view.module_of(*id) == Some(ANNOTATIONS_MODULE))
        .filter_map(|id| {
            let comments = view.open_data_by_id::<AnnotationsModule>(id)?;
            Some((id, comments.persistent))
        })
}
