//! Keyboard shortcuts of the shell and how Escape backs out.

use crate::project_io::FileMessage;
use crate::tool_search::ToolSearchMessage;
use crate::workspaces::WorkspaceState;
use crate::{home, App, Message};
use iced::keyboard::{Key, Modifiers};

/// The notice of an Esc that leaves a changed draft open.
pub const KEEPS_CHANGES: &str = "Press Cancel to discard the changes";

impl App {
    /// Esc: drops a row dragged from Projects, closes the gallery, the switcher or a dialog chip's popover, a row menu in the drawer before the drawer, ends the title rename or closes the title or toolbar menu, else backs out of the workspace one level.
    pub(crate) fn escape_key(&mut self) -> iced::Task<Message> {
        // The Projects tab handles its own Esc.
        if self.active_tab != home::ActiveTab::Document {
            return iced::Task::none();
        }
        if self.home.drag.take().is_some()
            || self.gallery.take().is_some()
            || std::mem::take(&mut self.tab_strip.switcher)
            || std::mem::take(&mut self.sheet.chip_open)
        {
            return iced::Task::none();
        }
        if self.page().dims() {
            if self.tab_mut().is_some_and(|tab| tab.workspace.close_menu()) {
                return iced::Task::none();
            }
            self.panels_shown = false;
            if let Some(tab) = self.tab_mut() {
                tab.menu = None;
                tab.doc_rename = None;
            }
            return iced::Task::none();
        }
        let Some(tab) = self.tab_mut() else {
            return iced::Task::none();
        };
        if tab.doc_rename.is_some() {
            tab.doc_rename = None;
        } else if tab.menu.take().is_none() {
            self.with_workspace(WorkspaceState::escape);
        }
        iced::Task::none()
    }

    /// A key no widget captured: the open tool search's, else the workspace's shortcut first while no modal dialog like Export shows, then the shell's own.
    pub(crate) fn key(&mut self, key: &Key, modifiers: Modifiers) -> iced::Task<Message> {
        if self.tool_search.is_some() {
            return self.tool_search_key(key, modifiers);
        }
        let renaming = self.tab().is_some_and(|tab| tab.doc_rename.is_some());
        if self.active_tab == home::ActiveTab::Document && !renaming && !self.history_only() {
            let message = self
                .shown_workspace()
                .and_then(|(workspace, show)| workspace.shortcut(show, key, modifiers));
            if let Some(message) = message {
                return self.update_workspace(message);
            }
        }
        shortcut(key, modifiers).map_or_else(iced::Task::none, |message| self.handle(message))
    }
}

/// The key press no widget captured, for the workspace's and the shell's
/// shortcuts, or the event that changes the layout.
pub fn app_event(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    match event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. })
            if status == iced::event::Status::Ignored =>
        {
            Some(Message::Key(key.clone(), *modifiers))
        }
        iced::Event::Window(iced::window::Event::Rescaled(scale_factor)) => {
            Some(Message::ScaleFactor(*scale_factor))
        }
        _ => crate::layout::layout_event(event),
    }
}

#[cfg(target_arch = "wasm32")]
fn on_mac() -> bool {
    crate::web::on_mac()
}

#[cfg(not(target_arch = "wasm32"))]
const fn on_mac() -> bool {
    cfg!(target_os = "macos")
}

/// The key shortcuts hold where other systems hold Ctrl: Cmd on a Mac, also in a browser.
#[allow(
    clippy::missing_const_for_fn,
    reason = "the web build asks the browser at run time"
)]
pub fn primary_name() -> &'static str {
    if on_mac() {
        "Cmd"
    } else {
        "Ctrl"
    }
}

/// Whether the key shortcuts hold is down: Ctrl, or Cmd on a Mac, also in a browser.
pub fn primary_held(modifiers: Modifiers) -> bool {
    modifiers.command() || modifiers.control() || (on_mac() && modifiers.logo())
}

/// The shell's message bound to a key press.
fn shortcut(key: &Key, modifiers: Modifiers) -> Option<Message> {
    use iced::keyboard::key::Named;
    let primary = primary_held(modifiers);
    match key.as_ref() {
        Key::Character("z") if primary && modifiers.shift() => Some(Message::Redo),
        Key::Character("z") if primary => Some(Message::Undo),
        Key::Character("y") if primary => Some(Message::Redo),
        Key::Character("s") if primary => Some(Message::File(FileMessage::FlushProject)),
        Key::Named(Named::Space) if !primary && !modifiers.alt() && !modifiers.shift() => {
            Some(Message::ToolSearch(ToolSearchMessage::Open))
        }
        Key::Character(c)
            if c.eq_ignore_ascii_case("s") && !modifiers.alt() && !modifiers.shift() =>
        {
            Some(Message::ToolSearch(ToolSearchMessage::Open))
        }
        Key::Named(Named::Escape) => Some(Message::Escape),
        _ => None,
    }
}
