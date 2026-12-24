//! The Learning Center: the lessons as cards on the Projects page.

use super::text::texts;
use super::{Lesson, LessonMessage, LESSONS};
use crate::{App, Message};
use icara::theme;
use iced::widget::{column, row, space, text};
use iced::{Element, Length};
use modeling_module::expression::LengthUnit;
use std::path::PathBuf;
use workspace_kit::ui::lessons::OpenLesson;
use workspace_kit::ui::library;

/// The project in Personal new lessons go into.
const PROJECT: &str = "Lessons";

impl App {
    /// The lessons with what a click on each does.
    pub(crate) fn learning_center(&self, columns: usize) -> Element<'_, Message> {
        let cards = LESSONS
            .iter()
            .filter_map(|lesson| self.lesson_card(lesson))
            .collect();
        column![
            icara::display_heading(texts().list.title.as_str()),
            crate::home::card_grid(cards, columns),
        ]
        .spacing(16)
        .into()
    }

    fn lesson_card(&self, lesson: &'static Lesson) -> Option<Element<'_, Message>> {
        let list = &texts().list;
        let said = texts().lessons.get(lesson.id)?;
        let done = self.lessons.state.done.contains_key(lesson.id);
        let time = if done {
            list.done.clone()
        } else {
            list.time.replace("{minutes}", &said.minutes.to_string())
        };
        let action = match self.left_at(lesson) {
            Some((_, at)) => list
                .go_on
                .replace("{step}", &format!("{}/{}", at + 1, lesson.steps.len())),
            None if done => list.again.clone(),
            None => list.start.clone(),
        };
        let footer = row![
            text(time).size(theme::TEXT_SMALL),
            space().width(Length::Fill),
            text(action)
                .size(theme::TEXT_BODY)
                .font(icara::fonts::SANS_SEMIBOLD),
        ]
        .align_y(iced::Alignment::End);
        let card = icara::card(
            icara::card_title(said.title.as_str()),
            said.summary.as_str(),
            footer,
            icara::icon(lesson.icon, 64.0, theme::INK),
            Some(Message::Lesson(LessonMessage::Open(lesson.id))),
        );
        Some(card.into())
    }

    /// Where the user left `lesson` with the number of its step, for the newest one under way
    /// whose part is still there.
    fn left_at(&self, lesson: &Lesson) -> Option<(&OpenLesson, usize)> {
        let root = storage::layout::projects_root();
        self.lessons
            .state
            .open
            .iter()
            .filter(|open| open.lesson == lesson.id)
            .find_map(|open| {
                let step = open.step.as_deref()?;
                let at = lesson.steps.iter().position(|known| known.id == step)?;
                let project = self.home_listing.project(&root.join(&open.path))?;
                let there = project.documents.iter().any(|document| {
                    document.id == open.document
                        && (document.primary == open.data
                            || document.parts.iter().any(|part| part.data == open.data))
                });
                there.then_some((open, at))
            })
    }

    /// Goes on with `lesson` where it was left, or starts it in a new part of the lessons' project.
    pub(super) fn enter_lesson(&mut self, lesson: &'static Lesson) {
        if let Some(open) = self.left_at(lesson).map(|(open, _)| open.clone()) {
            let path = storage::layout::projects_root().join(&open.path);
            self.open_data(&path, open.document, open.data);
            self.update_lesson(&LessonMessage::Show);
            return;
        }
        let Some(title) = texts().lessons.get(lesson.id).map(|said| &said.title) else {
            return;
        };
        let Some(path) = self.lessons_project() else {
            return;
        };
        let name = |n| match n {
            1 => title.clone(),
            n => format!("{title} {n}"),
        };
        let folder = project::FolderPath::Root;
        // The texts of the lessons say their sizes in millimeters.
        let length = LengthUnit::Millimeter;
        let kind = crate::workspaces::PART;
        let document = self.create_document(&path, &folder, kind, length, name);
        if let Some(document) = document {
            self.open_tab(&path, document);
            self.start_lesson(lesson);
        }
    }

    /// The open project new lessons go into, made when there is none.
    fn lessons_project(&mut self) -> Option<PathBuf> {
        let root = storage::layout::projects_root();
        let known = self.lessons.state.project.as_ref();
        let known = known.map(|path| root.join(path)).filter(|path| {
            let listed = self.home_listing.project(path);
            listed.is_some_and(|project| project.error.is_none())
        });
        let path = match known {
            Some(path) => path,
            None => self.create_project(storage::layout::PERSONAL, PROJECT)?,
        };
        if !self.ensure_open(&path) {
            return None;
        }
        self.note_opened(&path);
        let saved = library::relative(&root, &path);
        if self.lessons.state.project.as_ref() != Some(&saved) {
            self.change_lessons(|state| state.project = Some(saved.clone()));
        }
        Some(path)
    }
}
