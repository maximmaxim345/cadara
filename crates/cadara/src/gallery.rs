//! The tool gallery: every toolbar group with every tool, behind `All tools` and the suggestion bar's `More`.

use crate::layout::{Gallery, Page, FLOAT_MARGIN};
use crate::{App, Message};
use icara::shield;
use iced::widget::{column, container, mouse_area, scrollable, space, stack};
use iced::Length::Fill;

/// Width of the gallery panel on Wide and Medium.
const PANEL_WIDTH: f32 = 520.0;
/// Part of the window the gallery sheet takes at most on Compact and Phone.
const SHEET_HEIGHT: f32 = 0.6;

impl App {
    /// The open tool gallery, a bottom sheet on Compact and Phone, else a
    /// panel under `All tools` or `bar_top` above the bottom, over the suggestion bar.
    pub(crate) fn gallery_layer(
        &self,
        page: Page,
        bar_top: f32,
    ) -> Option<iced::Element<'_, Message>> {
        let at = self.gallery?;
        let groups: Vec<_> = self
            .toolbar_groups(true)
            .into_iter()
            .map(|group| group.map(|message| Message::GalleryPick(Box::new(message))))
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
                .full_sheet(page.window.height * SHEET_HEIGHT);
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
