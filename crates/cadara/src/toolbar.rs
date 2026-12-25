//! The header: tab bar, the history group and the workspace's toolbar groups.

use crate::layout::{Gallery, SizeClass, STRIP_GAP};
use crate::tabs::ShellMenu;
use crate::tool_search::ToolSearchMessage;
use crate::{App, Message};
use icara::focus::Part;
use icara::{Tool, ToolGroup};
use iced::widget::{container, row};
use workspace_kit::view_frame::FLOAT_MARGIN;

/// Gap between the toolbar and the Search and `All tools` buttons at its end.
const TOOLBAR_SPACING: f32 = 10.0;
/// What 3D print does and Export doesn't.
const PRINT_TIP: &str =
    "Lays parts flat for a 3D printer and hands them to your slicer. Export saves files as modeled.";
pub const SEARCH_BUTTON_ID: &str = "tool-search-button";

impl App {
    /// The tab bar over the toolbar groups along the top edge, the groups alone without tabs.
    /// Only Undo and Redo take presses while `history_only`.
    pub(crate) fn header(&self, history_only: bool) -> iced::Element<'_, Message> {
        let page = self.page();
        let on_open = |dropdown, at| Message::OpenMenu(ShellMenu::Toolbar(dropdown), at);
        let mut groups = self.toolbar_groups(false);
        if history_only {
            for tool in groups.iter_mut().flat_map(|group| &mut group.tools) {
                tool.inert = true;
                if matches!(tool.on_press, Some(Message::Undo | Message::Redo)) {
                    tool.inert = false;
                } else {
                    tool.on_press = None;
                }
            }
        }
        let search = container(icara::search_tools_button(
            crate::tool_search::SEARCH_TIP,
            Message::ToolSearch(ToolSearchMessage::Open),
        ))
        .id(SEARCH_BUTTON_ID);
        let end: iced::Element<'_, Message> = if page.class == SizeClass::Wide {
            search.into()
        } else {
            let open = self.gallery == Some(Gallery::Toolbar);
            let all_tools = icara::all_tools_button(
                open,
                Message::Gallery((!open).then_some(Gallery::Toolbar)),
            );
            row![search, all_tools].spacing(TOOLBAR_SPACING).into()
        };
        let band =
            icara::scrolling_toolbar(&groups, icara::waiting_panel(end, history_only), on_open);
        let band = self.page_part(Part::Toolbar, band);
        let band = container(band)
            .width(iced::Length::Fill)
            .padding(8)
            .style(icara::theme::header_band_style);
        let tabs = || container(self.tab_bar()).id(icara::NO_CONTROL);
        if page.tabs() && history_only {
            icara::tab_strip(icara::inert(tabs()), band)
        } else if page.tabs() {
            icara::tab_strip(self.page_part(Part::Tabs, tabs()), band)
        } else {
            band.into()
        }
    }

    /// The groups the gallery and the tool search list: all of them, in History only the
    /// tools and search entries it allows.
    pub(crate) fn listed_groups(&self) -> Vec<ToolGroup<Message>> {
        let groups = self.toolbar_groups(true);
        if self.shown_history().is_none() {
            return groups;
        }
        groups
            .into_iter()
            .filter_map(|mut group| {
                group.tools.retain(|tool| tool.on_press.is_some());
                for tool in &mut group.tools {
                    (tool.search_entries).retain(|entry| entry.on_press.is_some());
                }
                (!group.tools.is_empty()).then_some(group)
            })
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
        let primary = workspace_kit::modifiers::primary_name();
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
                history.undo_tip.or(Some("Nothing to undo")),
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
                history.redo_tip.or(Some("Nothing to redo")),
            ),
        ];
        if let Some(export) = history.export.filter(|_| gallery || !self.page().small()) {
            tools.push(
                Tool::new(
                    icara::Icon::Export,
                    "Export",
                    false,
                    history
                        .export_tip
                        .is_none()
                        .then_some(Message::Workspace(export)),
                )
                .search_names(&["step", "stl", "3mf", "obj", "save as", "download"])
                .tip(history.export_tip),
            );
        }
        if let Some(print) = history.print.filter(|_| gallery || !self.page().small()) {
            tools.push(
                Tool::new(
                    icara::Icon::Print,
                    "3D print",
                    false,
                    history
                        .print_tip
                        .is_none()
                        .then_some(Message::Workspace(print)),
                )
                .search_names(&["printer", "slicer", "3mf", "plate"])
                .tip(history.print_tip.or(Some(PRINT_TIP))),
            );
        }
        std::iter::once(ToolGroup::new(history.label, tools).narrows_last())
            .chain(
                workspace
                    .toolbar(show)
                    .into_iter()
                    .map(|group| group.map(Message::Workspace)),
            )
            .collect()
    }

    /// The open title, toolbar or tool `strip` menu as a full-window layer, the title menu with
    /// the workspace's `title_entries`, the strip's opening upward.
    pub(crate) fn menu_layer(
        &self,
        title_entries: Vec<icara::MenuItem<Message>>,
        strip: &[Tool<Message>],
    ) -> Option<iced::Element<'_, Message>> {
        let tab = self.tab()?;
        let (target, position) = tab.menu?;
        let items = match target {
            ShellMenu::Title => self.title_menu_items(title_entries),
            ShellMenu::Toolbar(icara::Dropdown::Variants { group, tool }) => self
                .toolbar_groups(false)
                .get(group)?
                .tools
                .get(tool)?
                .variants
                .iter()
                .map(|item| item.clone().map(&|m| Message::MenuPick(Box::new(m))))
                .collect(),
            ShellMenu::Strip(tool) => strip
                .get(tool)?
                .variants
                .iter()
                .map(|item| item.clone().map(&|m| Message::MenuPick(Box::new(m))))
                .collect(),
        };
        let window = tab.viewport.bounds();
        let height = icara::menu::menu_height(&items);
        let (position, margin) = match target {
            ShellMenu::Strip(_) => (
                iced::Point::new(position.x, position.y - STRIP_GAP - height),
                FLOAT_MARGIN,
            ),
            _ => (position, 0.0),
        };
        let position = iced::Point::new(
            position.x.clamp(
                margin,
                (window.width - icara::menu::MENU_WIDTH - margin).max(margin),
            ),
            position
                .y
                .clamp(margin, (window.height - height - margin).max(margin)),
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
