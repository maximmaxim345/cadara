//! The Learning Center: the lessons as cards on the Projects page.

use super::text::texts;
use super::{Lesson, LessonMessage, LESSONS};
use crate::explorer::add_document;
use crate::{App, Message};
use icara::theme;
use iced::widget::{column, row, space, text};
use iced::{Element, Length};
use modeling_module::expression::LengthUnit;
use std::path::{Path, PathBuf};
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
            .collect::<Vec<_>>();
        #[cfg(not(target_arch = "wasm32"))]
        let cards = cards
            .into_iter()
            .chain([Self::assistant_lesson()])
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
        let resume = self.left_at(lesson);
        let time = if done && resume.is_none() {
            list.done.clone()
        } else {
            list.time.replace("{minutes}", &said.minutes.to_string())
        };
        let action = match resume {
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
        let open = Message::Lesson(LessonMessage::Open(lesson.id));
        let card = icara::card(
            icara::card_title(said.title.as_str()),
            said.summary.as_str(),
            footer,
            icara::icon(lesson.icon, 64.0, theme::INK),
            Some(open.clone()),
        );
        Some(crate::home::card_control(
            card,
            said.title.clone(),
            open,
            None,
        ))
    }

    /// Where the user left `lesson` with the number of its step, for the newest one under way
    /// whose part is still there, also when its project is still to be read.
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
                let there = project.documents.read().is_none_or(|documents| {
                    documents.iter().any(|document| {
                        document.id == open.document
                            && (document.primary == open.data
                                || document.parts.iter().any(|part| part.data == open.data))
                    })
                });
                there.then_some((open, at))
            })
    }

    /// Goes on with `lesson` where it was left, or starts it in a new part of the lessons' project.
    pub(super) fn enter_lesson(&mut self, lesson: &'static Lesson) {
        let root = storage::layout::projects_root();
        let left = self.lessons.state.open.iter();
        let left = left.filter(|open| open.lesson == lesson.id);
        // The first of these whose part is there goes on, so their cards are read first.
        let paths: Vec<PathBuf> = left.map(|open| root.join(&open.path)).collect();
        for path in &paths {
            self.read_listed(path);
        }
        if let Some(open) = self.left_at(lesson).map(|(open, _)| open.clone()) {
            let path = storage::layout::projects_root().join(&open.path);
            self.open_data(&path, open.document, open.data);
            self.restore_parts(lesson, &path);
            self.update_lesson(&LessonMessage::Show);
            return;
        }
        let Some(said) = texts().lessons.get(lesson.id) else {
            return;
        };
        let Some(path) = self.lessons_project() else {
            return;
        };
        let name = |n| match n {
            1 => said.title.clone(),
            n => format!("{} {n}", said.title),
        };
        let folder = project::FolderPath::Root;
        // The texts of the lessons say their sizes in millimeters.
        let length = LengthUnit::Millimeter;
        let mut created = None;
        // One change, so one Undo takes all documents back.
        let added = self.edit_project(&path, None, |view, cb| {
            for (part, name) in &said.parts {
                super::parts::add(view, cb, *part, name)?;
            }
            created = Some(add_document(view, cb, &folder, lesson.kind, length, name)?);
            Ok::<(), project::PathCreationError>(())
        });
        if let Err(e) = added {
            self.report_file_error(format!("Creating the document failed. {e}"));
        }
        if let Some(document) = created {
            self.open_tab(&path, document);
            self.start_lesson(lesson);
        }
    }

    /// Makes the parts `lesson` places again which the open project at `path` lost.
    fn restore_parts(&mut self, lesson: &Lesson, path: &Path) {
        let Some(said) = texts().lessons.get(lesson.id) else {
            return;
        };
        let lost = self.project_view_of(path).is_some_and(|view| {
            let there = |name: &String| view.documents().any(|document| document.name() == *name);
            !said.parts.values().all(there)
        });
        if !lost {
            return;
        }
        let added = self.edit_project(path, None, |view, cb| {
            let mut parts = said.parts.iter();
            parts.try_for_each(|(part, name)| super::parts::add(view, cb, *part, name))
        });
        if let Err(e) = added {
            self.report_file_error(format!("Creating the document failed. {e}"));
        }
    }

    /// The open project new lessons go into, made when there is none.
    fn lessons_project(&mut self) -> Option<PathBuf> {
        let root = storage::layout::projects_root();
        let known = self.lessons.state.project.as_ref();
        let known = known.map(|path| root.join(path)).filter(|path| {
            let listed = self.read_listed(path);
            listed.is_some_and(|project| project.error.is_none())
        });
        let path = match known {
            Some(path) => path,
            None => self.create_project(storage::layout::PERSONAL, PROJECT)?.0,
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
