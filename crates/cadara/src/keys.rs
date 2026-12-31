//! Keyboard shortcuts of the shell and how Escape backs out.

use crate::project_io::FileMessage;
#[cfg(not(target_arch = "wasm32"))]
use crate::settings::SettingsMessage;
use crate::step_dialog::StepImportMessage;
use crate::tool_search::ToolSearchMessage;
use crate::{home, App, Message};
use icara::modifiers::primary_held;
use iced::keyboard::{key::Named, Key, Modifiers};
use workspace_kit::kinds::WorkspaceState;
#[cfg(not(target_arch = "wasm32"))]
use workspace_kit::ui::library::InterfaceSize;

impl App {
    /// Esc: closes a branch dialog or the dialog of a copy, drops a row dragged from Projects, closes the gallery, the switcher, the tab bar's menu or a dialog chip's popover, a row menu in the drawer before the drawer, ends the title rename or closes the title or toolbar menu, else backs out of the workspace one level.
    pub(crate) fn escape_key(&mut self) -> iced::Task<Message> {
        // The Projects tab handles its own Esc.
        if self.active_tab != home::ActiveTab::Document {
            return iced::Task::none();
        }
        if self.branch_dialog.take().is_some()
            || self.home.drag.take().is_some()
            || self.tab_strip.menu.take().is_some()
            || self.gallery.take().is_some()
            || std::mem::take(&mut self.tab_strip.switcher)
            || self.cancel_shown_step_import()
            || self.copy_dialog.take().is_some()
            || std::mem::take(&mut self.sheet.chip_open)
        {
            return iced::Task::none();
        }
        if self.page().dims() {
            if self.tab_mut().is_some_and(|tab| tab.workspace.close_menu()) {
                return iced::Task::none();
            }
            self.show_panels(false);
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
        } else if tab.menu.is_some() {
            tab.menu = None;
        } else {
            // Esc leaves a review, then History once the workspace has nothing left to back out of.
            let taken =
                !self.view_absent() && self.with_workspace(WorkspaceState::escape) == Some(true);
            if !taken && !self.escape_review() && self.shown_history().is_some() {
                self.update_history(crate::history_mode::HistoryMessage::Close);
            }
        }
        iced::Task::none()
    }

    /// A key no widget captured: the open tool search's, else what the modal dialog on screen does on Enter or without one the workspace's shortcut, then the shell's own.
    pub(crate) fn key(&mut self, key: &Key, modifiers: Modifiers) -> iced::Task<Message> {
        if let Some(answer) = self.closing_key(key) {
            return answer;
        }
        if self.tool_search.is_some() {
            return self.tool_search_key(key, modifiers);
        }
        // Modal like the workspace's delete confirm: Enter confirms, Esc cancels, Tab steps through its buttons, other keys wait.
        if self.branch_confirm_open() {
            match key {
                Key::Named(Named::Enter) => {
                    return self.update_branch_dialog(crate::branch_dialog::DialogMessage::Accept);
                }
                Key::Named(Named::Escape | Named::Tab) => {}
                _ => return iced::Task::none(),
            }
        }
        if self.active_tab == home::ActiveTab::Document
            && (self.shown_step_import().is_some() || self.copy_dialog.is_some())
        {
            // For Copy, Enter is up to `home_key`, which hears of every key too.
            return match key {
                Key::Named(Named::Enter) if self.shown_step_import().is_some() => {
                    self.handle(Message::StepImport(StepImportMessage::Accept))
                }
                Key::Named(Named::Tab) => icara::modifiers::tab_direction(modifiers)
                    .map_or_else(iced::Task::none, |to| {
                        icara::focus::step(to, None, true).discard()
                    }),
                Key::Named(Named::Escape) => self.escape_key(),
                _ => iced::Task::none(),
            };
        }
        let renaming = self.tab().is_some_and(|tab| tab.doc_rename.is_some());
        if let Some(message) = self.history_key(key).filter(|_| !renaming) {
            return self.handle(message);
        }
        if let Some(message) = page_ring_key(key, modifiers) {
            return self.handle(message);
        }
        let works = !renaming && !self.view_absent() && self.branch_dialog.is_none();
        if self.active_tab == home::ActiveTab::Document && works {
            let message = self.shown_workspace().and_then(|(workspace, show)| {
                match workspace.panels(show).dialog.filter(|dialog| dialog.modal) {
                    Some(dialog) => dialog.enter.filter(|_| *key == Key::Named(Named::Enter)),
                    None => workspace.shortcut(show, key, modifiers),
                }
            });
            if let Some(message) = message {
                let refused = self
                    .tab()
                    .is_some_and(|tab| !tab.workspace.allows(&message));
                if let Some(why) = self.read_only().filter(|_| refused) {
                    let text = why.text.to_string();
                    self.show_notice(text);
                    return iced::Task::none();
                }
                return self.update_workspace(message);
            }
        }
        shortcut(key, modifiers).map_or_else(iced::Task::none, |message| self.handle(message))
    }
}

/// F6 at any time, and Tab while a part of the page has the ring, which the workspace's numbers
/// don't take from it.
fn page_ring_key(key: &Key, modifiers: Modifiers) -> Option<Message> {
    let direction = icara::modifiers::tab_direction(modifiers)?;
    let in_page = || {
        icara::focus::shown().is_some_and(|ring| matches!(ring.area, icara::focus::Area::Part(_)))
    };
    match key {
        Key::Named(Named::F6) => Some(Message::JumpRing(direction)),
        Key::Named(Named::Tab) if in_page() => Some(Message::StepRing(direction)),
        _ => None,
    }
}

/// The key press no widget captured, for the workspace's and the shell's
/// shortcuts, or the event that changes the layout.
pub fn app_event(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    match event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key,
            modified_key,
            modifiers,
            ..
        }) if status == iced::event::Status::Ignored => Some(Message::Key(
            icara::size_key(event).map_or_else(
                || icara::focus::typed_key(key, modified_key, *modifiers),
                icara::SizeKey::key,
            ),
            *modifiers,
        )),
        iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(held)) => {
            Some(Message::ModifiersChanged(*held))
        }
        iced::Event::Window(iced::window::Event::Rescaled(scale_factor)) => {
            Some(Message::ScaleFactor(*scale_factor))
        }
        _ => crate::layout::layout_event(event),
    }
}

/// The shell's message bound to a key press.
fn shortcut(key: &Key, modifiers: Modifiers) -> Option<Message> {
    let primary = primary_held(modifiers);
    match key.as_ref() {
        Key::Character("z") if primary && modifiers.shift() => Some(Message::Redo),
        Key::Character("z") if primary => Some(Message::Undo),
        Key::Character("y") if primary => Some(Message::Redo),
        // In a browser these zoom the page (`docs/specs/web.md`, Keys the browser keeps).
        #[cfg(not(target_arch = "wasm32"))]
        Key::Character(c @ ("+" | "-" | "0")) if primary && !modifiers.alt() => {
            Some(Message::Settings(match c {
                "0" => SettingsMessage::InterfaceSize(InterfaceSize::Usual),
                _ => SettingsMessage::StepInterfaceSize(c == "+"),
            }))
        }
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
        Key::Named(Named::Tab) => icara::modifiers::tab_direction(modifiers).map(Message::StepRing),
        _ => None,
    }
}
