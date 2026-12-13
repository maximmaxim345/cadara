//! What the view asks of the application, waiting until the application takes it.

/// A request from the view to the application.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::empty_enums,
    clippy::derive_partial_eq_without_eq,
    reason = "the requests follow"
)]
pub enum ViewRequest {}

/// The requests the view made since the application last took them, in the order it made them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outbox(Vec<ViewRequest>);

impl Outbox {
    /// Adds `request` after the waiting ones.
    pub fn push(&mut self, request: ViewRequest) {
        self.0.push(request);
    }

    /// Puts `request` in place of the waiting requests of its kind, so at most one of them waits.
    pub fn replace(&mut self, request: ViewRequest) {
        let kind = std::mem::discriminant(&request);
        self.0
            .retain(|waiting| std::mem::discriminant(waiting) != kind);
        self.0.push(request);
    }

    /// Drops the waiting requests `kind` matches, returning whether any waited.
    pub fn withdraw(&mut self, kind: impl Fn(&ViewRequest) -> bool) -> bool {
        let before = self.0.len();
        self.0.retain(|waiting| !kind(waiting));
        self.0.len() != before
    }

    /// Removes the waiting requests `pick` reads a value from and returns those values in order.
    pub fn take<T>(&mut self, mut pick: impl FnMut(&ViewRequest) -> Option<T>) -> Vec<T> {
        let mut taken = Vec::new();
        self.0
            .retain(|request| pick(request).map(|value| taken.push(value)).is_none());
        taken
    }

    /// The waiting requests, oldest first.
    pub fn iter(&self) -> std::slice::Iter<'_, ViewRequest> {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a Outbox {
    type Item = &'a ViewRequest;
    type IntoIter = std::slice::Iter<'a, ViewRequest>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
