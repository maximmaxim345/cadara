//! What a tool writes, so that its dialog, a test and an outside program make the same changes.
//!
//! A tool of a module (a step dialog of a part, the Joint dialog of an assembly) reads the
//! data and its open [`Draft`](crate::draft::Draft) and returns the [`Writes`] each action
//! makes. The caller records them in one change batch, in order.

use std::collections::BTreeSet;

/// Names a new item `<label> N`, one past the highest such number in use.
/// A rename can take the largest number, so fall back to the first free positive one.
#[must_use]
pub fn numbered_name<S: AsRef<str>>(label: &str, names: impl Iterator<Item = S>) -> String {
    let numbers: BTreeSet<u32> = names
        .filter_map(|name| {
            name.as_ref()
                .strip_prefix(label)?
                .strip_prefix(' ')?
                .parse()
                .ok()
        })
        .collect();
    let next = match numbers.last() {
        None => 1,
        Some(&u32::MAX) => (1..u32::MAX)
            .find(|number| !numbers.contains(number))
            .unwrap_or(u32::MAX),
        Some(last) => last + 1,
    };
    format!("{label} {next}")
}

/// One change a tool writes: to the shared data, which the log keeps, or to the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write<P, S> {
    Persistent(P),
    Session(S),
}

/// The changes of one tool action, in the order they apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Writes<P, S>(Vec<Write<P, S>>);

impl<P, S> Default for Writes<P, S> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<P, S> Writes<P, S> {
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    pub fn persistent(&mut self, change: P) {
        self.0.push(Write::Persistent(change));
    }

    pub fn session(&mut self, change: S) {
        self.0.push(Write::Session(change));
    }

    /// Appends the writes of `later`.
    pub fn then(&mut self, later: Self) {
        self.0.extend(later.0);
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The changes to the shared data, leaving out those to the session.
    #[must_use]
    pub fn into_persistent(self) -> Vec<P> {
        let persistent = |write| match write {
            Write::Persistent(change) => Some(change),
            Write::Session(_) => None,
        };
        self.0.into_iter().filter_map(persistent).collect()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Write<P, S>> {
        self.0.iter()
    }
}

/// Changes to the shared data alone.
impl<P, S> FromIterator<P> for Writes<P, S> {
    fn from_iter<I: IntoIterator<Item = P>>(changes: I) -> Self {
        Self(changes.into_iter().map(Write::Persistent).collect())
    }
}

impl<P, S> IntoIterator for Writes<P, S> {
    type Item = Write<P, S>;
    type IntoIter = std::vec::IntoIter<Write<P, S>>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a, P, S> IntoIterator for &'a Writes<P, S> {
    type Item = &'a Write<P, S>;
    type IntoIter = std::slice::Iter<'a, Write<P, S>>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// Which edits of a dialog undo together: a run of edits in one batch, such as typing into
/// one number, is one undo step of the draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Batches<B>(Option<B>);

impl<B> Default for Batches<B> {
    fn default() -> Self {
        Self(None)
    }
}

impl<B: Copy + PartialEq> Batches<B> {
    /// Whether an edit in `batch` starts an undo step of its own, which it does unless it
    /// continues the batch of the edit before. `None` always starts one.
    pub fn starts(&mut self, batch: Option<B>) -> bool {
        let starts = batch.is_none() || batch != self.0;
        self.0 = batch;
        starts
    }

    /// Lets the next edit in `batch` continue the undo step before it.
    pub const fn join(&mut self, batch: B) {
        self.0 = Some(batch);
    }

    /// Ends the running batch, so the next edit starts an undo step.
    pub const fn end(&mut self) {
        self.0 = None;
    }

    /// The batch the edit before ran in.
    #[must_use]
    pub const fn current(&self) -> Option<B> {
        self.0
    }
}
