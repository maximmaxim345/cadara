//! The document tab: the viewport with the shell's header and title box and
//! the workspace's panels and dialogs floating above it.

use crate::layout::{Page, SheetMessage, SizeClass, FLOAT_MARGIN};
use crate::workspaces::WorkspaceMessage;
use crate::{App, Message, PANEL_TOP};
use icara::floating::FLOATING_HEIGHT;
use icara::shield;
use iced::widget::{column, container, row, space};
use iced::Length::Fill;

/// Inset of the panel button inside the title box, which the floating one keeps.
const TITLE_INSET: f32 = 4.0;
/// Gap between the suggestion bar and the bottom of the viewport.
pub const SUGGESTION_BAR_GAP: f32 = 16.0;

impl App {
    /// The document tab: the viewport under the shell's and the workspace's layers.
    pub(crate) fn document_page(&self) -> iced::Element<'_, Message> {
        use iced::widget::stack;

        let (Some(tab), Some((workspace, show))) = (self.tab(), self.shown_workspace()) else {
            return iced::widget::space().into();
        };
        let page = self.page();
        let viewport_shader = iced::widget::shader(tab.viewport.program(Message::ViewportChanged))
            .width(Fill)
            .height(Fill);
        let panels = workspace.panels(show);
        let history = workspace.history(show);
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
        } + page.layout().bottom;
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
                    bottom: SUGGESTION_BAR_GAP + page.layout().bottom,
                    ..iced::Padding::ZERO
                })
                .into()
        });
        let (column_layer, drawer) = self.side_layers(
            page,
            tab.data,
            panels.side.into_iter().map(map).collect(),
            &history,
        );
        let shell: [Option<iced::Element<'_, Message>>; 4] = [
            page.header()
                .then(|| measured(shield(self.header()), Message::HeaderResized).into()),
            column_layer,
            suggestions,
            self.file_error_banner()
                .or_else(|| self.undo_notice_banner(notice_bottom)),
        ];
        let floating = (page.small() && !page.panels && panels.dialog.is_none())
            .then(|| self.floating_buttons(page, &history));
        let dialog = panels
            .dialog
            .map(|dialog| self.dialog_layer(page, dialog, &history));
        let switcher_left = if page.dims() {
            page.drawer_width() + FLOAT_MARGIN
        } else {
            FLOAT_MARGIN
        };
        let above: [Option<iced::Element<'_, Message>>; 3] = [
            self.menu_layer(title_entries),
            self.switcher_list(switcher_left, FLOAT_MARGIN + FLOATING_HEIGHT + 8.0),
            self.close_tab_dialog(),
        ];
        // A hidden layer keeps its slot, so showing or hiding it never resets the layers above.
        below
            .chain(shell.into_iter().map(|layer| container(layer).into()))
            .chain([
                container(panels.view_controls.map(map)).into(),
                container(dialog).into(),
                container(floating).into(),
            ])
            .chain([container(drawer).into()])
            .chain(panels.overlays.into_iter().map(map))
            .chain(above.into_iter().map(|layer| container(layer).into()))
            .fold(stack![viewport_shader], iced::widget::Stack::push)
            .into()
    }
}

impl App {
    /// The side panels under the title box as the left column, or the
    /// floating panel button while they hide, else as a drawer on Compact and Phone.
    fn side_layers<'a>(
        &'a self,
        page: Page,
        data: project::DataId,
        side: Vec<iced::Element<'a, Message>>,
        history: &workspace::History<WorkspaceMessage>,
    ) -> (
        Option<iced::Element<'a, Message>>,
        Option<iced::Element<'a, Message>>,
    ) {
        let side = column(std::iter::once(self.doc_title()).chain(side)).spacing(10);
        if page.small() {
            let drawer = page
                .panels
                .then(|| drawer(page, side.into(), self.floating_buttons(page, history)));
            return (None, drawer);
        }
        let layer = if page.panels {
            container(
                iced::widget::sensor(shield(side.width(crate::SIDE_PANEL_WIDTH)))
                    .key(data)
                    .on_show(Message::ColumnResized)
                    .on_resize(Message::ColumnResized),
            )
            .padding(iced::Padding {
                top: PANEL_TOP,
                left: crate::COLUMN_MARGIN,
                right: 0.0,
                bottom: crate::COLUMN_MARGIN,
            })
        } else {
            container(shield(icara::panel_button(
                false,
                icara::PanelButton::Floating,
                Message::TogglePanels,
            )))
            .padding(iced::Padding {
                top: PANEL_TOP + TITLE_INSET,
                left: crate::COLUMN_MARGIN + TITLE_INSET,
                right: 0.0,
                bottom: 0.0,
            })
        };
        (Some(layer.into()), None)
    }
}

fn map(element: iced::Element<'_, WorkspaceMessage>) -> iced::Element<'_, Message> {
    element.map(Message::Workspace)
}

/// The side panels as a drawer along the left edge over the dimmed view, with the floating buttons at its right edge.
fn drawer<'a>(
    page: Page,
    side: iced::Element<'a, Message>,
    buttons: iced::Element<'a, Message>,
) -> iced::Element<'a, Message> {
    let top = if page.header() {
        page.top() - FLOAT_MARGIN
    } else {
        0.0
    };
    let below_header = iced::Padding {
        top,
        ..iced::Padding::ZERO
    };
    let scrim = shield(
        iced::widget::mouse_area(
            container(space())
                .width(Fill)
                .height(Fill)
                .style(icara::floating::scrim_style),
        )
        .on_press(Message::CloseDrawer),
    );
    let panels = shield(
        container(iced::widget::scrollable(
            container(side).padding(FLOAT_MARGIN),
        ))
        .style(icara::floating::drawer_style)
        .width(page.drawer_width())
        .height(Fill),
    );
    iced::widget::stack![
        container(scrim).padding(below_header),
        container(panels).padding(below_header),
        container(buttons).padding(iced::Padding {
            left: page.drawer_width() - FLOAT_MARGIN / 2.0,
            ..below_header
        }),
    ]
    .into()
}

impl App {
    /// The panel button and the document switcher at the bottom left, on
    /// Phone Undo and Redo at the bottom right. A phone held upright shows
    /// only the panel button while the drawer is open.
    fn floating_buttons(
        &self,
        page: Page,
        history: &workspace::History<WorkspaceMessage>,
    ) -> iced::Element<'_, Message> {
        container(self.floating_row(page, history))
            .align_bottom(Fill)
            .padding(FLOAT_MARGIN)
            .into()
    }

    /// The row of [`App::floating_buttons`] spanning the width it gets.
    fn floating_row(
        &self,
        page: Page,
        history: &workspace::History<WorkspaceMessage>,
    ) -> iced::widget::Row<'_, Message> {
        let upright_drawer = page.class == SizeClass::Phone && !page.landscape && page.panels;
        let left = row![shield(icara::panel_button(
            page.panels,
            icara::PanelButton::Round,
            Message::TogglePanels,
        ))]
        .push((!upright_drawer).then(|| shield(self.switcher_button())))
        .spacing(8);
        let history = (page.class == SizeClass::Phone && !upright_drawer).then(|| {
            let button = |glyph, enabled: bool, message| {
                shield(icara::floating_button(
                    icara::icon(glyph, 20.0, icara::theme::INK),
                    false,
                    enabled.then_some(message),
                ))
            };
            row![
                button(icara::Icon::Undo, history.can_undo, Message::Undo),
                button(icara::Icon::Redo, history.can_redo, Message::Redo),
            ]
            .spacing(8)
        });
        row![left, space().width(Fill)]
            .push(history)
            .align_y(iced::Alignment::End)
    }

    /// The open dialog where the layout puts it, measured for the workspace
    /// that asked for its size. A sheet carries the floating buttons on its edge.
    fn dialog_layer<'a>(
        &'a self,
        page: Page,
        dialog: workspace::Dialog<'a, WorkspaceMessage>,
        history: &workspace::History<WorkspaceMessage>,
    ) -> iced::Element<'a, Message> {
        let content = dialog.content.map(Message::Workspace);
        let placed = match page.layout().dialog {
            workspace::DialogPlace::Float { width, .. } => content.floating(width),
            workspace::DialogPlace::Bottom => content.bottom_sheet(
                icara::SheetHeight {
                    inputs: self.sheet.inputs(page),
                    full: self.sheet.full,
                    more: self.sheet.more(page),
                    on_toggle: Message::Sheet(SheetMessage::Toggle),
                },
                |height| Message::Sheet(SheetMessage::Measured(height)),
                |dy| Message::Sheet(SheetMessage::Drag(dy)),
                |dy| Message::Sheet(SheetMessage::Release(dy)),
            ),
            workspace::DialogPlace::Side { width } => content.side_sheet(width),
        };
        let placed = shield(placed);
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
        let placed = iced::widget::sensor(placed)
            .key(dialog.key)
            .on_show(|_| Message::DialogShown);
        match page.layout().dialog {
            workspace::DialogPlace::Float { at, .. } => container(placed)
                .padding(iced::Padding {
                    top: at.y,
                    left: at.x,
                    right: 0.0,
                    bottom: crate::COLUMN_MARGIN,
                })
                .into(),
            workspace::DialogPlace::Bottom => column![
                space().height(Fill),
                container(self.floating_row(page, history)).padding(FLOAT_MARGIN),
                placed,
            ]
            .into(),
            workspace::DialogPlace::Side { .. } => row![
                placed,
                container(self.floating_row(page, history))
                    .align_bottom(Fill)
                    .padding(FLOAT_MARGIN),
            ]
            .into(),
        }
    }
}
