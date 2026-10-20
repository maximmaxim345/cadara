//! The document tab: the viewport with the shell's header and title box and
//! the workspace's panels and dialogs floating above it.

use crate::workspaces::WorkspaceMessage;
use crate::{App, Message, PANEL_TOP};

/// Gap between the suggestion bar and the bottom of the viewport.
pub const SUGGESTION_BAR_GAP: f32 = 16.0;

impl App {
    /// The document tab: the viewport under the shell's and the workspace's layers.
    pub(crate) fn document_page(&self) -> iced::Element<'_, Message> {
        use icara::shield;
        use iced::widget::{container, stack};
        use iced::Length::Fill;

        let (Some(tab), Some((workspace, show))) = (self.tab(), self.shown_workspace()) else {
            return iced::widget::space().into();
        };
        let viewport_shader = iced::widget::shader(tab.viewport.program(Message::ViewportChanged))
            .width(Fill)
            .height(Fill);
        let panels = workspace.panels(show);
        let title_entries = panels
            .title_menu
            .into_iter()
            .map(|item| item.map(&|m| Message::MenuPick(Box::new(Message::Workspace(m)))))
            .collect();
        // Every floating layer is shielded: presses and wheel scrolls on
        // panels, headers, and disabled buttons never reach the viewport.
        let below = panels.annotations.into_iter().map(map).chain([container(
            panels
                .empty_state
                .map(|empty| container(map(empty)).center(Fill)),
        )
        .into()]);
        // The covers of a dialog framing the scene beside it take the measured sizes.
        let measured = |element, resized: fn(iced::Size) -> Message| {
            iced::widget::sensor(element)
                .key(tab.data)
                .on_show(resized)
                .on_resize(resized)
        };
        let bar_shown = !panels.suggestions.is_empty();
        let notice_bottom = if bar_shown {
            crate::view_frame::SUGGESTION_BAR_SPACE
        } else {
            SUGGESTION_BAR_GAP
        };
        let suggestions = bar_shown.then(|| {
            let bar = icara::suggestion_bar(
                panels.selection,
                panels.suggestions.into_iter().map(|suggestion| {
                    (
                        suggestion.icon,
                        suggestion.label,
                        Message::Workspace(suggestion.message),
                    )
                }),
            );
            container(shield(bar))
                .align_bottom(Fill)
                .center_x(Fill)
                .padding(iced::Padding {
                    bottom: SUGGESTION_BAR_GAP,
                    ..iced::Padding::ZERO
                })
                .into()
        });
        let shell: [Option<iced::Element<'_, Message>>; 4] = [
            Some(measured(shield(self.header()), Message::HeaderResized).into()),
            Some(
                container(measured(
                    shield(
                        iced::widget::Column::with_children(
                            std::iter::once(self.doc_title())
                                .chain(panels.side.into_iter().map(map)),
                        )
                        .spacing(10)
                        .width(crate::SIDE_PANEL_WIDTH),
                    ),
                    Message::ColumnResized,
                ))
                .padding(iced::Padding {
                    top: PANEL_TOP,
                    left: crate::COLUMN_MARGIN,
                    right: 0.0,
                    bottom: crate::COLUMN_MARGIN,
                })
                .into(),
            ),
            suggestions,
            self.file_error_banner()
                .or_else(|| self.undo_notice_banner(notice_bottom)),
        ];
        let dialog = panels.dialog.map(dialog_layer);
        let above: [Option<iced::Element<'_, Message>>; 2] =
            [self.menu_layer(title_entries), self.close_tab_dialog()];
        // A hidden layer keeps its slot, so showing or hiding it never resets the layers above.
        below
            .chain(shell.into_iter().map(|layer| container(layer).into()))
            .chain([container(dialog).into()])
            .chain(panels.overlays.into_iter().map(map))
            .chain(above.into_iter().map(|layer| container(layer).into()))
            .fold(stack![viewport_shader], iced::widget::Stack::push)
            .into()
    }
}

fn map(element: iced::Element<'_, WorkspaceMessage>) -> iced::Element<'_, Message> {
    element.map(Message::Workspace)
}

/// The open dialog beside the left column, measured for the workspace that asked for its size.
fn dialog_layer(dialog: workspace::Dialog<'_, WorkspaceMessage>) -> iced::Element<'_, Message> {
    let placed = icara::shield(
        dialog
            .content
            .map(Message::Workspace)
            .floating(crate::DIALOG_WIDTH),
    );
    let placed: iced::Element<'_, Message> = match dialog.resized {
        Some(resized) => {
            let resized = std::rc::Rc::new(resized);
            let shown = std::rc::Rc::clone(&resized);
            iced::widget::sensor(placed)
                .key(dialog.key)
                .on_show(move |size| Message::Workspace(shown(size)))
                .on_resize(move |size| Message::Workspace(resized(size)))
                .into()
        }
        None => placed,
    };
    iced::widget::container(placed)
        .padding(iced::Padding {
            top: PANEL_TOP,
            left: crate::DIALOG_LEFT,
            right: 0.0,
            bottom: crate::COLUMN_MARGIN,
        })
        .into()
}
