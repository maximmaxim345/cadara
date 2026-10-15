//! The document title box above the Design panel and its menu.

use crate::explorer::{Item, DOC_TITLE_ID};
use crate::part::design_panel::{MenuTarget, COLUMN_MARGIN};
use crate::part::numbers::NumberMessage;
use crate::{App, Message};
use icara::{menu_item, menu_separator};
use modeling_module::expression::{AngleUnit, LengthUnit, Units};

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
        match message {
            TitleMessage::StartDocRename => {
                self.doc.menu = None;
                self.doc.doc_rename = Some(self.document_name());
                return iced::widget::operation::focus(DOC_TITLE_ID)
                    .chain(iced::widget::operation::select_all(DOC_TITLE_ID));
            }
            TitleMessage::DocRenameDraft(draft) => self.doc.doc_rename = Some(draft),
            TitleMessage::CommitDocRename => {
                let Some(name) = self.doc.doc_rename.take() else {
                    return iced::Task::none();
                };
                let trimmed = name.trim();
                if trimmed.is_empty() || trimmed == self.document_name() {
                    return iced::Task::none();
                }
                if let Some(path) = self.project_path().map(std::path::Path::to_path_buf) {
                    self.rename_document(
                        &path,
                        self.doc.document_id,
                        trimmed,
                        Some(self.doc.data_uuid),
                    );
                }
            }
            TitleMessage::TitleResized(size) => self.title_height = size.height,
            TitleMessage::ShowInProject => {
                self.doc.menu = None;
                let Some(path) = self.project_path().map(std::path::Path::to_path_buf) else {
                    return iced::Task::none();
                };
                let folder = self
                    .project_view
                    .open_document(self.doc.document_id)
                    .and_then(|doc| match doc.path()?.parent() {
                        project::FolderPath::Path(folder) => Some(folder),
                        project::FolderPath::Root => None,
                    });
                let document = self.doc.document_id;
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
        if let Some(draft) = &self.doc.doc_rename {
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
        let below = iced::Point::new(COLUMN_MARGIN, crate::PANEL_TOP + self.title_height + 4.0);
        iced::widget::sensor(title_box(
            self.document_name(),
            Message::OpenMenu(MenuTarget::Title, below),
        ))
        .on_show(|size| Message::Title(TitleMessage::TitleResized(size)))
        .on_resize(|size| Message::Title(TitleMessage::TitleResized(size)))
        .into()
    }

    /// The document's name, shown on its tab and title box.
    pub(crate) fn document_name(&self) -> String {
        self.project_view
            .open_document(self.doc.document_id)
            .map_or_else(|| "Untitled".into(), |d| d.name().into_owned())
    }

    /// Entries of the document menu under the title box.
    pub(crate) fn title_menu_items(&self) -> Vec<icara::MenuItem<Message>> {
        let units = self.units();
        let check =
            |on: bool, name: &str| format!("{}{name}", if on { "\u{2713} " } else { "    " });
        let lengths = LengthUnit::ALL
            .into_iter()
            .map(|length| {
                menu_item(
                    check(length == units.length, length.name()),
                    Some(Message::Number(NumberMessage::SetUnits(Units {
                        length,
                        ..units
                    }))),
                )
            })
            .collect();
        let angles = AngleUnit::ALL
            .into_iter()
            .map(|angle| {
                menu_item(
                    check(angle == units.angle, angle.name()),
                    Some(Message::Number(NumberMessage::SetUnits(Units {
                        angle,
                        ..units
                    }))),
                )
            })
            .collect();
        vec![
            menu_item("Rename", Some(Message::Title(TitleMessage::StartDocRename))),
            menu_item(format!("Length: {}", units.length.name()), None).submenu(lengths),
            menu_item(format!("Angle: {}", units.angle.name()), None).submenu(angles),
            menu_separator(),
            menu_item(
                "Show in project",
                Some(Message::Title(TitleMessage::ShowInProject)),
            ),
        ]
    }
}

/// The document title box: plain wrapping text in a translucent panel,
/// with a hover fill and a chevron hinting at the menu a press opens.
fn title_box<'a>(label: String, on_press: Message) -> iced::Element<'a, Message> {
    let body = move |hovered: bool| {
        let mut content = iced::widget::row![iced::widget::text(label.clone())
            .size(icara::theme::TEXT_TITLE)
            .width(iced::Length::Fill)]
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
