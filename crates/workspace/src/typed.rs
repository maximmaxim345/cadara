//! What the user typed for a thing that another person can delete meanwhile.

use project::{Project, ProjectView};

/// Whether a project still holds the thing something was typed for.
pub type Held = Box<dyn Fn(&Project, &ProjectView) -> bool>;

/// A name, a text or the choices of a dialog that no Accept or Enter saved yet.
pub struct Typed {
    /// What the thing is called, `None` for the part, assembly or drawing itself.
    pub about: Option<String>,
    /// Empty for a dialog that holds choices alone.
    pub text: String,
    pub held: Held,
}

impl Typed {
    /// The new name `typed` for what is called `name`, `None` when that is no change.
    pub fn name(
        name: String,
        typed: &str,
        held: impl Fn(&Project, &ProjectView) -> bool + 'static,
    ) -> Option<Self> {
        let typed = typed.trim();
        (!typed.is_empty() && typed != name).then(|| Self {
            about: Some(name),
            text: typed.into(),
            held: Box::new(held),
        })
    }

    /// The same, gone also once `holds` says no.
    #[must_use]
    pub fn while_held(mut self, holds: impl Fn(&Project, &ProjectView) -> bool + 'static) -> Self {
        let held = self.held;
        self.held = Box::new(move |project, view| holds(project, view) && held(project, view));
        self
    }

    /// The text `typed` for the part, assembly or drawing itself, `None` for a blank one.
    #[must_use]
    pub fn of_document(typed: &str) -> Option<Self> {
        let typed = typed.trim_end();
        (!typed.trim().is_empty()).then(|| Self {
            about: None,
            text: typed.into(),
            held: Box::new(|_, _| true),
        })
    }
}
