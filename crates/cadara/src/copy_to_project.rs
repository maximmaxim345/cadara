//! Copy to project: a copy of a document with everything it uses in another project, from its row
//! or its title menu (`docs/specs/copy-to-project.md`).

use crate::duplicate::ONLY_ACCEPTED;
use crate::home::{ActiveTab, HomeView};
use crate::layout::{SheetMessage, SizeClass};
use crate::project_io::EditProjectError;
use crate::{App, Message};
use assembly_module::AssemblyModule;
use icara::theme::{
    ink, panel_style, ACTIVE_FILL, DANGER, DIMMED_INK, INK, RADIUS_SM, TEXT_BODY, TEXT_ROW,
    TEXT_SMALL,
};
use iced::widget::{column, container, row, text};
use iced::Length::Fill;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use modules::{copy_document, Copied, CopyDocumentError};
use project::{DataId, DocumentId};
use std::collections::HashSet;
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
/// Most bytes of the name offered for a new project. A folder takes 255, also with the number of
/// a taken name and what is added while it is made.
const NAME_BYTES: usize = 200;
const FILTER_ID: &str = "copy-filter";
const NAME_ID: &str = "copy-new-project";
const KEY: &str = "copy-to-project";

/// From this many bytes on a file that comes along is worth a word, a STEP file always.
const BIG_FILE: usize = 10_000_000;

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
    /// How many STEP files come along, and their bytes.
    step_files: (usize, usize),
    /// How many big files that are no STEP files come along, and their bytes.
    big_files: (usize, usize),
    /// One of the documents has comments.
    comments: bool,
    filter: String,
    target: Option<Target>,
    /// The last choice expired while the dialog was open.
    expired: bool,
    /// The name of a new project, as typed so far.
    new_name: String,
    /// The collection of the document's own project, which gets the new one.
    collection: String,
}

/// Where a copy goes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    /// A project made for the copy.
    New,
    Project(PathBuf, Option<storage::fs::FolderId>),
}

/// Which project the copy goes into, whatever is under its name by then.
enum Into {
    /// The one just made, by its id.
    Made(uuid::Uuid),
    /// The one chosen, by its folder.
    Chosen(Option<storage::fs::FolderId>),
}

impl Target {
    fn existing(path: PathBuf) -> Self {
        let folder = storage::fs::store().folder_id(&path).ok();
        Self::Project(path, folder)
    }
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
    /// Chooses a new project.
    ChooseNew,
    /// The name typed for the new project.
    NewName(String),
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
                // Enter in the field is for the projects it lists, so a new one is no longer chosen.
                if self.copy_target().is_none() {
                    let only = match self.copy_rows().as_slice() {
                        [only] => Some(Target::existing(only.path.clone())),
                        _ => None,
                    };
                    if let Some(dialog) = &mut self.copy_dialog {
                        dialog.target = only;
                    }
                }
            }
            CopyMessage::Choose(target) => {
                if let Some(dialog) = &mut self.copy_dialog {
                    dialog.choose(target);
                }
            }
            CopyMessage::ChooseNew => {
                if let Some(dialog) = &mut self.copy_dialog {
                    dialog.expired = false;
                    dialog.target = Some(Target::New);
                    return name_new_project();
                }
            }
            CopyMessage::NewName(name) => {
                if let Some(dialog) = &mut self.copy_dialog {
                    dialog.new_name = name;
                }
            }
            CopyMessage::Into(target) => {
                if let Some(dialog) = &mut self.copy_dialog {
                    dialog.choose(target);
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
        let taken = view.take_documents(document, &self.reg);
        let [step_files, big_files] =
            taken.map_or_default(|mut taken| files_worth_a_word(&mut taken));
        self.copy_dialog = Some(CopyDialog {
            source,
            document,
            tab,
            name,
            others: copied.len().saturating_sub(1),
            step_files,
            big_files,
            comments,
            filter: String::new(),
            target: None,
            expired: false,
            new_name: String::new(),
            collection: storage::layout::PERSONAL.to_owned(),
        });
        self.rescan();
        // One other project is the likely one, and without any there is only a new one.
        let target = match self.copy_targets().as_slice() {
            [] => Some(Target::New),
            [only] if self.copy_blocked(only).is_none() => {
                Some(Target::existing(only.path.clone()))
            }
            _ => None,
        };
        let names_new = target == Some(Target::New);
        let filtered = self.copy_targets().len() >= FILTERED;
        if let Some(dialog) = &mut self.copy_dialog {
            if let Some(own) = self.home_listing.project(&dialog.source) {
                dialog.collection.clone_from(&own.collection);
            }
            dialog.new_name = name_for_new(&dialog.collection, &dialog.name);
            dialog.target = target;
        }
        self.modal_sheet.reset();
        self.modal_sheet
            .update(self.modal_page(), SheetMessage::Set(true));
        if self.page().small() {
            self.show_panels(false);
        }
        // On Phone the keyboard would cover the list.
        if self.page().class == SizeClass::Phone {
            iced::Task::none()
        } else if names_new {
            name_new_project()
        } else if filtered {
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
        let Target::Project(chosen, _) = self.copy_dialog.as_ref()?.target.as_ref()? else {
            return None;
        };
        let mut rows = self.copy_rows().into_iter();
        rows.find(|project| project.path == *chosen)
    }

    /// Why nothing can be copied into `project`, as far as it shows without opening it.
    fn copy_blocked(&self, project: &ProjectCard) -> Option<String> {
        let unread = (project.error.as_ref()).map(crate::home::words::projects_card_error);
        unread.or_else(|| self.refusal(&project.path))
    }

    /// The choice while the dialog shows it, with why nothing can be copied there.
    fn copy_choice(&self) -> Option<(Target, Option<String>)> {
        let dialog = self.copy_dialog.as_ref()?;
        if dialog.target == Some(Target::New) {
            let named = storage::layout::valid_name(dialog.new_name.trim());
            let blocked = (!named).then(|| crate::home::words::projects_invalid_name().to_string());
            return Some((Target::New, blocked));
        }
        let project = self.copy_target()?;
        let target = dialog.target.clone()?;
        Some((target, self.copy_blocked(project)))
    }

    /// Copies into the chosen project, made first when it is a new one, and shows the copy there.
    /// Without a choice the dialog stays.
    fn accept_copy(&mut self) -> iced::Task<Message> {
        let Some((target, None)) = self.copy_choice() else {
            return iced::Task::none();
        };
        if let Target::Project(path, folder) = &target {
            if folder.is_none() || self.project_folder(path) != *folder {
                if let Some(dialog) = &mut self.copy_dialog {
                    dialog.target = None;
                    dialog.expired = true;
                    // With fewer projects left the field for it may be gone.
                    dialog.filter.clear();
                }
                self.rescan();
                return iced::Task::none();
            }
        }
        let Some(dialog) = self.copy_dialog.take() else {
            return iced::Task::none();
        };
        // What failed before and was dismissed says so again when it fails again.
        self.forget_dismissed_error();
        let from_tab = dialog.tab.is_some();
        if from_tab {
            self.with_workspace(WorkspaceState::leave);
        }
        let into = match target {
            Target::New => self
                .create_project(&dialog.collection, dialog.new_name.trim())
                .map(|(path, id)| (path, Into::Made(id))),
            Target::Project(path, folder) => Some((path, Into::Chosen(folder))),
        };
        let copied = into.and_then(|(target, into)| {
            let copied = self.copy_into(&dialog, &target, &into);
            if let (Into::Made(id), None) = (&into, &copied) {
                self.remove_new_project(&target, *id);
            } else if matches!(into, Into::Made(_)) {
                // Were the app to end before the next save, the project would stay empty. A save
                // that fails says so.
                let _ = self.flush_autosave();
            }
            Some((target, copied?))
        });
        let Some((target, (copied, left_out))) = copied else {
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
    fn copy_into(
        &mut self,
        dialog: &CopyDialog,
        target: &Path,
        into: &Into,
    ) -> Option<(Copied, bool)> {
        let kinds = crate::workspaces::kinds();
        let (project, source) = self.project_of(&dialog.source)?;
        let (given, source) = (project.given().clone(), Arc::clone(source));
        if !self.ensure_open(target) {
            return None;
        }
        // Another window may have put a project of its own there since.
        let same = match into {
            Into::Made(id) => (self.project_of(target)).is_some_and(|(p, _)| p.root() == *id),
            Into::Chosen(folder) => self.project_folder(target) == *folder,
        };
        if !same {
            self.report_file_error(words::copying_changed().to_string());
            return None;
        }
        let mut copied = None;
        let written = self.write_project(target, |project, _, reg| {
            let made = copy_document(
                &source,
                dialog.document,
                |file| given.contains(&file),
                project,
                reg,
            )?;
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
        let none = (rows.is_empty() && targets > 0).then(|| {
            let none = text(words::copying_no_match()).size(TEXT_BODY);
            container(none.color(DIMMED_INK)).padding([4, 8])
        });
        let list = column![new_project_row(dialog)]
            .extend(self.copy_list(dialog, &rows))
            .push(none)
            .spacing(2);
        let choice = self.copy_choice();
        let ready = matches!(choice, Some((_, None)));
        let blocked = choice.and_then(|(_, blocked)| blocked).or_else(|| {
            (dialog.expired && dialog.target.is_none())
                .then(|| words::copying_changed().to_string())
        });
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
            let selected =
                matches!(&dialog.target, Some(Target::Project(path, _)) if *path == project.path);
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
        let choice = self.copy_choice();
        let chosen = match &choice {
            Some((Target::New, _)) => format!("New project: {}", dialog.new_name),
            _ => (self.copy_target()).map_or_default(|target| target.name.clone()),
        };
        Some(format!(
            "debug dump copy dialog: {:?} projects {rows:?} chosen {chosen:?} blocked {:?}",
            dialog.explained(),
            choice.and_then(|(_, blocked)| blocked).unwrap_or_default(),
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
    /// A second click on the same row must keep the first click's folder.
    fn choose(&mut self, path: PathBuf) {
        if !matches!(&self.target, Some(Target::Project(chosen, _)) if *chosen == path) {
            self.target = Some(Target::existing(path));
        }
        self.expired = false;
    }

    /// What comes along and what stays.
    fn explained(&self) -> String {
        let mut said = vec![words::copying_brings(&self.name, self.others)];
        let (steps, bytes) = self.step_files;
        if steps > 0 {
            let size = workspace_kit::ui::numbers::file_size(bytes);
            said.push(words::copying_step_files(steps, size));
        }
        let (big, bytes) = self.big_files;
        if big > 0 {
            let size = workspace_kit::ui::numbers::file_size(bytes);
            said.push(words::copying_big_files(big, size));
        }
        if self.comments {
            said.push(words::copying_comments_stay().to_string());
        }
        said.join(" ")
    }
}

/// How many STEP files `taken` brings and how many other big ones, each with their bytes.
fn files_worth_a_word(taken: &mut project::TakenDocuments) -> [(usize, usize); 2] {
    let mut steps: HashSet<_> = (taken.states_mut::<AssemblyModule>())
        .flat_map(|assembly| assembly.files().iter().map(|file| file.attachment))
        .collect();
    let parts = taken.states_mut::<ModelingModule>();
    steps.extend(
        parts
            .flat_map(|part| part.steps())
            .filter_map(|step| match &step.operation {
                ModelingOperation::Import(import) if import.format.is_step() => {
                    Some(import.attachment)
                }
                _ => None,
            }),
    );
    let mut found = [(0, 0); 2];
    for (id, bytes) in taken.files() {
        let is_step = steps.contains(&id);
        if is_step || bytes >= BIG_FILE {
            let (count, sum) = &mut found[usize::from(!is_step)];
            *count += 1;
            *sum += bytes;
        }
    }
    found
}

/// Puts the caret into the name of the new project, all of it selected.
fn name_new_project() -> iced::Task<Message> {
    icara::system_keyboard::focus(NAME_ID).chain(iced::widget::operation::select_all(NAME_ID))
}

/// The name offered for a new project in `collection`, after the document `name`.
fn name_for_new(collection: &str, name: &str) -> String {
    let name = workspace_kit::export::without_refused(name);
    let name = name.trim_start_matches('.').trim();
    let name = name[..name.floor_char_boundary(NAME_BYTES)].trim_end();
    let name = if name.is_empty() {
        crate::home::NEW_PROJECT
    } else {
        name
    };
    let root = storage::layout::projects_root();
    let folder = storage::layout::collection_dir(&root, collection);
    let free = storage::layout::free_project_path(&folder, name);
    let free = free.file_name().map(|free| free.to_string_lossy());
    free.map_or_else(|| name.to_owned(), std::borrow::Cow::into_owned)
}

/// The first row, a new project, which takes its name once it is chosen.
fn new_project_row(dialog: &CopyDialog) -> iced::Element<'_, Message> {
    let selected = dialog.target == Some(Target::New);
    let name: iced::Element<'_, Message> = if selected {
        let field = icara::inline_text(
            NAME_ID,
            &dialog.new_name,
            |name| send(CopyMessage::NewName(name)),
            send(CopyMessage::Accept),
        );
        icara::name_field(field, &dialog.new_name)
    } else {
        text(words::copying_new_project()).size(TEXT_ROW).into()
    };
    let place = crate::home::words::projects_in_collection(&dialog.collection);
    // Leave at least half the row for typing even on a 320 px screen.
    let place =
        container(icara::cut_line(&place, TEXT_SMALL, icara::TEXT_FONT, 120.0)).style(|_| {
            container::Style {
                text_color: Some(DIMMED_INK),
                ..container::Style::default()
            }
        });
    let content = row![
        icara::icon(icara::Icon::Folder, 20.0, INK),
        container(name).width(Fill),
        place,
    ];
    let body = row_body(content, selected);
    if selected {
        return body.into();
    }
    let choose = send(CopyMessage::ChooseNew);
    let area = icara::tap_area(body).on_press(choose.clone());
    icara::focus::stop(area, words::copying_new_project(), icara::focus::Role::Row)
        .on_press_maybe(Some(move || choose.clone()))
        .into()
}

/// `content` as a row of the list.
fn row_body(
    content: iced::widget::Row<'_, Message>,
    selected: bool,
) -> iced::widget::Container<'_, Message> {
    let content = content
        .spacing(10)
        .padding([0, 8])
        .height(icara::density::height(36.0))
        .align_y(iced::Alignment::Center);
    container(content)
        .width(Fill)
        .style(move |_| container::Style {
            background: selected.then_some(ACTIVE_FILL.into()),
            border: iced::border::rounded(RADIUS_SM),
            ..container::Style::default()
        })
}

/// The row of `project`, its name grey while nothing can be copied into it.
fn project_row(project: &ProjectCard, selected: bool, blocked: bool) -> iced::Element<'_, Message> {
    let color = ink(!blocked);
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
    // How many a project holds is not known when it can't be read or was not read yet.
    let documents = (project.documents.read())
        .filter(|_| project.error.is_none())
        .map(|documents| crate::home::words::projects_documents(documents.len()));
    let content = row![icara::icon(icara::Icon::Folder, 20.0, color), name,]
        .push(documents.map(|documents| text(documents).size(TEXT_SMALL).color(DIMMED_INK)));
    let body = row_body(content, selected);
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
