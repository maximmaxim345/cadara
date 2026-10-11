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

    /// Name of `document` in the project at `path`, live when the project is open.
    fn recent_name(&self, path: &std::path::Path, document: project::DocumentId) -> Option<String> {
        if let Some((_, view)) = self.project_of(path) {
            return view.open_document(document).map(|d| d.name().into_owned());
        }
        self.home_listing
            .project(path)?
            .documents
            .iter()
            .find(|d| d.id == document)
            .map(|d| d.name.clone())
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
            .filter_map(|(path, document)| {
                let name = self.recent_name(path, *document)?;
                Some(icara::SearchResult {
                    name: if self.keeps_draft(path, *document) {
                        format!("{}{name}", crate::ui::library::KEPT_MARK)
                    } else {
                        name
                    },
                    preview: self.document_preview(*document, 40.0, 26.0),
                    location: format!("in {}", project_name(path)),
                    highlighted: false,
                    on_press: Message::Home(HomeMessage::OpenDocument(path.clone(), *document)),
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
