//! The tool gallery: every toolbar group with every tool, behind `All tools` and the suggestion bar's `More`.

use crate::layout::{Gallery, Page, FLOAT_MARGIN};
use crate::workspaces::WorkspaceMessage;
use crate::{App, Message};
use icara::shield;
use iced::widget::{column, container, mouse_area, scrollable, space, stack};
use iced::Length::Fill;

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
                self.toolbar_groups(true)
                    .into_iter()
                    .map(|group| group.map(pick)),
            )
            .collect();
        let tiles = icara::tool_gallery(&groups);
        let close = |style: fn(&iced::Theme) -> container::Style| {
            shield(
                mouse_area(container(space()).width(Fill).height(Fill).style(style))
                    .on_press(Message::Gallery(None)),
            )
        };
        if page.small() {
            let sheet = icara::Dialog::new("All tools", tiles)
                .full_sheet(page.window.height * SHEET_HEIGHT, None);
            return Some(
                stack![
                    close(icara::floating::scrim_style),
                    column![space().height(Fill), shield(sheet)],
                ]
                .into(),
            );
        }
        let window = page.window;
        let max_height = match at {
            Gallery::Toolbar => window.height - page.top() - FLOAT_MARGIN,
            Gallery::Suggestions => window.height - page.top() - bar_top,
        } - 48.0;
        let panel = shield(
            icara::panel(
                "All tools",
                container(scrollable(container(tiles).padding(iced::Padding {
                    right: 10.0,
                    ..iced::Padding::ZERO
                })))
                .max_height(max_height.max(120.0)),
            )
            .width(PANEL_WIDTH.min(2.0f32.mul_add(-FLOAT_MARGIN, window.width))),
        );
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
