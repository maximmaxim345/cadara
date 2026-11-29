//! The header: tab bar, the history group and the workspace's toolbar groups.

use crate::layout::{Gallery, SizeClass};
use crate::tabs::ShellMenu;
use crate::{App, Message};
use icara::{Tool, ToolGroup};

impl App {
    /// The tab bar over the toolbar groups along the top edge, the groups alone without tabs.
    pub(crate) fn header(&self) -> iced::Element<'_, Message> {
        let page = self.page();
        let on_open = |dropdown, at| Message::OpenMenu(ShellMenu::Toolbar(dropdown), at);
        let groups = self.shown_groups();
        let band = if page.class == SizeClass::Wide {
            icara::toolbar_band(&groups, on_open)
        } else {
            let open = self.gallery == Some(Gallery::Toolbar);
            icara::scrolling_toolbar(
                &groups,
                icara::all_tools_button(
                    open,
                    Message::Gallery((!open).then_some(Gallery::Toolbar)),
                ),
                on_open,
            )
        };
        let band = iced::widget::container(band)
            .width(iced::Length::Fill)
            .padding(8)
            .style(icara::theme::header_band_style);
        if page.tabs() {
            icara::tab_strip(self.tab_bar(), band)
        } else {
            band.into()
        }
    }

    /// The groups the header shows, on Compact and Phone windows unpinned ones without the tools that can't run.
    pub(crate) fn shown_groups(&self) -> Vec<ToolGroup<Message>> {
        let groups = self.toolbar_groups(false);
        if self.page().class == SizeClass::Wide {
            return groups;
        }
        groups
            .into_iter()
            .map(|mut group| {
                if !group.pinned {
                    group.tools.retain(|tool| tool.fit != icara::Fit::Invalid);
                }
                group
            })
            .filter(|group| !group.tools.is_empty())
            .collect()
    }

    /// The history group, then the groups of the workspace on screen.
    pub(crate) fn toolbar_groups(&self, gallery: bool) -> Vec<ToolGroup<Message>> {
        let Some((workspace, show)) = self.shown_workspace() else {
            return Vec::new();
        };
        let history = workspace.history(show);
        let tool = |glyph, label, shortcut: String, message, enabled: bool, tip: Option<&str>| {
            Tool::new(glyph, label, false, enabled.then_some(message)).tip(if gallery {
                tip.filter(|_| !enabled).map(String::from)
            } else {
                Some(tip.filter(|_| !enabled).map_or(shortcut, String::from))
            })
        };
        let primary = crate::keys::primary_name();
        let named = |verb: &str, name: Option<&String>| {
            name.map_or_else(|| verb.into(), |name| format!("{verb} {name}"))
        };
        let mut tools = vec![
            tool(
                icara::Icon::Undo,
                "Undo",
                format!(
                    "{} ({primary}+Z)",
                    named("Undo", history.undo_name.as_ref())
                ),
                Message::Undo,
                history.can_undo,
                history.undo_tip,
            ),
            tool(
                icara::Icon::Redo,
                "Redo",
                format!(
                    "{} ({primary}+Y)",
                    named("Redo", history.redo_name.as_ref())
                ),
                Message::Redo,
                history.can_redo,
                history.redo_tip,
            ),
        ];
        if let Some(export) = history.export.filter(|_| gallery || !self.page().small()) {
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
            ShellMenu::Toolbar(icara::Dropdown::Group(group)) => self
                .shown_groups()
                .get(group)?
                .menu_items(|m| Message::MenuPick(Box::new(m))),
            ShellMenu::Toolbar(icara::Dropdown::Variants { group, tool }) => self
                .shown_groups()
                .get(group)?
                .tools
                .get(tool)?
                .variants
                .iter()
                .map(|item| item.clone().map(&|m| Message::MenuPick(Box::new(m))))
                .collect(),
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
