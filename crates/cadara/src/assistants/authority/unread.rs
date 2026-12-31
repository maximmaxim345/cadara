//! Which open threads hold something the assistant has not read. It learns how many and in which
//! documents, and reads them with `inspect` like everything else.

use project::{ProjectView, UserId};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use uuid::Uuid;

/// The most documents an answer names.
const NAMED: usize = 32;

/// A comment as it reads now, which an edit makes another one.
type Version = (Uuid, u64);

struct Open {
    document: Uuid,
    /// What others wrote in it.
    comments: Vec<Version>,
}

#[derive(Default)]
pub(super) struct Unread {
    open: Vec<Open>,
    read: HashSet<Version>,
}

impl Unread {
    /// Takes the threads of `view` in, of which `me` wrote some.
    pub fn refresh(&mut self, view: &ProjectView, me: UserId) {
        self.open.clear();
        for document in view.documents() {
            let threads = annotations::annotations(view, document.id)
                .into_iter()
                .flat_map(annotations::Annotations::threads)
                .filter(|(_, thread)| !thread.is_resolved());
            self.open.extend(threads.map(|(_, thread)| {
                let others = thread.comments.iter().filter(|c| !c.deleted && c.by != me);
                Open {
                    document: document.id.uuid(),
                    comments: others.map(|c| (c.id, version(&c.text))).collect(),
                }
            }));
        }
    }

    /// Remembers what a page of comments showed.
    pub fn saw(&mut self, page: &Value) {
        let shown: BTreeSet<Uuid> = page["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row["comment"].as_str()?.parse().ok())
            .collect();
        let written = self.open.iter().flat_map(|thread| &thread.comments);
        self.read
            .extend(written.filter(|(id, _)| shown.contains(id)).copied());
    }

    /// Takes over what the assistant read on another of its branches. The same words are no news
    /// here, an edited comment is.
    pub fn read_like(&mut self, other: &Self) {
        // Branches share all of it, so they differ only after a new page.
        if self.read.len() != other.read.len() {
            self.read.extend(&other.read);
        }
    }

    /// How many open threads have something new and in which documents, `None` without any.
    pub fn summary(&self) -> Option<Value> {
        let new = |thread: &&Open| thread.comments.iter().any(|c| !self.read.contains(c));
        let threads: Vec<_> = self.open.iter().filter(new).collect();
        let documents: BTreeSet<_> = threads.iter().map(|thread| thread.document).collect();
        let named: Vec<_> = documents.into_iter().take(NAMED).collect();
        (!threads.is_empty()).then(|| json!({"threads":threads.len(),"documents":named}))
    }
}

fn version(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}
