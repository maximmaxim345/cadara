use modeling_module::topo::name::TopoRef;
use module::DataSection;
use project::{DataId, UserId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// The comments of one document, shared by everyone who opens the project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Annotations {
    threads: Vec<Thread>,
}

/// A comment pinned to something with the answers below it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Thread {
    pub id: Uuid,
    pub pin: Pin,
    /// The first comment and its answers, in the order of the log.
    pub comments: Vec<Comment>,
    /// The comments a Resolve settled. The thread is open again once it holds another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<BTreeSet<Uuid>>,
}

/// What one person wrote.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Comment {
    pub id: Uuid,
    pub by: UserId,
    /// When it was written, in milliseconds since 1970 by the writer's clock.
    pub at: u64,
    /// Empty once deleted.
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edited: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
}

/// What a thread is about.
#[derive(Debug, Clone, PartialEq, Hash, Serialize, Deserialize)]
pub struct Pin {
    /// The Part, Assembly or inline part it was written on.
    pub data: DataId,
    pub on: Target,
}

/// Where on its data a pin sits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Target {
    /// The whole document.
    Whole,
    /// A part or assembly placed in the assembly.
    Placement(Uuid),
    /// A face or an edge.
    Item {
        /// The placed part it is on, `None` on a part's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instance: Option<Uuid>,
        /// The face or edge in the names and the frame of its part.
        on: Box<TopoRef>,
        /// The clicked point in the same frame.
        at: [f64; 3],
        /// The faces or edges whose names had the same [`TopoName::unnumbered`] when it was
        /// pinned, its own among them. They tell when an edit gave its number to another one.
        /// Empty when no name was like its own.
        ///
        /// [`TopoName::unnumbered`]: modeling_module::topo::name::TopoName::unnumbered
        #[serde(default, skip_serializing_if = "Siblings::is_empty")]
        numbered: Siblings,
        /// The same for the wall or floor of the hole it borders on. Empty when its name counts
        /// no hole.
        #[serde(default, skip_serializing_if = "Siblings::is_empty")]
        holes: Siblings,
        /// How many copies each pattern made whose copies it is on or borders on, in the order
        /// of [`TopoName::copies`].
        ///
        /// [`TopoName::copies`]: modeling_module::topo::name::TopoName::copies
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        copies: Vec<u32>,
    },
}

/// The faces or edges with names alike when a pin was made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Siblings {
    /// The middle of each, in the order of the names.
    Middles(Vec<[f64; 3]>),
    /// How many there were, above [`Self::MOST`].
    Count(usize),
}

impl Siblings {
    /// The most whose middles a pin saves.
    pub const MOST: usize = 300;

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        matches!(self, Self::Middles(middles) if middles.is_empty())
    }

    /// The saved middles, none when only their number is saved.
    #[must_use]
    pub fn middles(&self) -> &[[f64; 3]] {
        match self {
            Self::Middles(middles) => middles,
            Self::Count(_) => &[],
        }
    }
}

impl Default for Siblings {
    fn default() -> Self {
        Self::Middles(Vec::new())
    }
}

impl FromIterator<[f64; 3]> for Siblings {
    fn from_iter<T: IntoIterator<Item = [f64; 3]>>(middles: T) -> Self {
        let middles: Vec<_> = middles.into_iter().collect();
        if middles.len() > Self::MOST {
            Self::Count(middles.len())
        } else {
            Self::Middles(middles)
        }
    }
}

impl Hash for Siblings {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Middles(middles) => {
                middles.len().hash(state);
                for middle in middles {
                    middle.map(f64::to_bits).hash(state);
                }
            }
            Self::Count(count) => count.hash(state),
        }
    }
}

impl Hash for Target {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Whole => {}
            Self::Placement(instance) => instance.hash(state),
            Self::Item {
                instance,
                on,
                at,
                numbered,
                holes,
                copies,
            } => {
                instance.hash(state);
                on.hash(state);
                at.map(f64::to_bits).hash(state);
                numbered.hash(state);
                holes.hash(state);
                copies.hash(state);
            }
        }
    }
}

impl Target {
    /// Whether every number can be written as JSON.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        match self {
            Self::Whole | Self::Placement(_) => true,
            Self::Item {
                on,
                at,
                numbered,
                holes,
                ..
            } => at
                .iter()
                .chain(&on.fingerprint.numbers())
                .chain(numbered.middles().iter().chain(holes.middles()).flatten())
                .all(|n| n.is_finite()),
        }
    }
}

/// A change of the comments of a document. Naming a thread or comment that is not there does
/// nothing.
#[derive(Debug, Clone, PartialEq, Hash, Serialize, Deserialize)]
pub enum AnnotationsChange {
    /// Starts a thread. A second one with the same id does nothing.
    AddThread {
        thread: Uuid,
        pin: Pin,
        comment: Comment,
    },
    /// Adds a comment below the others, which opens a resolved thread again.
    Answer {
        thread: Uuid,
        comment: Comment,
    },
    /// Replaces the text of a comment that is not deleted.
    EditText {
        thread: Uuid,
        comment: Uuid,
        text: String,
    },
    /// Takes the text of a comment away and keeps its place.
    DeleteComment {
        thread: Uuid,
        comment: Uuid,
    },
    /// Pins the thread to something else.
    SetPin {
        thread: Uuid,
        pin: Pin,
    },
    /// Settles the comments its writer saw, besides those already settled.
    Resolve {
        thread: Uuid,
        settles: BTreeSet<Uuid>,
    },
    Reopen {
        thread: Uuid,
    },
}

impl AnnotationsChange {
    /// The thread it adds or changes.
    #[must_use]
    pub const fn thread(&self) -> Uuid {
        match self {
            Self::AddThread { thread, .. }
            | Self::Answer { thread, .. }
            | Self::EditText { thread, .. }
            | Self::DeleteComment { thread, .. }
            | Self::SetPin { thread, .. }
            | Self::Resolve { thread, .. }
            | Self::Reopen { thread } => *thread,
        }
    }

    /// The text it writes.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::AddThread { comment, .. } | Self::Answer { comment, .. } => Some(&comment.text),
            Self::EditText { text, .. } => Some(text),
            _ => None,
        }
    }

    /// The pin it sets.
    #[must_use]
    pub const fn pin(&self) -> Option<&Pin> {
        match self {
            Self::AddThread { pin, .. } | Self::SetPin { pin, .. } => Some(pin),
            _ => None,
        }
    }

    /// Whether its text is not blank and its pin holds only finite numbers.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.text().is_none_or(|text| !text.trim().is_empty())
            && self.pin().is_none_or(|pin| pin.on.is_finite())
    }
}

impl Comment {
    /// `text` written by `by` at `at`, under a fresh id.
    #[must_use]
    pub fn new(by: UserId, at: u64, text: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            by,
            at,
            text,
            edited: false,
            deleted: false,
        }
    }
}

impl Thread {
    /// Whether a Resolve settled every comment that is not deleted.
    #[must_use]
    pub fn is_resolved(&self) -> bool {
        self.resolved.as_ref().is_some_and(|settled| {
            self.comments
                .iter()
                .all(|comment| comment.deleted || settled.contains(&comment.id))
        })
    }

    /// Whether `user` wrote a comment of it that is not deleted.
    #[must_use]
    pub fn has_words_of(&self, user: UserId) -> bool {
        self.comments
            .iter()
            .any(|comment| comment.by == user && !comment.deleted)
    }

    /// Whether some comment is not deleted, so the thread shows.
    #[must_use]
    pub fn is_shown(&self) -> bool {
        self.comments.iter().any(|comment| !comment.deleted)
    }

    /// The change that resolves the thread as it stands.
    #[must_use]
    pub fn resolve(&self) -> AnnotationsChange {
        AnnotationsChange::Resolve {
            thread: self.id,
            settles: self.comments.iter().map(|comment| comment.id).collect(),
        }
    }
}

impl Annotations {
    /// Only `thread`.
    pub(crate) fn holding(thread: Thread) -> Self {
        Self {
            threads: vec![thread],
        }
    }

    /// The threads that show with their numbers, in the order of the log. A thread that no longer
    /// shows keeps its number, so deleting one renumbers none.
    pub fn threads(&self) -> impl Iterator<Item = (usize, &Thread)> {
        (1..)
            .zip(&self.threads)
            .filter(|(_, thread)| thread.is_shown())
    }

    /// The thread `id`, also one that no longer shows.
    #[must_use]
    pub fn thread(&self, id: Uuid) -> Option<&Thread> {
        self.threads.iter().find(|thread| thread.id == id)
    }

    fn thread_mut(&mut self, id: Uuid) -> Option<&mut Thread> {
        self.threads.iter_mut().find(|thread| thread.id == id)
    }

    /// The comment `id` of `thread` while it is not deleted.
    fn written(&mut self, thread: Uuid, id: Uuid) -> Option<&mut Comment> {
        self.thread_mut(thread)?
            .comments
            .iter_mut()
            .find(|comment| comment.id == id && !comment.deleted)
    }

    /// The number of the last thread about `data`, 0 without one. One whose comments are deleted
    /// counts, one that [`Self::remap`] emptied does not.
    pub(crate) fn last_about(&self, data: DataId) -> usize {
        let about = |thread: &Thread| thread.pin.data == data && !thread.comments.is_empty();
        let last = self.threads.iter().rposition(about);
        last.map_or(0, |at| at + 1)
    }

    /// Points the pins on data `map` names at their copies. A thread about any other data, like a
    /// part moved to its own document, is about nothing in the copy, so only its number stays.
    pub(crate) fn remap(&mut self, map: &HashMap<DataId, DataId>) {
        for thread in &mut self.threads {
            match map.get(&thread.pin.data) {
                Some(copy) => thread.pin.data = *copy,
                None => thread.comments.clear(),
            }
        }
    }
}

impl DataSection for Annotations {
    type Args = AnnotationsChange;

    fn apply(&mut self, args: Self::Args) {
        if !args.is_valid() {
            return;
        }
        match args {
            AnnotationsChange::AddThread {
                thread,
                pin,
                comment,
            } => {
                if self.thread(thread).is_none() {
                    self.threads.push(Thread {
                        id: thread,
                        pin,
                        comments: vec![comment],
                        resolved: None,
                    });
                }
            }
            AnnotationsChange::Answer { thread, comment } => {
                if let Some(thread) = self.thread_mut(thread) {
                    if thread.comments.iter().all(|c| c.id != comment.id) {
                        thread.comments.push(comment);
                    }
                }
            }
            AnnotationsChange::EditText {
                thread,
                comment,
                text,
            } => {
                if let Some(comment) = self.written(thread, comment) {
                    comment.text = text;
                    comment.edited = true;
                }
            }
            AnnotationsChange::DeleteComment { thread, comment } => {
                if let Some(comment) = self.written(thread, comment) {
                    comment.text.clear();
                    comment.deleted = true;
                }
            }
            AnnotationsChange::SetPin { thread, pin } => {
                if let Some(thread) = self.thread_mut(thread) {
                    thread.pin = pin;
                }
            }
            AnnotationsChange::Resolve { thread, settles } => {
                if let Some(thread) = self.thread_mut(thread) {
                    thread.resolved.get_or_insert_default().extend(settles);
                }
            }
            AnnotationsChange::Reopen { thread } => {
                if let Some(thread) = self.thread_mut(thread) {
                    thread.resolved = None;
                }
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            AnnotationsChange::AddThread { .. } => "Comment",
            AnnotationsChange::Answer { .. } => "Answer comment",
            AnnotationsChange::EditText { .. } => "Edit comment",
            AnnotationsChange::DeleteComment { .. } => "Delete comment",
            AnnotationsChange::SetPin { .. } => "Pin comment",
            AnnotationsChange::Resolve { .. } => "Resolve comment",
            AnnotationsChange::Reopen { .. } => "Reopen comment",
        }
        .into()
    }
}

/// The user, session and shared data of the comments, which hold nothing.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoState;

impl DataSection for NoState {
    type Args = ();

    fn apply(&mut self, (): Self::Args) {}

    fn undo_history_name((): &Self::Args) -> String {
        String::new()
    }
}
