//! Recent documents dropdown in the Projects header.

use crate::home::{words, HomeMessage, HEADER_PADDING, HEADER_SPACING};
use crate::{App, Message};
use workspace_kit::ui::library::project_name;

/// Width of the dropdown.
const WIDTH: f32 = 340.0;

impl App {
    /// The header button that opens the recent documents.
    pub(crate) fn recent_button(&self) -> iced::Element<'_, Message> {
        let button = icara::icon_toggle(
            icara::Icon::Recent,
            self.home.recent_open,
            Some(Message::Home(HomeMessage::ToggleRecent)),
        )
        .name(words::projects_recent_documents());
        if self.home.recent_open {
            button.into()
        } else {
            icara::tooltip(button, words::projects_recent_documents())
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
            return Some(match workspace_kit::documents::inline_host(view, data) {
                Some((_, name)) => words::projects_in_assembly(name, owner.name()),
                None => owner.name().into_owned(),
            });
        }
        let documents = self.home_listing.project(path)?.documents.shown();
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
            Some(words::projects_in_assembly(&part.name, &d.name))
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
            return self
                .card_drafts(path)
                .iter()
                .any(|draft| draft.branch.is_none() && draft.document == document);
        };
        data.or_else(|| Some(view.open_document(document)?.primary()))
            .is_some_and(|data| crate::workspaces::kinds().has_draft(view, data))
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
                    name,
                    kept: self.recent_draft(path, *document, *data),
                    preview: data.map_or_else(
                        || self.document_preview(path, *document, 40.0, 26.0),
                        |data| {
                            icara::thumbnail(
                                self.thumbnails.handle(path, data).as_ref(),
                                icara::Icon::Part,
                                40.0,
                                26.0,
                            )
                        },
                    ),
                    location: words::projects_in_project(project_name(path)),
                    key: None,
                    highlighted: false,
                    on_press: Some(Message::Home(data.map_or_else(
                        || HomeMessage::OpenDocument(path.clone(), *document),
                        |data| HomeMessage::OpenData(path.clone(), *document, data),
                    ))),
                })
            })
            .take(workspace_kit::ui::library::RECENT_DOCUMENTS)
            .collect();
        let list = iced::widget::container(icara::results_dropdown(
            vec![(words::projects_recent_documents(), results)],
            words::projects_no_recent_documents(),
        ))
        .width(WIDTH);
        let dropdown = iced::widget::container(icara::shield(icara::focus::dropdown(
            list,
            1,
            Message::Home(HomeMessage::ToggleRecent),
        )))
        .width(iced::Length::Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .padding(iced::Padding {
            top: crate::home::header_bottom(self.page()),
            right: HEADER_PADDING.width + self.search_width() + HEADER_SPACING,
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
