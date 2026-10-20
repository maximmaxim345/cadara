//! What a workspace shows inside the shell's document page.

use iced::Element;

/// The workspace's layers of the document page, around the shell's header and title box.
pub struct Panels<'a, M> {
    /// Drawn on the viewport, under the header and the panels.
    pub annotations: Vec<Element<'a, M>>,
    /// Centered on the viewport while the data is empty.
    pub empty_state: Option<Element<'a, M>>,
    /// Under the shell's title box in the left column.
    pub side: Vec<Element<'a, M>>,
    /// Above the panels, each placed by the workspace and kept in its slot while hidden.
    pub overlays: Vec<Element<'a, M>>,
    /// Entries the title box menu shows after Rename.
    pub title_menu: Vec<icara::MenuItem<M>>,
    /// The name of the selection the suggestion bar shows left of its suggestions.
    pub selection: Option<String>,
    /// What the suggestion bar at the bottom of the viewport offers, no bar while empty.
    pub suggestions: Vec<Suggestion<M>>,
}

/// One action of the suggestion bar.
#[derive(Debug, Clone)]
pub struct Suggestion<M> {
    pub label: String,
    pub icon: icara::Icon,
    pub message: M,
}

impl<M> Suggestion<M> {
    /// The same suggestion sending `f` of its message.
    pub fn map<B>(self, f: impl Fn(M) -> B) -> Suggestion<B> {
        Suggestion {
            label: self.label,
            icon: self.icon,
            message: f(self.message),
        }
    }
}

/// The shell's history group as the workspace sees it.
#[derive(Debug, Clone)]
pub struct History<M> {
    /// Caption of the group, like "Document" or "Sketch".
    pub label: &'static str,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Why Undo is greyed out, shown on hover instead of its shortcut.
    pub undo_tip: Option<&'static str>,
    /// Why Redo is greyed out, shown on hover instead of its shortcut.
    pub redo_tip: Option<&'static str>,
    /// What the group's Export button sends, no button while `None`.
    pub export: Option<M>,
}

impl<M> History<M> {
    /// The same group sending `f` of the Export message.
    pub fn map<B>(self, f: impl Fn(M) -> B) -> History<B> {
        History {
            label: self.label,
            can_undo: self.can_undo,
            can_redo: self.can_redo,
            undo_tip: self.undo_tip,
            redo_tip: self.redo_tip,
            export: self.export.map(f),
        }
    }
}
