//! Copy to project: a copy of a document with everything it uses in another project, from its row
//! or its title menu (`docs/specs/copy-to-project.md`).

use crate::duplicate::ONLY_ACCEPTED;
use crate::home::{ActiveTab, HomeView};
use crate::layout::{SheetMessage, SizeClass};
use crate::project_io::EditProjectError;
use crate::{App, Message};
use icara::theme::{
    panel_style, ACTIVE_FILL, DANGER, DIMMED_INK, DISABLED_INK, INK, RADIUS_SM, TEXT_BODY,
    TEXT_ROW, TEXT_SMALL,
};
use iced::widget::{column, container, row, text};
use iced::Length::Fill;
use modules::{copy_document, Copied, CopyDocumentError};
use project::{DataId, DocumentId};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use texts::common::common_cancel;
use workspace_kit::kinds::WorkspaceState;
use workspace_kit::ui::library::ProjectCard;
use workspace_kit::view_frame::FLOAT_MARGIN;

texts::area!(pub(crate) words, "copying");

/// Width of the floating dialog.
const WIDTH: f32 = 460.0;
/// Most height of the floating dialog, whose list scrolls.
const HEIGHT: f32 = 560.0;
/// From this many projects on the list has a filter.
const FILTERED: usize = 8;
const FILTER_ID: &str = "copy-filter";
const KEY: &str = "copy-to-project";

/// The question into which project a document goes.
#[derive(Debug, Clone)]
pub struct CopyDialog {
    source: PathBuf,
    document: DocumentId,
    /// The data of the tab it was asked in, `None` on the project's page.
    tab: Option<DataId>,
    name: String,
    /// How many documents come along.
    others: usize,
    /// One of the documents has comments.
    comments: bool,
    filter: String,
    target: Option<PathBuf>,
}

/// Messages of the dialog, see `App::update_copy_dialog`.
#[derive(Debug, Clone)]
pub enum CopyMessage {
    /// Asks for a document of the project page.
    FromPage(DocumentId),
    /// Asks for the document of the tab on screen.
    FromTab,
    Filter(String),
    Choose(PathBuf),
    /// Copies into the chosen project.
    Accept,
    /// Copies into this project, for a double click.
    Into(PathBuf),
    Cancel,
}

const fn send(message: CopyMessage) -> Message {
    Message::CopyDocument(message)
}

impl App {
    pub(crate) fn update_copy_dialog(&mut self, message: CopyMessage) -> iced::Task<Message> {
        match message {
            CopyMessage::FromPage(document) => {
                self.home.menu = None;
                let page = self.home_view.project_path().map(Path::to_path_buf);
                if let Some(source) = page {
                    return self.ask_copy(source, document, None);
                }
            }
            CopyMessage::FromTab => {
                let Some(tab) = self.tab_mut() else {
                    return iced::Task::none();
                };
                tab.menu = None;
                let (source, document, data) = (tab.path.clone(), tab.document, tab.data);
                if self.tab().and_then(|tab| self.inline_of(tab)).is_none() {
                    return self.ask_copy(source, document, Some(data));
                }
            }
            CopyMessage::Filter(filter) => {
                if let Some(dialog) = &mut self.copy_dialog {
                    dialog.filter = filter;
                }
                let gone = self.copy_target().is_none();
                if let Some(dialog) = self.copy_dialog.as_mut().filter(|_| gone) {
                    dialog.target = None;
                }
            }
            CopyMessage::Choose(target) => {
                if let Some(dialog) = &mut self.copy_dialog {
                    dialog.target = Some(target);
                }
            }
            CopyMessage::Into(target) => {
                if let Some(dialog) = &mut self.copy_dialog {
                    dialog.target = Some(target);
                }
                return self.accept_copy();
            }
            CopyMessage::Accept => return self.accept_copy(),
            CopyMessage::Cancel => self.copy_dialog = None,
        }
        iced::Task::none()
    }

    /// Opens the dialog for `document` of the open project at `source`.
    fn ask_copy(
        &mut self,
        source: PathBuf,
        document: DocumentId,
        tab: Option<DataId>,
    ) -> iced::Task<Message> {
        let Some(view) = self.project_view_of(&source) else {
            return iced::Task::none();
        };
        let Some(name) = view.open_document(document).map(|d| d.name().into_owned()) else {
            return iced::Task::none();
        };
        let copied = view.documents_read_by(document);
        let comments = copied.iter().any(|document| {
            annotations::annotations(view, *document)
                .is_some_and(|comments| comments.threads().next().is_some())
        });
        self.copy_dialog = Some(CopyDialog {
            source,
            document,
            tab,
            name,
            others: copied.len().saturating_sub(1),
            comments,
            filter: String::new(),
            target: None,
        });
        self.rescan();
        // One choice is no question.
        let only = match self.copy_targets().as_slice() {
            [only] if self.copy_blocked(only).is_none() => Some(only.path.clone()),
            _ => None,
        };
        let filtered = self.copy_targets().len() >= FILTERED;
        if let Some(dialog) = &mut self.copy_dialog {
            dialog.target = only;
        }
        self.modal_sheet.reset();
        self.modal_sheet
            .update(self.modal_page(), SheetMessage::Set(true));
        if self.page().small() {
            self.show_panels(false);
        }
        if filtered && self.page().class != SizeClass::Phone {
            icara::system_keyboard::focus(FILTER_ID)
        } else {
            iced::Task::none()
        }
    }

    /// Closes the dialog once another page or tab is on screen.
    pub(crate) fn drop_stale_copy_dialog(&mut self) {
        let Some(dialog) = &self.copy_dialog else {
            return;
        };
        let shown = match dialog.tab {
            Some(data) => {
                self.active_tab == ActiveTab::Document
                    && self
                        .tab()
                        .is_some_and(|tab| tab.path == dialog.source && tab.data == data)
            }
            None => {
                self.active_tab == ActiveTab::Projects
                    && self.home_view.project_path() == Some(dialog.source.as_path())
            }
        };
        if !shown {
            self.copy_dialog = None;
        }
    }

    /// The projects but the document's own, by collection, then by name.
    fn copy_targets(&self) -> Vec<&ProjectCard> {
        let Some(dialog) = &self.copy_dialog else {
            return Vec::new();
        };
        let projects = &self.home_listing.projects;
        let mut listed = Vec::new();
        for collection in &self.home_listing.collections {
            let mut of_it: Vec<_> = (projects.iter())
                .filter(|p| p.collection == collection.name && p.path != dialog.source)
                .collect();
            of_it.sort_by(|a, b| workspace_kit::ui::library::name_order(&a.name, &b.name));
            listed.extend(of_it);
        }
        listed
    }

    /// The projects the filter leaves.
    fn copy_rows(&self) -> Vec<&ProjectCard> {
        let mut listed = self.copy_targets();
        if let Some(dialog) = &self.copy_dialog {
            let filter = dialog.filter.trim().to_lowercase();
            listed.retain(|project| project.name.to_lowercase().contains(&filter));
        }
        listed
    }

    /// The chosen project, while the list shows it.
    fn copy_target(&self) -> Option<&ProjectCard> {
        let chosen = self.copy_dialog.as_ref()?.target.as_ref()?;
        let mut rows = self.copy_rows().into_iter();
        rows.find(|project| project.path == *chosen)
    }

    /// Why nothing can be copied into `project`, as far as it shows without opening it.
    fn copy_blocked(&self, project: &ProjectCard) -> Option<String> {
        let unread = (project.error.as_ref()).map(crate::home::words::projects_card_error);
        unread.or_else(|| self.refusal(&project.path))
    }

    /// Copies into the chosen project and shows the copy there. Without one the dialog stays.
    fn accept_copy(&mut self) -> iced::Task<Message> {
        let ready = |target: &&ProjectCard| self.copy_blocked(target).is_none();
        let Some(target) = (self.copy_target().filter(ready)).map(|target| target.path.clone())
        else {
            return iced::Task::none();
        };
        let Some(dialog) = self.copy_dialog.take() else {
            return iced::Task::none();
        };
        let from_tab = dialog.tab.is_some();
        if from_tab {
            self.with_workspace(WorkspaceState::leave);
        }
        let copied = self.copy_into(&dialog, &target);
        let Some((copied, left_out)) = copied else {
            if from_tab {
                self.with_workspace(WorkspaceState::enter);
            }
            return iced::Task::none();
        };
        self.show_projects_page();
        self.navigate(HomeView::Project {
            path: target.clone(),
            folder: None,
        });
        let mut said = words::copying_done(&dialog.name, copied.count.saturating_sub(1));
        if left_out {
            said = format!("{said} {ONLY_ACCEPTED}");
        }
        self.offer_undo(&target, said);
        self.reveal(&target, copied.document)
    }

    /// Writes the copy into the project at `target` with the user state and thumbnails of the
    /// original, saying whether a draft stayed with the original. `None` after saying why not.
    fn copy_into(&mut self, dialog: &CopyDialog, target: &Path) -> Option<(Copied, bool)> {
        let kinds = crate::workspaces::kinds();
        let source = Arc::clone(self.project_view_of(&dialog.source)?);
        if !self.ensure_open(target) {
            return None;
        }
        let mut copied = None;
        let written = self.write_project(target, |project, _, reg| {
            let made = copy_document(&source, dialog.document, project, reg)?;
            let view = project.create_view(reg)?;
            let mut cb = project::ChangeBuilder::from(&view);
            for (from, to) in &made.data {
                kinds.copy_user_state([&source, &view], *from, *to, &mut cb);
            }
            project
                .apply_user_state(cb, reg)
                .expect("user state of a registered module applies");
            copied = Some(made);
            Ok::<(), CopyDocumentError>(())
        });
        match written {
            // The refusal is told already.
            Ok(()) | Err(EditProjectError::Refused(_)) => {}
            Err(e) => self.report_file_error(words::copying_failed(e)),
        }
        let copied = copied?;
        let mut left_out = false;
        for (from, to) in &copied.data {
            left_out |= kinds.has_draft(&source, *from);
            if let Some(handle) = self.thumbnails.handle(&dialog.source, *from) {
                self.thumbnails.show_until_rendered(target, *to, handle);
            }
            self.refresh_thumbnail(target, *to);
        }
        let view = self.project_view_of(target);
        let documents = (copied.data.iter()).filter_map(|(_, to)| view?.owner_of(*to));
        let documents: Vec<_> = documents.collect();
        self.home.copies.extend(documents);
        Some((copied, left_out))
    }

    /// The dialog in the middle of the window, on Phone from its bottom edge, which takes no press
    /// beside it.
    pub(crate) fn copy_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let dialog = self.copy_dialog.as_ref()?;
        let targets = self.copy_targets().len();
        let filter = (targets >= FILTERED).then(|| {
            icara::search_field(words::copying_filter(), &dialog.filter)
                .id(FILTER_ID)
                .on_input(|filter| send(CopyMessage::Filter(filter)))
                .on_submit(send(CopyMessage::Accept))
                .on_escape(send(CopyMessage::Cancel))
        });
        let explained = column![text(dialog.explained()).size(TEXT_BODY)]
            .push(filter)
            .spacing(12);
        let rows = self.copy_rows();
        let list: iced::Element<'_, Message> = if rows.is_empty() {
            let none = if targets == 0 {
                words::copying_no_project()
            } else {
                words::copying_no_match()
            };
            text(none).size(TEXT_BODY).color(DIMMED_INK).into()
        } else {
            column(self.copy_list(dialog, &rows)).spacing(2).into()
        };
        let target = self.copy_target();
        let blocked = target.and_then(|target| self.copy_blocked(target));
        let ready = target.is_some() && blocked.is_none();
        let content = icara::Dialog::new(words::copying_title(), list)
            .pinned(explained)
            .list()
            .hint(blocked.map(|why| text(why).size(TEXT_SMALL).color(DANGER)))
            .actions(
                (common_cancel(), Some(send(CopyMessage::Cancel))),
                (
                    words::copying_copy(),
                    ready.then_some(send(CopyMessage::Accept)),
                ),
            );
        let page = self.modal_page();
        if page.class != SizeClass::Phone {
            // Over the rows of the page a translucent panel is hard to read.
            let floating = container(content.floating(WIDTH)).style(panel_style);
            let floating = icara::shield(floating);
            return Some(icara::shield(
                container(container(floating).max_height(HEIGHT))
                    .center(Fill)
                    .padding(FLOAT_MARGIN),
            ));
        }
        let sheet = &self.modal_sheet;
        let key = icara::dialog::key_of(&KEY);
        let toggle = if sheet.collapsed {
            SheetMessage::Set(true)
        } else {
            SheetMessage::Collapse
        };
        let sheet = content.bottom_sheet(
            key,
            icara::SheetHeight {
                inputs: sheet.inputs(page),
                full: sheet.full,
                more: false,
                collapsed: sheet.collapsed,
                on_toggle: Message::ModalSheet(toggle),
            },
            move |full, short| Message::ModalSheet(SheetMessage::Measured { key, full, short }),
            |dy| Message::ModalSheet(SheetMessage::Drag(dy)),
            |dy| Message::ModalSheet(SheetMessage::Release(dy)),
        );
        Some(icara::shield(
            container(icara::shield(sheet))
                .align_bottom(Fill)
                .width(Fill),
        ))
    }

    /// The rows of `projects`, each collection's under its name.
    fn copy_list<'a>(
        &self,
        dialog: &CopyDialog,
        projects: &[&'a ProjectCard],
    ) -> Vec<iced::Element<'a, Message>> {
        let mut rows = Vec::new();
        let mut under = None;
        for project in projects {
            if under != Some(&project.collection) {
                under = Some(&project.collection);
                rows.push(
                    container(
                        text(project.collection.as_str())
                            .size(TEXT_SMALL)
                            .color(DIMMED_INK),
                    )
                    .padding([4, 8])
                    .into(),
                );
            }
            let selected = dialog.target.as_ref() == Some(&project.path);
            rows.push(project_row(
                project,
                selected,
                self.copy_blocked(project).is_some(),
            ));
        }
        rows
    }

    /// What the dialog on screen says, its projects and the chosen one, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn copy_dialog_dump(&self) -> Option<String> {
        let dialog = self.copy_dialog.as_ref()?;
        let rows: Vec<_> = self.copy_rows().iter().map(|p| p.name.as_str()).collect();
        let target = self.copy_target();
        let blocked = target.and_then(|target| self.copy_blocked(target));
        Some(format!(
            "debug dump copy dialog: {:?} projects {rows:?} chosen {:?} blocked {:?}",
            dialog.explained(),
            target.map_or("", |target| target.name.as_str()),
            blocked.unwrap_or_default(),
        ))
    }

    /// The project the dialog lists under `name`, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn debug_copy_target(&self, name: &str) -> Option<PathBuf> {
        let mut rows = self.copy_rows().into_iter();
        rows.find(|project| project.name == name)
            .map(|project| project.path.clone())
    }
}

impl CopyDialog {
    /// What comes along and what stays.
    fn explained(&self) -> String {
        let said = words::copying_brings(&self.name, self.others);
        if self.comments {
            format!("{said} {}", words::copying_comments_stay())
        } else {
            said
        }
    }
}

/// The row of `project`, its name grey while nothing can be copied into it.
fn project_row(project: &ProjectCard, selected: bool, blocked: bool) -> iced::Element<'_, Message> {
    let color = if blocked { DISABLED_INK } else { INK };
    let name = container(icara::ellipsized(
        project.name.as_str(),
        TEXT_ROW,
        f32::INFINITY,
    ))
    .style(move |_| container::Style {
        text_color: Some(color),
        ..container::Style::default()
    })
    .width(Fill);
    // How many a project that can't be read holds is not known.
    let documents = (project.error.is_none())
        .then(|| crate::home::words::projects_documents(project.documents.len()));
    let content = row![icara::icon(icara::Icon::Folder, 20.0, color), name,]
        .push(documents.map(|documents| text(documents).size(TEXT_SMALL).color(DISABLED_INK)))
        .spacing(10)
        .padding([0, 8])
        .height(icara::density::height(36.0))
        .align_y(iced::Alignment::Center);
    let body = container(content)
        .width(Fill)
        .style(move |_| container::Style {
            background: selected.then_some(ACTIVE_FILL.into()),
            border: iced::border::rounded(RADIUS_SM),
            ..container::Style::default()
        });
    let choose = send(CopyMessage::Choose(project.path.clone()));
    let into = send(CopyMessage::Into(project.path.clone()));
    let area = icara::tap_area(body)
        .on_press(choose.clone())
        .on_double_click(into.clone());
    icara::focus::stop(area, project.name.clone(), icara::focus::Role::Row)
        .active(selected)
        .on_press_maybe(Some(move || into.clone()))
        .on_ring_maybe(Some(move || choose.clone()))
        .into()
}
