#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The boundary between the `CADara` shell and its workspaces.
//!
//! The shell keeps the window, the Projects page, the tabs, the header and
//! the title box. A workspace edits one kind of data inside a tab: the Part
//! workspace models a part step by step, the Assembly workspace places and
//! joins parts. It brings the toolbar groups, panels, dialogs and keys for
//! that data, and the viewport plugins that draw it.

mod context;
mod embedding;
mod facts;
mod layout;
mod panels;
mod typed;

pub use context::{Context, Read, ReadOnly, Request, ViewContext};
pub use embedding::{DrawMode, Embedding, Hosting, InPlace};
pub use facts::{Facts, NamedNumber};
pub use layout::{Card, Column, DialogPlace, Layout, CONTROLS_GAP};
pub use panels::{Controls, Dialog, History, Notice, Panels, SidePanel, Suggestion, SuggestionBar};
pub use typed::{Held, Typed};

use iced::keyboard::{Key, Modifiers};
use project::{ChangeBuilder, DataId, ProjectView};
use viewport::gesture::Pointer;
use viewport::{DynamicViewportPlugin, Viewport};

/// Error putting a kept draft back into its data.
#[derive(Debug, thiserror::Error)]
pub enum RestoreError {
    #[error("The data of the kept draft is gone.")]
    Gone,
    #[error("The kept draft could not be read: {0}.")]
    Damaged(#[from] serde_json::Error),
}

/// What a change did to the step, joint or part that names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemChange {
    Added,
    Edited,
}

/// What a change did, as the tip of Undo names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeName {
    /// What it did in words, or alone the name of the step, joint or part it did something to.
    pub name: String,
    /// What it did to the item `name` is alone, `None` where `name` says it.
    pub item: Option<ItemChange>,
}

impl From<String> for ChangeName {
    fn from(name: String) -> Self {
        Self { name, item: None }
    }
}

/// The numbers a change of the data set, each with its unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NumbersSet {
    /// Numbers of the step or joint the change is named by, like "Depth 8 to 12 mm".
    Of(String),
    /// The value of the parameter `name`, like "650 to 680 mm".
    Parameter {
        name: String,
        /// The change gave the parameter this name too.
        renamed: bool,
        values: String,
    },
}

/// A draft of somebody else in the type of the workspace that read it.
pub type ReadDraft = std::sync::Arc<dyn std::any::Any + Send + Sync>;

/// The draft somebody else in a live session has open in a data.
#[derive(Debug, Clone)]
pub struct OthersDraft {
    pub id: uuid::Uuid,
    /// What [`Workspace::read_draft`] made of it.
    pub draft: ReadDraft,
    /// The user wants no picture of it.
    pub hidden: bool,
}

/// How the shell works with the workspace of one tab, constructed by the shell with what it needs.
pub trait Workspace {
    type Message: Clone + std::fmt::Debug + Send + 'static;
    /// What the open tabs of this workspace share, owned by the shell.
    type Shared;

    fn viewport_plugins(&self, embedding: &Embedding) -> Vec<DynamicViewportPlugin>;
    /// Groups after the shell's history group: Create, Sketch, Constrain, Assemble, ...
    fn toolbar(&self, cx: &ViewContext<'_, Self::Shared>) -> Vec<icara::ToolGroup<Self::Message>>;
    /// Label of the history group and whether Undo and Redo work.
    fn history(&self, cx: &ViewContext<'_, Self::Shared>) -> History<Self::Message>;
    fn panels<'a>(&'a self, cx: &ViewContext<'a, Self::Shared>) -> Panels<'a, Self::Message>;
    fn update(
        &mut self,
        cx: &mut Context<'_, Self::Shared>,
        message: Self::Message,
    ) -> iced::Task<Self::Message>;
    /// Catches up with the data and the viewport after every message the shell handled.
    fn refresh(&mut self, cx: &mut Context<'_, Self::Shared>) -> iced::Task<Self::Message>;
    fn shortcut(
        &self,
        cx: &ViewContext<'_, Self::Shared>,
        key: &Key,
        modifiers: Modifiers,
    ) -> Option<Self::Message>;
    fn subscription(&self, cx: &ViewContext<'_, Self::Shared>)
        -> iced::Subscription<Self::Message>;
    /// Hands `read` how the view of `viewport` reads the pointer, for the scroll settings and
    /// native pinches of the shell. Calls nothing before the view drew.
    fn pointer(&self, viewport: &Viewport, read: &mut dyn FnMut(Pointer<'_>));
    /// What the shell's lessons ask about the data, read only while one shows.
    fn facts(&self, _cx: &ViewContext<'_, Self::Shared>) -> Facts {
        Facts::default()
    }
    /// What the user typed for things of the data and did not save yet, but for the numbers and
    /// texts of a draft, which stay with it. The shell reads it before it takes in what others
    /// wrote, and keeps what was typed for a thing they deleted.
    fn typed(&self, cx: &ViewContext<'_, Self::Shared>) -> Vec<Typed>;
    /// Undo or redo of the open draft, else of the data's history through
    /// [`Context::step_history`], naming what it changed for a notice.
    fn undo(&mut self, cx: &mut Context<'_, Self::Shared>, redo: bool) -> Option<String>;
    /// One level of the Esc ladder, `false` when nothing was left to back out of.
    fn escape(&mut self, cx: &mut Context<'_, Self::Shared>) -> bool;
    /// Closes an open row menu or the name field of a view in the side panels, `false` when none was open.
    fn close_menu(&mut self) -> bool;
    /// Whether a question that waits for an answer shows over the page, like the one before a delete.
    fn asks(&self) -> bool {
        false
    }
    /// The side panels went off screen, so no row of them stays under the pointer.
    fn side_panels_hidden(&mut self) {}
    /// When the notice of the workspace goes, which the shell moves while the pointer or the ring is
    /// on it, `None` when it shows none that goes by itself.
    fn notice_end(&mut self) -> Option<&mut iced::time::Instant> {
        None
    }
    /// The tab comes to the front, newly opened or from the background.
    fn enter(&mut self, cx: &mut Context<'_, Self::Shared>);
    /// The tab shows another point in History: `cx` holds a new copy of the project, whose
    /// session holds nothing yet of what the user hid.
    fn point_changed(&mut self, _cx: &mut Context<'_, Self::Shared>) {}
    /// Selects `object` of the data as its module names it in a review, such as a step or a joint,
    /// or nothing. `false` when the data shown has no such object.
    fn select_object(
        &mut self,
        _cx: &mut Context<'_, Self::Shared>,
        _object: Option<&serde_json::Value>,
    ) -> bool {
        false
    }
    /// The tab goes to the background or closes: save the view.
    fn leave(&mut self, cx: &mut Context<'_, Self::Shared>);
    /// The tab closes for good, on screen or not, or stops editing this part in place: write what
    /// an open dialog would lose and the recovery file does not keep.
    fn close(&mut self, _cx: &mut Context<'_, Self::Shared>) {}
    /// The data has an open draft the recovery file keeps, read without an open tab.
    fn has_draft(view: &ProjectView, data: DataId) -> bool;
    /// The data's open draft for the recovery file, in the text `storage::sorted_json` makes, read
    /// without an open tab.
    ///
    /// # Errors
    /// Returns the [`serde_json::Error`] of a draft that fails to serialize.
    fn kept_draft(view: &ProjectView, data: DataId) -> Result<Option<String>, serde_json::Error>;
    /// Reopens a draft [`Workspace::kept_draft`] kept, with its preview off while `held`.
    ///
    /// # Errors
    /// Returns [`RestoreError`] when `data` is gone or `draft` does not decode.
    fn restore_draft(
        view: &ProjectView,
        data: DataId,
        draft: serde_json::Value,
        held: bool,
        cb: &mut ChangeBuilder,
    ) -> Result<(), RestoreError>;
    /// Whether [`Workspace::shared_draft`] may have something, asked often.
    #[must_use]
    fn shares_draft(view: &ProjectView, data: DataId) -> bool {
        Self::has_draft(view, data)
    }
    /// The data's open draft as others in a live session draw it, `None` without one or while it
    /// shows no preview here either.
    #[must_use]
    fn shared_draft(_view: &ProjectView, _data: DataId) -> Option<serde_json::Value> {
        None
    }
    /// Reads what [`Workspace::shared_draft`] gave on the device of somebody else, or anything
    /// else they sent, `None` when it is no draft.
    #[must_use]
    fn read_draft(_draft: &serde_json::Value) -> Option<ReadDraft> {
        None
    }
    /// Draws `drafts` in the data in place of those drawn before, without saving anything. Gives
    /// what each does, like "Adding Extrude 1", leaving out those that go to something that isn't
    /// there.
    fn show_drafts(
        _view: &ProjectView,
        _data: DataId,
        _drafts: &[OthersDraft],
        _cb: &mut ChangeBuilder,
    ) -> Vec<(uuid::Uuid, String)> {
        Vec::new()
    }
    /// Whether `message`, sent by a tool, a title menu entry or a shortcut, only looks at the
    /// data, so it works while the tab shows an earlier state in History, like Measure, Section
    /// and Export.
    fn reads_only(&self, _message: &Self::Message) -> bool {
        false
    }
    /// What `changes`, the changes of one entry of the log, did to the data, as the tip of Undo
    /// names it, `None` where the workspace has no name for them. A step, joint or part goes by
    /// its name in the view of `cx`, else by that in the first of `others` holding it.
    fn change_name(
        &self,
        _cx: &ViewContext<'_, Self::Shared>,
        _others: &[&ProjectView],
        _changes: &[project::Change],
    ) -> Option<ChangeName> {
        None
    }
    /// The numbers that differ between the data in the view right `before` a change and in the one
    /// right `after` it, `None` where the change set none.
    fn numbers_set(
        &self,
        _before: &ProjectView,
        _after: &ProjectView,
        _data: DataId,
    ) -> Option<NumbersSet> {
        None
    }
    /// Runs the debug driver message `name` with `arg`, `None` when the workspace has no such message.
    fn debug_message(
        &mut self,
        _cx: &mut Context<'_, Self::Shared>,
        _name: &str,
        _arg: &str,
    ) -> Option<iced::Task<Self::Message>> {
        None
    }
    /// The lines the debug driver logs for its `dump` or `meshdump` command.
    fn debug_dump(&self, _cx: &ViewContext<'_, Self::Shared>, _command: &str) -> Vec<String> {
        Vec::new()
    }
}
