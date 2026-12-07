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
mod layout;
mod panels;

pub use context::{Context, Read, Request, ViewContext};
pub use embedding::{DrawMode, Embedding};
pub use layout::{Column, DialogPlace, Layout};
pub use panels::{Dialog, History, Panels, Suggestion, SuggestionBar};

use iced::keyboard::{Key, Modifiers};
use project::{ChangeBuilder, DataId, ProjectView};
use viewport::DynamicViewportPlugin;

/// Error putting a kept draft back into its data.
#[derive(Debug, thiserror::Error)]
pub enum RestoreError {
    #[error("The data of the kept draft is gone.")]
    Gone,
    #[error("The kept draft could not be read: {0}.")]
    Damaged(#[from] serde_json::Error),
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
    /// Undo or redo of the open draft, else of the data's history through
    /// [`Context::step_history`], naming what it changed for a notice.
    fn undo(&mut self, cx: &mut Context<'_, Self::Shared>, redo: bool) -> Option<String>;
    /// One level of the Esc ladder.
    fn escape(&mut self, cx: &mut Context<'_, Self::Shared>);
    /// Closes an open row menu of the side panels, `false` when none was open.
    fn close_menu(&mut self) -> bool;
    /// The tab comes to the front, newly opened or from the background.
    fn enter(&mut self, cx: &mut Context<'_, Self::Shared>);
    /// The tab goes to the background or closes: save the view.
    fn leave(&mut self, cx: &mut Context<'_, Self::Shared>);
    /// Name of the work closing the tab throws away, `None` when closing keeps everything.
    fn unfinished(&self, cx: &ViewContext<'_, Self::Shared>) -> Option<String>;
    /// Throws away the work [`Workspace::unfinished`] names.
    fn discard(&mut self, cx: &mut Context<'_, Self::Shared>);
    /// The data has an open draft the recovery file keeps, read without an open tab.
    fn has_draft(view: &ProjectView, data: DataId) -> bool;
    /// The data's open draft for the recovery file, read without an open tab.
    ///
    /// # Errors
    /// Returns the [`serde_json::Error`] of a draft that fails to serialize.
    fn kept_draft(
        view: &ProjectView,
        data: DataId,
    ) -> Result<Option<serde_json::Value>, serde_json::Error>;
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
