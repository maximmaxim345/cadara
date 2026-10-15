//! The header: tab bar, Document group and the step-creation toolbar.

use crate::part::design_panel::MenuTarget;
use crate::{App, Message};

impl App {
    /// Tab bar plus the toolbar groups floating along the top edge.
    pub(crate) fn header(&self) -> iced::Element<'_, Message> {
        let groups = self.toolbar_groups();
        let band = icara::toolbar_band(&groups, |group, at| {
            Message::OpenMenu(MenuTarget::Toolbar(group), at)
        });
        icara::tab_strip(
            self.tab_bar(),
            iced::widget::container(band)
                .width(iced::Length::Fill)
                .padding(8)
                .style(icara::theme::header_band_style),
        )
    }
}
