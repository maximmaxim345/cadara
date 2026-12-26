//! The tool gallery: a search field over every toolbar group with every tool, behind `All tools` and the suggestion bar's `More`.

use crate::layout::{Gallery, Page};
use crate::tool_search::ToolSearchMessage;
use crate::{App, Message};
use icara::shield;
use iced::advanced::widget::operation::{Operation, Outcome};
use iced::widget::{column, container, space, stack};
use iced::Length::Fill;
use workspace_kit::kinds::WorkspaceMessage;
use workspace_kit::view_frame::FLOAT_MARGIN;

/// Width of the gallery panel on Wide and Medium.
const PANEL_WIDTH: f32 = 520.0;
/// Part of the window the gallery sheet's tools take on Compact and Phone.
const SHEET_HEIGHT: f32 = 0.6;

impl App {
    /// What the suggestion bar's `More` lists first, nothing while the gallery opened from elsewhere.
    pub(crate) fn gallery_candidates(
        &self,
        bar: Option<&workspace::SuggestionBar<WorkspaceMessage>>,
    ) -> Vec<workspace::Suggestion<WorkspaceMessage>> {
        bar.filter(|_| self.gallery == Some(Gallery::Suggestions))
            .map_or_else(Vec::new, |bar| bar.suggestions.clone())
    }

    /// How far the panel of the open gallery reaches from the right end of the window, 0 for a sheet.
    pub(crate) fn gallery_reach(&self, page: Page) -> f32 {
        let width = PANEL_WIDTH.min(2.0f32.mul_add(-FLOAT_MARGIN, page.window.width));
        match self.gallery {
            Some(Gallery::Toolbar) if !page.small() => width + FLOAT_MARGIN,
            Some(Gallery::Suggestions) if !page.small() => f32::midpoint(page.window.width, width),
            _ => 0.0,
        }
    }

    /// The open tool gallery, a bottom sheet on Compact and Phone, else a
    /// panel under `All tools` or `bar_top` above the bottom, over the
    /// suggestion bar, starting with the bar's `candidates`.
    pub(crate) fn gallery_layer(
        &self,
        page: Page,
        bar_top: f32,
        candidates: Vec<workspace::Suggestion<WorkspaceMessage>>,
    ) -> Option<iced::Element<'_, Message>> {
        let at = self.gallery?;
        let pick = |message| Message::GalleryPick(Box::new(message));
        let selection = (!candidates.is_empty()).then(|| {
            icara::ToolGroup::new(
                "For this selection",
                candidates
                    .into_iter()
                    .map(|candidate| {
                        icara::Tool::new(
                            candidate.icon,
                            candidate.label,
                            false,
                            candidate
                                .message
                                .map(|message| pick(Message::Workspace(message))),
                        )
                    })
                    .collect(),
            )
        });
        let groups: Vec<_> = selection
            .into_iter()
            .chain(
                self.listed_groups()
                    .into_iter()
                    .map(|group| group.map(pick)),
            )
            .collect();
        let (field, rows) = self.gallery_search();
        let body = rows.unwrap_or_else(|| icara::tool_gallery(&groups));
        let body = container(body).id(icara::TOOLS);
        let close = |style: fn(&iced::Theme) -> container::Style| {
            icara::backdrop(
                container(space()).width(Fill).height(Fill).style(style),
                Message::GalleryPressed,
            )
        };
        if page.small() {
            let sheet = icara::Dialog::new("All tools", body)
                .pinned(field)
                .full_sheet(page.window.height * SHEET_HEIGHT);
            return Some(
                stack![
                    close(icara::floating::scrim_style),
                    column![
                        space().height(Fill),
                        shield(closes(keep_focus(popover(sheet))))
                    ],
                ]
                .into(),
            );
        }
        let window = page.window;
        let max_height = match at {
            Gallery::Toolbar => window.height - page.top() - FLOAT_MARGIN,
            Gallery::Suggestions => window.height - page.top() - bar_top,
        } - 48.0;
        let panel = shield(closes(keep_focus(popover(
            icara::panel(
                "All tools",
                column![
                    field,
                    container(icara::scrollable(container(body).padding(iced::Padding {
                        right: 10.0,
                        ..iced::Padding::ZERO
                    })))
                    .max_height(max_height.max(120.0)),
                ]
                .spacing(8),
            )
            .width(PANEL_WIDTH.min(2.0f32.mul_add(-FLOAT_MARGIN, window.width))),
        ))));
        let placed = match at {
            Gallery::Toolbar => container(panel).align_right(Fill).padding(iced::Padding {
                top: page.top(),
                right: FLOAT_MARGIN,
                ..iced::Padding::ZERO
            }),
            Gallery::Suggestions => {
                container(panel)
                    .center_x(Fill)
                    .align_bottom(Fill)
                    .padding(iced::Padding {
                        bottom: bar_top,
                        ..iced::Padding::ZERO
                    })
            }
        };
        Some(stack![close(|_| container::Style::default()), placed].into())
    }
}

impl App {
    /// A press beside the open gallery: on the toolbar's Search button it moves into the gallery's
    /// field, elsewhere it closes the gallery.
    pub(crate) fn gallery_pressed(at: iced::Point) -> iced::Task<Message> {
        iced::advanced::widget::operate(BoundsOf(crate::toolbar::SEARCH_BUTTON_ID.into(), None))
            .map(move |search| {
                if search.is_some_and(|bounds| bounds.contains(at)) {
                    Message::ToolSearch(ToolSearchMessage::Open)
                } else {
                    Message::Gallery(None)
                }
            })
    }
}

/// The gallery as an area the keyboard's ring moves in with the arrow keys.
fn popover<'a>(content: impl Into<iced::Element<'a, Message>>) -> iced::Element<'a, Message> {
    icara::focus::area(content, icara::focus::Area::Popover, 0)
}

/// Finds where the container with this id lies.
struct BoundsOf(iced::widget::Id, Option<iced::Rectangle>);

impl Operation<Option<iced::Rectangle>> for BoundsOf {
    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&self.0) {
            self.1 = Some(bounds);
        }
    }

    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<iced::Rectangle>>)) {
        operate(self);
    }

    fn finish(&self) -> Outcome<Option<iced::Rectangle>> {
        Outcome::Some(self.1)
    }
}

/// `content` sending `Message::Gallery(None)` on Esc, also from its field.
fn closes<'a>(content: impl Into<iced::Element<'a, Message>>) -> iced::Element<'a, Message> {
    icara::on_escape(content, Message::Gallery(None))
}

/// `content` giving the focus back to the gallery's field after a press in it took it.
fn keep_focus<'a>(content: impl Into<iced::Element<'a, Message>>) -> iced::Element<'a, Message> {
    icara::keep_focus(
        content,
        crate::tool_search::FIELD_ID,
        Message::ToolSearch(ToolSearchMessage::Focus),
    )
}
