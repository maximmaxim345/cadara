//! Keyboard shortcuts and how Escape backs out.

use crate::part::design_panel::StepMessage;
use crate::part::inserts::InsertMessage;
use crate::part::numbers::NumberMessage;
use crate::part::params::DraftMessage;
use crate::part::sketch::SketchMessage;
use crate::part::{design_panel, section};
use crate::project_io::FileMessage;
use crate::{home, App, Message, StepKind};
use modeling_module::session_data::SketchTool;

impl App {
    /// Esc: ends the title rename, parameter edit or selection, or closes the Section panel, else goes to the Design panel.
    pub(crate) fn escape_key(&mut self) -> iced::Task<Message> {
        // The Projects tab handles its own Esc.
        if self.active_tab != home::ActiveTab::Document {
            return iced::Task::none();
        }
        if self.doc.doc_rename.is_some() {
            self.doc.doc_rename = None;
        } else if self.doc.part.params.edit.is_some() {
            self.doc.part.params.edit = None;
        } else if self.doc.part.params.selected.is_some() {
            self.clear_parameter_selection();
        } else if self.section_shown() {
            self.close_section();
        } else if self.doc.menu.take().is_none() && self.doc.part.renaming.take().is_none() {
            self.escape();
        }
        iced::Task::none()
    }
}

/// The message the app handles for a window event, given whether a widget captured it.
pub fn app_event(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => {
            Some(if status == iced::event::Status::Ignored {
                Message::Blur
            } else {
                Message::PointerPressed
            })
        }
        _ => shortcut(event, status),
    }
}

/// The message bound to a key press, plain keys only when no widget captured it.
fn shortcut(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    use iced::keyboard::{key::Named, Key};
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) = event
    else {
        return None;
    };
    let primary = modifiers.command() || modifiers.control();
    let uncaptured = status == iced::event::Status::Ignored;
    let plain = !primary && !modifiers.alt() && !modifiers.shift();
    match key.as_ref() {
        _ if !uncaptured => None,
        Key::Character("z") if primary && modifiers.shift() => Some(Message::Redo),
        Key::Character("z") if primary => Some(Message::Undo),
        Key::Character("y") if primary => Some(Message::Redo),
        Key::Character("s") if primary => Some(Message::File(FileMessage::FlushProject)),
        Key::Named(Named::Escape) => Some(Message::Escape),
        Key::Named(Named::Enter) => Some(Message::Confirm),
        Key::Named(Named::Tab) if !modifiers.shift() => {
            Some(Message::Number(NumberMessage::TabKey))
        }
        Key::Character(c) if modifiers.shift() && !primary && c.eq_ignore_ascii_case("c") => {
            Some(Message::Sketch(SketchMessage::ToggleShowConstraints))
        }
        Key::Named(Named::Delete | Named::Backspace) if plain => {
            Some(Message::Sketch(SketchMessage::DeleteSelection))
        }
        _ if design_panel::tree_key(key, *modifiers).is_some() => {
            design_panel::tree_key(key, *modifiers)
                .map(|key| Message::Step(StepMessage::TreeKey(key)))
        }
        Key::Character("j") if plain => {
            Some(Message::Draft(DraftMessage::AddStep(StepKind::Joint)))
        }
        Key::Character("i") if plain => {
            Some(Message::Draft(DraftMessage::AddStep(StepKind::Insert)))
        }
        Key::Character("m") if plain => Some(Message::Insert(InsertMessage::MoveInsert)),
        Key::Character("v") if plain => Some(Message::Section(section::SectionMessage::Toggle)),
        Key::Character("u") if plain => Some(Message::ToggleMeasure),
        Key::Character("o") if plain => Some(Message::ToggleProjection),
        Key::Character(c) if plain => {
            let tool = match c.to_ascii_lowercase().as_str() {
                "l" => SketchTool::Line,
                "r" => SketchTool::Rectangle,
                "c" => SketchTool::Circle,
                "a" => SketchTool::Arc,
                "t" => SketchTool::Trim,
                "e" => SketchTool::Extend,
                "p" => SketchTool::Project,
                "x" => return Some(Message::Sketch(SketchMessage::ToggleConstruction)),
                "d" => return Some(Message::DimensionKey),
                _ => return None,
            };
            Some(Message::Sketch(SketchMessage::ToolKey(tool)))
        }
        _ => None,
    }
}
