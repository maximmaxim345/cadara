//! The document title box above the Design panel and its menu.

use crate::explorer::{Item, DOC_TITLE_ID};
use crate::history_mode::HistoryMessage;
use crate::tabs::{inline_in, ShellMenu, Tab};
use crate::{App, Message};
use icara::{menu_item, menu_separator};
use iced::keyboard::{key::Named, Key};

/// Title messages, see `App::update_title`.
#[derive(Debug, Clone)]
pub enum TitleMessage {
    StartDocRename,
    TitleResized(iced::Size),
    ShowInProject,
    /// Opens the assembly holding the inline part on screen.
    ShowAssembly,
    /// Moves the inline part on screen into a Part document of its own.
    MoveToOwnDocument,
    /// Copies the document on screen into a new tab.
    Duplicate,
    DocRenameDraft(String),
    CommitDocRename,
}

impl TitleMessage {
    /// Whether it changes the project or starts to, which History refuses.
    pub(crate) const fn writes(&self) -> bool {
        matches!(
            self,
            Self::StartDocRename | Self::CommitDocRename | Self::MoveToOwnDocument
        )
    }
}

impl App {
    /// Document title rename and menu: open the rename field, edit the draft, commit.
    pub(crate) fn update_title(&mut self, message: TitleMessage) -> iced::Task<Message> {
        let Some(index) = self.active_doc else {
            return iced::Task::none();
        };
        if message.writes() && self.shown_history().is_some() {
            self.tabs[index].menu = None;
            self.show_notice(workspace::READ_ONLY.into());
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
                        None => self.rename_document(&path, document, trimmed, Some(data)),
                    }
                }
            }
            TitleMessage::TitleResized(size) => self.title_height = size.height,
            TitleMessage::ShowInProject => {
                self.tabs[index].menu = None;
                let Some(path) = self.project_path().map(std::path::Path::to_path_buf) else {
                    return iced::Task::none();
                };
                let document = self.tabs[index].document;
                let inline = self.inline_of(&self.tabs[index]).is_some();
                let data = self.tabs[index].data;
                let folder = self.project_view.open_document(document).and_then(|doc| {
                    match doc.path()?.parent() {
                        project::FolderPath::Path(folder) => Some(folder),
                        project::FolderPath::Root => None,
                    }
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
            TitleMessage::MoveToOwnDocument => {
                self.tabs[index].menu = None;
                let Some((host, _, _)) = self.inline_of(&self.tabs[index]) else {
                    return iced::Task::none();
                };
                let (path, part) = (self.tabs[index].path.clone(), self.tabs[index].data);
                self.move_to_own_document(&path, host, part, Some(part));
            }
        }
        iced::Task::none()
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
                    iced::widget::text("Enter renames it, Esc cancels.")
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DISABLED_INK),
                ]
                .spacing(4),
            )
            .style(icara::theme::panel_translucent_style)
            .padding([6, 8])
            .width(iced::Length::Fill)
            .into();
        }
        let below = self.title_menu_at();
        let assembly = self
            .tab()
            .and_then(|tab| self.title_view(tab).module_of(tab.data))
            .and_then(crate::workspaces::kind_of)
            == Some(crate::workspaces::ASSEMBLY);
        let host = self.in_place_names();
        let inline = |tab| inline_in(self.title_view(tab), tab.data);
        let under = match (&host, self.tab().and_then(inline)) {
            (Some((instance, assembly)), _) => Some(format!("{instance} in {assembly}")),
            (None, Some((_, _, host))) => Some(format!("in {host}")),
            (None, None) => assembly.then(|| crate::workspaces::ASSEMBLY.label().to_string()),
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
        let page = self.page();
        let lead = (!page.small())
            .then(|| icara::panel_button(true, icara::PanelButton::Inline, Message::TogglePanels));
        let back = host.map(|(_, assembly)| {
            icara::link_button(format!("‹ Back to {assembly}"), Some(Message::BackToHost)).into()
        });
        iced::widget::sensor(title_box(
            self.document_name(),
            under,
            Message::OpenMenu(ShellMenu::Title, below),
            lead,
            back,
        ))
        .on_show(|size| Message::Title(TitleMessage::TitleResized(size)))
        .on_resize(|size| Message::Title(TitleMessage::TitleResized(size)))
        .into()
    }

    /// The name of the instance the tab on screen edits in place and of its assembly.
    pub(crate) fn in_place_names(&self) -> Option<(String, String)> {
        let tab = self.tab()?;
        let host = tab.host.as_ref()?;
        let assembly = self
            .project_view_of(&tab.path)?
            .open_document(host.document)?
            .name()
            .into_owned();
        Some((host.names.0.clone(), assembly))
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

    /// Entries of the document menu under the title box, around the workspace's `entries`.
    pub(crate) fn title_menu_items(
        &self,
        entries: Vec<icara::MenuItem<Message>>,
    ) -> Vec<icara::MenuItem<Message>> {
        let inline = self.tab().and_then(|tab| self.inline_of(tab)).is_some();
        let present = self.shown_workspace().filter(|_| !self.view_absent());
        let export = present.and_then(|(workspace, show)| {
            let history = workspace.history(show);
            history.export.map(|export| (export, history.export_tip))
        });
        let shown = self.shown_history();
        let read_only = shown.is_some();
        let writes = |item: icara::MenuItem<Message>| {
            if read_only {
                item.greyed_unless(&|_| false, workspace::READ_ONLY_SHORT)
            } else {
                item
            }
        };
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
            (None, None) => history_item("History", HistoryMessage::Open),
            (None, Some(reason)) => menu_item("History", None).detail(reason),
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
        std::iter::once(writes(menu_item(
            "Rename",
            Some(Message::Title(TitleMessage::StartDocRename)),
        )))
        .chain(duplicate)
        .chain(inline_entries)
        .chain(entries)
        .chain(self.lesson_menu_item())
        .chain(export.map(|(export, blocker)| {
            blocker.map_or_else(
                || {
                    menu_item(
                        "Export",
                        Some(Message::MenuPick(Box::new(Message::Workspace(export)))),
                    )
                },
                |reason| menu_item("Export", None).detail(reason),
            )
        }))
        .chain([
            history,
            menu_separator(),
            menu_item(
                "Show in project",
                Some(Message::Title(TitleMessage::ShowInProject)),
            ),
        ])
        .collect()
    }
}

/// The document title box: plain wrapping text in a translucent panel,
/// with a hover fill and a chevron hinting at the menu a press opens.
/// `kind` shows in small type below the name, `lead` before it, `back` above it.
fn title_box<'a>(
    label: String,
    kind: Option<String>,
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
                        .color(icara::theme::DISABLED_INK)
                }))
                .width(iced::Length::Fill);
        let mut content = iced::widget::row![name]
            .spacing(6)
            .align_y(iced::Alignment::Center);
        if hovered {
            content = content.push(icara::icon(
                icara::Icon::ChevronDown,
                16.0,
                icara::theme::INK,
            ));
        }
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
    let name = iced::widget::mouse_area(iced::widget::hover(body(false), body(true)))
        .on_press(on_press)
        .interaction(iced::mouse::Interaction::Pointer);
    let name = icara::focus::stop(name, "Document menu", icara::focus::Role::Button)
        .on_press_maybe(Some(move || menu.clone()))
        .on_key(|key| {
            (*key == Key::Named(Named::F2)).then_some(Message::Title(TitleMessage::StartDocRename))
        })
        .radius(|_theme| icara::theme::RADIUS_MD.into());
    let row = iced::widget::row![]
        .push(lead)
        .push(name)
        .spacing(2)
        .align_y(iced::Alignment::Center);
    iced::widget::container(iced::widget::column![].push(back).push(row).spacing(2))
        .style(icara::theme::panel_translucent_style)
        .padding(4)
        .width(iced::Length::Fill)
        .into()
}
