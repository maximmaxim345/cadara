//! Recent documents dropdown in the Projects header.

use crate::home::{project_name, HomeMessage, HEADER_HEIGHT, HEADER_PADDING, HEADER_SPACING};
use crate::search::SEARCH_WIDTH;
use crate::{App, Message};

/// Width of the dropdown.
const WIDTH: f32 = 340.0;

impl App {
    /// The header button that opens the recent documents.
    pub(crate) fn recent_button(&self) -> iced::Element<'_, Message> {
        let button = icara::icon_toggle(
            icara::Icon::History,
            self.home.recent_open,
            Some(Message::Home(HomeMessage::ToggleRecent)),
        );
        if self.home.recent_open {
            button.into()
        } else {
            icara::tooltip(button, "Recent documents")
        }
    }

    /// Name of `document` in the project at `path`, or `Leg in Table` for its inline part `data`, live when the project is open.
    fn recent_name(
        &self,
        path: &std::path::Path,
        document: project::DocumentId,
        data: Option<project::DataId>,
    ) -> Option<String> {
        if let Some((_, view)) = self.project_of(path) {
            let Some(data) = data else {
                return view.open_document(document).map(|d| d.name().into_owned());
            };
            let owner = view.open_document(view.owner_of(data)?)?;
            return Some(match crate::assembly::inline_host(view, data) {
                Some((_, name)) => format!("{name} in {}", owner.name()),
                None => owner.name().into_owned(),
            });
        }
        let documents = &self.home_listing.project(path)?.documents;
        let Some(data) = data else {
            return documents
                .iter()
                .find(|d| d.id == document)
                .map(|d| d.name.clone());
        };
        documents.iter().find_map(|d| {
            if d.primary == data {
                return Some(d.name.clone());
            }
            let part = d.parts.iter().find(|p| p.data == data)?;
            Some(format!("{} in {}", part.name, d.name))
        })
    }

    /// Whether the opened data keeps a draft, per data while the project is open.
    fn recent_draft(
        &self,
        path: &std::path::Path,
        document: project::DocumentId,
        data: Option<project::DataId>,
    ) -> bool {
        let Some((_, view)) = self.project_of(path) else {
            return self.keeps_draft(path, document);
        };
        data.or_else(|| Some(view.open_document(document)?.primary()))
            .is_some_and(|data| crate::workspaces::WorkspaceState::data_has_draft(view, data))
    }

    /// The recent documents under the header button, while open.
    pub(crate) fn recent_dropdown(&self) -> Option<iced::Element<'_, Message>> {
        if !self.home.recent_open {
            return None;
        }
        let results = self
            .home_listing
            .recent_documents
            .iter()
            .filter_map(|(path, document, data)| {
                let name = self.recent_name(path, *document, *data)?;
                Some(icara::SearchResult {
                    name: if self.recent_draft(path, *document, *data) {
                        format!("{}{name}", crate::ui::library::KEPT_MARK)
                    } else {
                        name
                    },
                    preview: data.map_or_else(
                        || self.document_preview(*document, 40.0, 26.0),
                        |data| {
                            icara::thumbnail(
                                self.thumbnails.handle(data).as_ref(),
                                icara::Icon::Cube,
                                40.0,
                                26.0,
                            )
                        },
                    ),
                    location: format!("in {}", project_name(path)),
                    highlighted: false,
                    on_press: Message::Home(data.map_or_else(
                        || HomeMessage::OpenDocument(path.clone(), *document),
                        |data| HomeMessage::OpenData(path.clone(), *document, data),
                    )),
                })
            })
            .take(crate::ui::library::RECENT_DOCUMENTS)
            .collect();
        let dropdown = iced::widget::container(icara::shield(
            iced::widget::container(icara::results_dropdown(
                vec![("Recent documents", results)],
                "Documents you open show up here",
            ))
            .width(WIDTH),
        ))
        .width(iced::Length::Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .padding(iced::Padding {
            top: icara::tab::STRIP_TOP_PADDING + crate::tabs::STRIP_HEIGHT + HEADER_HEIGHT
                - HEADER_PADDING.height,
            right: HEADER_PADDING.width + SEARCH_WIDTH + HEADER_SPACING,
            left: 0.0,
            bottom: 0.0,
        });
        Some(
            iced::widget::stack![
                iced::widget::mouse_area(
                    iced::widget::container(iced::widget::space())
                        .width(iced::Length::Fill)
                        .height(iced::Length::Fill)
                )
                .on_press(Message::Home(HomeMessage::ToggleRecent)),
                dropdown,
            ]
            .into(),
        )
    }
}
