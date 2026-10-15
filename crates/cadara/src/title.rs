//! The document title box above the Design panel and its menu.

use crate::explorer::{Item, DOC_TITLE_ID};
use crate::tabs::ShellMenu;
use crate::{App, Message};
use icara::{menu_item, menu_separator};

/// Title messages, see `App::update_title`.
#[derive(Debug, Clone)]
pub enum TitleMessage {
    StartDocRename,
    TitleResized(iced::Size),
    ShowInProject,
    DocRenameDraft(String),
    CommitDocRename,
}

impl App {
    /// Document title rename and menu: open the rename field, edit the draft, commit.
    pub(crate) fn update_title(&mut self, message: TitleMessage) -> iced::Task<Message> {
        let Some(index) = self.active_doc else {
            return iced::Task::none();
        };
        match message {
            TitleMessage::StartDocRename => {
                let name = self.document_name();
                let tab = &mut self.tabs[index];
                tab.menu = None;
                tab.doc_rename = Some(name);
                return iced::widget::operation::focus(DOC_TITLE_ID)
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
                if let Some(path) = self.project_path().map(std::path::Path::to_path_buf) {
                    self.rename_document(&path, document, trimmed, Some(data));
                }
            }
            TitleMessage::TitleResized(size) => self.title_height = size.height,
            TitleMessage::ShowInProject => {
                self.tabs[index].menu = None;
                let Some(path) = self.project_path().map(std::path::Path::to_path_buf) else {
                    return iced::Task::none();
                };
                let document = self.tabs[index].document;
                let folder = self.project_view.open_document(document).and_then(|doc| {
                    match doc.path()?.parent() {
                        project::FolderPath::Path(folder) => Some(folder),
                        project::FolderPath::Root => None,
                    }
                });
                self.update_tabs(crate::tabs::TabMessage::Jump(0));
                self.navigate(crate::home::HomeView::Project { path, folder });
                self.home.selected = Some(Item::Document(document));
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
                        icara::inline_text(
                            DOC_TITLE_ID,
                            draft,
                            |text| Message::Title(TitleMessage::DocRenameDraft(text)),
                            Message::Title(TitleMessage::CommitDocRename),
                        )
                        .size(icara::theme::TEXT_TITLE),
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
        let below = iced::Point::new(
            crate::COLUMN_MARGIN,
            crate::PANEL_TOP + self.title_height + 4.0,
        );
        let assembly = self
            .tab()
            .and_then(|tab| self.project_view.module_of(tab.data))
            .and_then(crate::workspaces::Kind::of)
            == Some(crate::workspaces::Kind::Assembly);
        iced::widget::sensor(title_box(
            self.document_name(),
            assembly.then_some(crate::workspaces::Kind::Assembly.label()),
            Message::OpenMenu(ShellMenu::Title, below),
        ))
        .on_show(|size| Message::Title(TitleMessage::TitleResized(size)))
        .on_resize(|size| Message::Title(TitleMessage::TitleResized(size)))
        .into()
    }

    /// The document's name, shown on its tab and title box.
    pub(crate) fn document_name(&self) -> String {
        self.tab()
            .and_then(|tab| self.project_view.open_document(tab.document))
            .map_or_else(|| "Untitled".into(), |d| d.name().into_owned())
    }

    /// Entries of the document menu under the title box, around the workspace's `entries`.
    pub(crate) fn title_menu_items(
        entries: Vec<icara::MenuItem<Message>>,
    ) -> Vec<icara::MenuItem<Message>> {
        std::iter::once(menu_item(
            "Rename",
            Some(Message::Title(TitleMessage::StartDocRename)),
        ))
        .chain(entries)
        .chain([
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
/// `kind` shows in small type below the name.
fn title_box<'a>(
    label: String,
    kind: Option<&'static str>,
    on_press: Message,
) -> iced::Element<'a, Message> {
    let body = move |hovered: bool| {
        let name =
            iced::widget::column![iced::widget::text(label.clone()).size(icara::theme::TEXT_TITLE)]
                .push(kind.map(|kind| {
                    iced::widget::text(kind)
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DISABLED_INK)
                }))
                .width(iced::Length::Fill);
        let mut content = iced::widget::row![name]
            .spacing(6)
            .align_y(iced::Alignment::Center);
        if hovered {
            content = content.push(iced::widget::text("\u{2304}").size(icara::theme::TEXT_TITLE));
        }
        iced::widget::container(content)
            .style(move |theme| {
                let mut style = icara::theme::panel_translucent_style(theme);
                if hovered {
                    style.background = Some(iced::Background::Color(icara::theme::HOVER_FILL));
                }
                style
            })
            .padding([8, 12])
            .width(iced::Length::Fill)
    };
    iced::widget::mouse_area(iced::widget::hover(body(false), body(true)))
        .on_press(on_press)
        .interaction(iced::mouse::Interaction::Pointer)
        .into()
}
