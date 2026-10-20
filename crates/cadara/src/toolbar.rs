//! The header: tab bar, the history group and the workspace's toolbar groups.

use crate::tabs::ShellMenu;
use crate::{App, Message};
use icara::{Tool, ToolGroup};

impl App {
    /// The tab bar over the toolbar groups along the top edge, the groups alone without tabs.
    pub(crate) fn header(&self) -> iced::Element<'_, Message> {
        let groups = self.toolbar_groups();
        let band = icara::toolbar_band(&groups, |group, at| {
            Message::OpenMenu(ShellMenu::Toolbar(group), at)
        });
        let band = iced::widget::container(band)
            .width(iced::Length::Fill)
            .padding(8)
            .style(icara::theme::header_band_style);
        if self.page().tabs() {
            icara::tab_strip(self.tab_bar(), band)
        } else {
            band.into()
        }
    }

    /// The history group with Undo, Redo and Export (no Export on Compact and Phone), then the groups of the workspace on screen.
    pub(crate) fn toolbar_groups(&self) -> Vec<ToolGroup<Message>> {
        let Some((workspace, show)) = self.shown_workspace() else {
            return Vec::new();
        };
        let history = workspace.history(show);
        let tool = |glyph, label, shortcut, message, enabled: bool, tip: Option<&str>| {
            Tool::new(glyph, label, false, enabled.then_some(message))
                .tip(Some(tip.filter(|_| !enabled).unwrap_or(shortcut)))
        };
        let mut tools = vec![
            tool(
                icara::Icon::Undo,
                "Undo",
                "Undo (Ctrl+Z)",
                Message::Undo,
                history.can_undo,
                history.undo_tip,
            ),
            tool(
                icara::Icon::Redo,
                "Redo",
                "Redo (Ctrl+Y)",
                Message::Redo,
                history.can_redo,
                history.redo_tip,
            ),
        ];
        if let Some(export) = history.export.filter(|_| !self.page().small()) {
            tools.push(Tool::new(
                icara::Icon::Export,
                "Export",
                false,
                Some(Message::Workspace(export)),
            ));
        }
        std::iter::once(ToolGroup::new(history.label, tools).pinned())
            .chain(
                workspace
                    .toolbar(show)
                    .into_iter()
                    .map(|group| group.map(Message::Workspace)),
            )
            .collect()
    }

    /// The open title or toolbar menu as a full-window layer, the title menu with the workspace's `title_entries`.
    pub(crate) fn menu_layer(
        &self,
        title_entries: Vec<icara::MenuItem<Message>>,
    ) -> Option<iced::Element<'_, Message>> {
        let tab = self.tab()?;
        let (target, position) = tab.menu?;
        let items = match target {
            ShellMenu::Title => self.title_menu_items(title_entries),
            ShellMenu::Toolbar(group) => self
                .toolbar_groups()
                .get(group)?
                .menu_items(|m| Message::MenuPick(Box::new(m))),
        };
        let window = tab.viewport.bounds();
        let height = icara::menu::menu_height(&items);
        let position = iced::Point::new(
            position
                .x
                .clamp(0.0, (window.width - icara::menu::MENU_WIDTH).max(0.0)),
            position.y.clamp(0.0, (window.height - height).max(0.0)),
        );
        Some(icara::context_menu(
            position,
            &items,
            self.menu_submenu,
            Message::HoverMenu,
            Message::CloseMenu,
        ))
    }
}
