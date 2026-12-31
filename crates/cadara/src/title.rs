//! The document title box above the Design panel and its menu.

use crate::copy_to_project::{words as copying, CopyMessage};
use crate::explorer::{Item, DOC_TITLE_ID};
use crate::history_mode::{words as past, HistoryMessage};
use crate::step_import::Place;
use crate::sync_status::SyncStatus;
use crate::tabs::{inline_in, ShellMenu, Tab};
use crate::toolbar::words as tools;
use crate::{App, Message};
use icara::{menu_item, menu_separator};
use iced::keyboard::{key::Named, Key};
use model_cache::Soon;

/// Title messages, see `App::update_title`.
#[derive(Debug, Clone)]
pub enum TitleMessage {
    StartDocRename,
    TitleResized(iced::Size),
    ShowInProject,
    /// Opens the assembly holding the inline part on screen.
    ShowAssembly,
    /// Asks for a new file for the imported Assembly on screen.
    ReplaceFile,
    /// Moves the inline part on screen into a Part document of its own.
    MoveToOwnDocument,
    /// Copies the document on screen into a new tab.
    Duplicate,
    /// Makes a drawing of the part or assembly on screen and opens it.
    NewDrawing,
    DocRenameDraft(String),
    CommitDocRename,
}

impl TitleMessage {
    /// Whether it changes the project or starts to, which History refuses.
    pub(crate) const fn writes(&self) -> bool {
        matches!(
            self,
            Self::StartDocRename
                | Self::CommitDocRename
                | Self::MoveToOwnDocument
                | Self::NewDrawing
                | Self::Duplicate
                | Self::ReplaceFile
        )
    }
}

/// The entry that opens the settings of the app, apart from what belongs to the document.
fn settings_item() -> icara::MenuItem<Message> {
    let open = Message::Settings(crate::settings::SettingsMessage::Open);
    menu_item(
        crate::settings::words::settings_app_open(),
        Some(Message::MenuPick(Box::new(open))),
    )
}

/// What renames the document typed anew, without its keys for a finger.
fn rename_hint() -> &'static str {
    if icara::pointer::words_for_finger() {
        "Tap outside to rename it."
    } else {
        "Enter renames it, Esc cancels."
    }
}

impl App {
    /// Document title rename and menu: open the rename field, edit the draft, commit.
    pub(crate) fn update_title(&mut self, message: TitleMessage) -> iced::Task<Message> {
        let Some(index) = self.active_doc else {
            return iced::Task::none();
        };
        if let Some(why) = self.read_only().filter(|_| message.writes()) {
            let text = why.text.to_string();
            self.tabs[index].menu = None;
            self.show_notice(text);
            return iced::Task::none();
        }
        match message {
            TitleMessage::StartDocRename => {
                let name = self.document_name();
                let tab = &mut self.tabs[index];
                tab.menu = None;
                tab.doc_rename = Some(name);
                return icara::system_keyboard::focus(DOC_TITLE_ID)
                    .chain(iced::widget::operation::select_all(DOC_TITLE_ID));
            }
            TitleMessage::DocRenameDraft(draft) => self.tabs[index].doc_rename = Some(draft),
            TitleMessage::CommitDocRename => {
                let Some(name) = self.tabs[index].doc_rename.take() else {
                    return iced::Task::none();
                };
                let trimmed = name.trim();
                if trimmed.is_empty() || trimmed == self.document_name() {
                    return iced::Task::none();
                }
                let (document, data) = (self.tabs[index].document, self.tabs[index].data);
                let host = self.inline_of(&self.tabs[index]).map(|(host, _, _)| host);
                if let Some(path) = self.project_path().map(std::path::Path::to_path_buf) {
                    match host {
                        Some(host) => {
                            self.rename_inline_part(&path, host, data, trimmed, Some(data));
                        }
                        None => {
                            self.rename_document(&path, document, trimmed, Some(data));
                        }
                    }
                }
            }
            TitleMessage::TitleResized(size) => self.title_height = size.height,
            TitleMessage::ShowInProject => self.show_in_project(index),
            TitleMessage::ShowAssembly => {
                self.tabs[index].menu = None;
                let Some((host, _, _)) = self.inline_of(&self.tabs[index]) else {
                    return iced::Task::none();
                };
                let (path, document) = (self.tabs[index].path.clone(), self.tabs[index].document);
                self.open_data(&path, document, host);
            }
            TitleMessage::Duplicate => {
                self.tabs[index].menu = None;
                if self.inline_of(&self.tabs[index]).is_some() {
                    return iced::Task::none();
                }
                let (path, document) = (self.tabs[index].path.clone(), self.tabs[index].document);
                return self.duplicate(&path, document, true);
            }
            TitleMessage::ReplaceFile => return self.replace_file_of(index),
            TitleMessage::MoveToOwnDocument => {
                self.tabs[index].menu = None;
                let Some((host, _, _)) = self.inline_of(&self.tabs[index]) else {
                    return iced::Task::none();
                };
                let (path, part) = (self.tabs[index].path.clone(), self.tabs[index].data);
                self.move_to_own_document(&path, host, part, Some(part));
            }
            TitleMessage::NewDrawing => self.new_drawing(index),
        }
        iced::Task::none()
    }

    /// Shows the document of the tab at `index` selected on the page of its project.
    fn show_in_project(&mut self, index: usize) {
        self.tabs[index].menu = None;
        self.close_drawer();
        let Some(path) = self.project_path().map(std::path::Path::to_path_buf) else {
            return;
        };
        let document = self.tabs[index].document;
        let inline = self.inline_of(&self.tabs[index]).is_some();
        let data = self.tabs[index].data;
        let folder =
            self.project_view
                .open_document(document)
                .and_then(|doc| match doc.path()?.parent() {
                    project::FolderPath::Path(folder) => Some(folder),
                    project::FolderPath::Root => None,
                });
        self.update_tabs(crate::tabs::TabMessage::Jump(0));
        self.navigate(crate::home::HomeView::Project {
            path: path.clone(),
            folder,
        });
        self.home.selected = Some(if inline {
            self.home.open_assemblies.insert((path, document));
            Item::Part(data)
        } else {
            Item::Document(document)
        });
    }

    /// Makes a drawing of what the tab at `index` edits, beside its document, and opens it.
    fn new_drawing(&mut self, index: usize) {
        self.tabs[index].menu = None;
        let (path, source) = (self.tabs[index].path.clone(), self.tabs[index].data);
        let Ok(model) = self.drawable(index) else {
            return;
        };
        let mut drawing = None;
        let result = self.edit_project(&path, None, |view, cb| {
            let owner = view.owner_of(source).and_then(|id| view.open_document(id));
            let folder = (owner.as_ref())
                .and_then(|document| Some(document.path()?.parent()))
                .unwrap_or(project::FolderPath::Root);
            let name = workspace_kit::documents::source_name(view, source);
            let mut at = project::Path::in_folder(&folder, &format!("{name} drawing"))?;
            let mut number = 2;
            while view.path_taken(&at) {
                at = project::Path::in_folder(&folder, &format!("{name} drawing {number}"))?;
                number += 1;
            }
            drawing = Some(drawing_workspace::start(view, cb, at, source, &model)?);
            Ok::<(), NewDrawingError>(())
        });
        if let Err(e) = result {
            self.report_file_error(format!("Creating the drawing failed. {e}"));
        }
        if let Some((document, data)) = drawing {
            self.open_data(&path, document, data);
        }
    }

    /// The built model of what the tab at `index` edits.
    ///
    /// # Errors
    /// Returns why it can't be drawn.
    fn drawable(
        &self,
        index: usize,
    ) -> Result<std::sync::Arc<modeling_module::persistent_data::BuiltModel>, &'static str> {
        let tab = &self.tabs[index];
        let built = (self
            .project_view_of(&tab.path)
            .zip(self.model_cache_of(&tab.path)))
        .map(|(view, cache)| cache.built_now(view, tab.data));
        match built {
            None | Some(Soon::Building) => Err("The model is still being built"),
            Some(Soon::Built(Ok(model))) if model.shape.faces().next().is_some() => Ok(model),
            Some(Soon::Built(Ok(model))) if model.errors.is_empty() => Err("Model something first"),
            Some(Soon::Built(_) | Soon::Failed) => Err("The model could not be built"),
        }
    }

    /// Asks for the file that replaces the one the document of tab `index` was imported from.
    fn replace_file_of(&mut self, index: usize) -> iced::Task<Message> {
        let tab = &mut self.tabs[index];
        tab.menu = None;
        let (path, data) = (tab.path.clone(), tab.data);
        self.pick_step(&path, Place::Replace(data))
    }

    /// The document name as plain text opening the document menu, or the
    /// inline rename field while renaming.
    pub(crate) fn doc_title(&self) -> iced::Element<'_, Message> {
        if let Some(draft) = self.tab().and_then(|tab| tab.doc_rename.as_ref()) {
            return iced::widget::container(
                iced::widget::column![
                    icara::commit_outside(
                        icara::name_field(
                            icara::inline_text(
                                DOC_TITLE_ID,
                                draft,
                                |text| Message::Title(TitleMessage::DocRenameDraft(text)),
                                Message::Title(TitleMessage::CommitDocRename),
                            )
                            .size(icara::theme::TEXT_TITLE),
                            draft
                        ),
                        Message::Title(TitleMessage::CommitDocRename),
                        Message::Escape,
                    ),
                    iced::widget::text(rename_hint())
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DIMMED_INK),
                ]
                .spacing(4),
            )
            .style(icara::theme::panel_translucent_style)
            .padding([6, 8])
            .width(iced::Length::Fill)
            .into();
        }
        let below = self.title_menu_at();
        let kind = self
            .tab()
            .and_then(|tab| self.title_view(tab).module_of(tab.data))
            .and_then(crate::workspaces::kind_of)
            .filter(|kind| *kind != crate::workspaces::PART);
        let host = self.in_place_names();
        let inline = |tab| inline_in(self.title_view(tab), tab.data);
        let under = match (&host, self.tab().and_then(inline)) {
            (Some((instance, assembly)), _) => {
                Some(workspace_kit::documents::placed_in(instance, assembly))
            }
            (None, Some((_, _, host))) => Some(format!("in {host}")),
            (None, None) => kind.map(|kind| kind.label().to_string()),
        };
        let branch = self
            .tab()
            .filter(|tab| tab.history.is_none())
            .and_then(|tab| self.open_branch_name(&tab.path));
        let under = match (under, branch) {
            (Some(under), Some(branch)) => Some(format!("{under} · {branch}")),
            (under, branch) => under.or(branch),
        };
        let under = match (under, self.shown_history().is_some()) {
            (Some(under), true) => Some(format!("{under} · Read only")),
            (None, true) => Some("Read only".into()),
            (under, false) => under,
        };
        let sync = self.tab().and_then(|tab| self.sync_status(&tab.path));
        let under = match (under, sync.map(SyncStatus::text)) {
            (Some(under), Some(sync)) => Some(format!("{under} · {sync}")),
            (under, sync) => under.or(sync),
        };
        let page = self.page();
        let lead = (!page.small())
            .then(|| icara::panel_button(true, icara::PanelButton::Inline, Message::TogglePanels));
        let back = host.map(|(_, assembly)| {
            icara::link_button(format!("‹ Back to {assembly}"), Some(Message::BackToHost)).into()
        });
        iced::widget::sensor(title_box(
            self.document_name(),
            (under, sync.map(|sync| sync.tip().to_owned())),
            Message::OpenMenu(ShellMenu::Title, below),
            lead,
            back,
        ))
        .on_show(|size| Message::Title(TitleMessage::TitleResized(size)))
        .on_resize(|size| Message::Title(TitleMessage::TitleResized(size)))
        .into()
    }

    /// The name of the instance the tab on screen edits in place, with the placed assemblies it lies
    /// in, and of the assembly around it.
    pub(crate) fn in_place_names(&self) -> Option<(String, String)> {
        let tab = self.tab()?;
        let host = tab.host.as_ref()?;
        let assembly = self
            .project_view_of(&tab.path)?
            .open_document(host.document)?
            .name()
            .into_owned();
        Some((host.names.instance(), assembly))
    }

    /// Where the title box menu opens, below the title box in the column or the drawer.
    pub(crate) fn title_menu_at(&self) -> iced::Point {
        let page = self.page();
        let (left, top) = if page.small() {
            let top = if page.header() { page.top() } else { 0.0 };
            (
                workspace_kit::view_frame::FLOAT_MARGIN,
                top + workspace_kit::view_frame::FLOAT_MARGIN,
            )
        } else {
            (
                workspace_kit::view_frame::COLUMN_MARGIN,
                workspace_kit::view_frame::PANEL_TOP,
            )
        };
        iced::Point::new(left, top + self.title_height + 4.0)
    }

    /// The name in the title box: the document's, or the inline part's.
    pub(crate) fn document_name(&self) -> String {
        let named = |tab: &Tab| {
            let view = self.title_view(tab);
            let inline = inline_in(view, tab.data).map(|(_, name, _)| name);
            inline.or_else(|| Some(view.open_document(tab.document)?.name().into_owned()))
        };
        self.tab()
            .and_then(named)
            .unwrap_or_else(|| "Untitled".into())
    }

    /// The view that names what the tab on screen shows: the present's, or in a review of a merge
    /// that of the shown state for what only another branch has.
    fn title_view(&self, tab: &Tab) -> &project::ProjectView {
        if self.project_view.module_of(tab.data).is_some() {
            &self.project_view
        } else {
            self.shown_view()
        }
    }

    /// The entry making a drawing of the part or assembly on screen, none for a drawing.
    fn new_drawing_item(&self) -> Option<icara::MenuItem<Message>> {
        let index = self.active_doc?;
        let kind = self
            .project_view
            .module_of(self.tabs[index].data)
            .and_then(crate::workspaces::kind_of)?;
        (kind != crate::workspaces::DRAWING).then(|| match self.drawable(index) {
            Ok(_) => menu_item(
                "New drawing",
                Some(Message::Title(TitleMessage::NewDrawing)),
            ),
            Err(reason) => menu_item("New drawing", None).detail(reason),
        })
    }

    /// Entries of the document menu under the title box, around the workspace's `entries`.
    pub(crate) fn title_menu_items(
        &self,
        entries: Vec<icara::MenuItem<Message>>,
    ) -> Vec<icara::MenuItem<Message>> {
        let inline = self.tab().and_then(|tab| self.inline_of(tab)).is_some();
        let present = self.shown_workspace().filter(|_| !self.view_absent());
        let history = present.map(|(workspace, show)| workspace.history(show));
        let files = history.into_iter().flat_map(|history| {
            let entry = |label, message: Option<_>, blocker: Option<&'static str>| {
                let send = |message| Message::MenuPick(Box::new(Message::Workspace(message)));
                message.map(|message| {
                    blocker.map_or_else(
                        || menu_item(label, Some(send(message))),
                        |reason| menu_item(label, None).detail(reason),
                    )
                })
            };
            [
                entry(tools::toolbar_export(), history.export, history.export_tip),
                entry(tools::toolbar_print(), history.print, history.print_tip),
            ]
        });
        let writes = |item: icara::MenuItem<Message>| match self.read_only() {
            Some(why) => item.greyed_unless(&|_| false, why.short),
            None => item,
        };
        let shown = self.shown_history();
        let history_item = |label, message| {
            let pick = Message::MenuPick(Box::new(Message::History(message)));
            menu_item(label, Some(pick))
        };
        let reviewing = shown.is_some_and(|shown| shown.review().is_some());
        let history = match (shown, self.history_blocked()) {
            (Some(shown), _) if reviewing => {
                menu_item(shown.leave_label(), None).detail("Close the review first")
            }
            (Some(shown), _) => history_item(shown.leave_label(), HistoryMessage::Close),
            (None, None) => history_item(past::history_open(), HistoryMessage::Open),
            (None, Some(reason)) => menu_item(past::history_open(), None).detail(reason),
        };
        let inline_entries = inline
            .then(|| {
                [
                    writes(menu_item(
                        "Move to own document",
                        Some(Message::Title(TitleMessage::MoveToOwnDocument)),
                    )),
                    menu_item(
                        "Show assembly",
                        Some(Message::Title(TitleMessage::ShowAssembly)),
                    ),
                ]
            })
            .into_iter()
            .flatten();
        let duplicate = (!inline).then(|| {
            writes(menu_item(
                "Duplicate",
                Some(Message::Title(TitleMessage::Duplicate)),
            ))
        });
        let imported = self
            .tab()
            .is_some_and(|tab| crate::replace_file::is_imported(&self.project_view, tab.data));
        let copy = (!inline).then(|| {
            let copies = Some(Message::CopyDocument(CopyMessage::FromTab));
            let item = menu_item(copying::copying_menu(), copies);
            // It reads the document as it is now, which an earlier state on screen is not.
            if shown.is_some() {
                writes(item)
            } else {
                item
            }
        });
        let replace = imported.then(|| {
            writes(menu_item(
                "Replace file\u{2026}",
                Some(Message::Title(TitleMessage::ReplaceFile)),
            ))
        });
        std::iter::once(writes(menu_item(
            "Rename",
            Some(Message::Title(TitleMessage::StartDocRename)),
        )))
        .chain(duplicate)
        .chain(copy)
        .chain(inline_entries)
        .chain(replace)
        .chain(entries)
        .chain(self.new_drawing_item().map(writes))
        .chain(self.lesson_menu_item())
        .chain(files.flatten())
        .chain([
            history,
            menu_separator(),
            menu_item(
                "Show in project",
                Some(Message::Title(TitleMessage::ShowInProject)),
            ),
        ])
        .chain(self.tab().map(|tab| self.session_entry(&tab.path)))
        .chain([menu_separator(), settings_item()])
        .collect()
    }
}

/// Why a drawing could not be made.
#[derive(Debug, thiserror::Error)]
enum NewDrawingError {
    #[error(transparent)]
    Path(#[from] project::PathCreationError),
    #[error(transparent)]
    Shape(#[from] drawing_workspace::Refusal),
}

/// The document title box: plain wrapping text in a translucent panel,
/// with a hover fill and a grey chevron hinting at the menu a press opens, in ink under the mouse.
/// `kind` shows in small type below the name with `tip` while the box is hovered, `lead` before it, `back` above it.
fn title_box<'a>(
    label: String,
    (kind, tip): (Option<String>, Option<String>),
    on_press: Message,
    lead: Option<iced::Element<'a, Message>>,
    back: Option<iced::Element<'a, Message>>,
) -> iced::Element<'a, Message> {
    let title = icara::density::line(icara::theme::TEXT_TITLE);
    let body = move |hovered: bool| {
        let name =
            iced::widget::column![iced::widget::text(label.clone()).size(icara::theme::TEXT_TITLE)]
                .push(kind.clone().map(|kind| {
                    iced::widget::text(kind)
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DIMMED_INK)
                }))
                .width(iced::Length::Fill);
        // Always there, so the name wraps the same under the mouse.
        let ink = if hovered {
            icara::theme::INK
        } else {
            icara::theme::DIMMED_INK
        };
        let content = iced::widget::row![name, icara::icon(icara::Icon::ChevronDown, 16.0, ink)]
            .spacing(6)
            .align_y(iced::Alignment::Center);
        iced::widget::container(content)
            .style(move |_theme| iced::widget::container::Style {
                background: hovered.then_some(iced::Background::Color(icara::theme::HOVER_FILL)),
                border: iced::Border::default().rounded(icara::theme::RADIUS_MD),
                ..iced::widget::container::Style::default()
            })
            .padding([icara::density::padding(4.0, title), 8.0])
            .width(iced::Length::Fill)
    };
    let menu = on_press.clone();
    // A finger opens the menu on its lift, so a swipe from here scrolls the drawer.
    let name = icara::finger_tap(
        iced::widget::mouse_area(iced::widget::hover(body(false), body(true)))
            .on_press(on_press)
            .interaction(iced::mouse::Interaction::Pointer),
    );
    let name = icara::focus::stop(name, "Document menu", icara::focus::Role::Button)
        .on_press_maybe(Some(move || menu.clone()))
        .on_key(|key| {
            (*key == Key::Named(Named::F2)).then_some(Message::Title(TitleMessage::StartDocRename))
        })
        .radius(|_theme| icara::theme::RADIUS_MD.into());
    let name = match tip {
        Some(tip) => icara::side_tooltip(name, tip),
        None => name.into(),
    };
    let row = iced::widget::row![]
        .push(lead)
        .push(iced::widget::container(name).id(crate::goals::DOCUMENT_NAME))
        .spacing(2)
        .align_y(iced::Alignment::Center);
    iced::widget::container(iced::widget::column![].push(back).push(row).spacing(2))
        .style(icara::theme::panel_translucent_style)
        .padding(4)
        .width(iced::Length::Fill)
        .into()
}
