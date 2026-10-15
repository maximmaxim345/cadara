//! The document tab: the viewport with the shell's header and title box and
//! the workspace's panels and dialogs floating above it.

use crate::workspaces::WorkspaceMessage;
use crate::{App, Message, PANEL_TOP};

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
        let shell: [Option<iced::Element<'_, Message>>; 3] = [
            Some(shield(self.header())),
            Some(
                container(shield(
                    iced::widget::Column::with_children(
                        std::iter::once(self.doc_title()).chain(panels.side.into_iter().map(map)),
                    )
                    .spacing(10)
                    .width(crate::SIDE_PANEL_WIDTH),
                ))
                .padding(iced::Padding {
                    top: PANEL_TOP,
                    left: crate::COLUMN_MARGIN,
                    right: 0.0,
                    bottom: crate::COLUMN_MARGIN,
                })
                .into(),
            ),
            self.file_error_banner(),
        ];
        let above: [Option<iced::Element<'_, Message>>; 2] =
            [self.menu_layer(title_entries), self.close_tab_dialog()];
        // A hidden layer keeps its slot, so showing or hiding it never resets the layers above.
        below
            .chain(shell.into_iter().map(|layer| container(layer).into()))
            .chain(panels.overlays.into_iter().map(map))
            .chain(above.into_iter().map(|layer| container(layer).into()))
            .fold(stack![viewport_shader], iced::widget::Stack::push)
            .into()
    }
}

fn map(element: iced::Element<'_, WorkspaceMessage>) -> iced::Element<'_, Message> {
    element.map(Message::Workspace)
}
