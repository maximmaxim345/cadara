//! The header: tab bar, the history group and the workspace's toolbar groups.

use crate::history_mode::HistoryMessage;
use crate::layout::{Gallery, SizeClass, STRIP_GAP};
use crate::settings::{words, SettingsMessage};
use crate::tabs::ShellMenu;
use crate::tool_search::ToolSearchMessage;
use crate::{App, Message};
use icara::focus::Part;
use icara::{Tool, ToolGroup};
use iced::widget::{container, row};
use workspace_kit::view_frame::FLOAT_MARGIN;

/// Gap between the toolbar and the Search and `All tools` buttons at its end.
const TOOLBAR_SPACING: f32 = 10.0;
/// Least height the branch menu takes, over its button where there is no room above it.
const LEAST_MENU: f32 = 220.0;
pub const SEARCH_BUTTON_ID: &str = "tool-search-button";

/// What Export does, for its tip.
const EXPORT: icara::ToolHelp = icara::ToolHelp {
    frames: &[],
    text: "Saves a file to use outside of CADara, like a PDF of a drawing, or a model \
           for a 3D printer or another CAD program.",
};
/// What 3D print does and Export doesn't, for its tip.
const PRINT: icara::ToolHelp = icara::ToolHelp {
    frames: &[],
    text: if cfg!(target_arch = "wasm32") {
        "Lays parts flat for a 3D printer and downloads them for your slicer, the program \
         that gets them ready to print. Export saves files as modeled."
    } else {
        "Lays parts flat for a 3D printer and hands them to your slicer, the program \
         that gets them ready to print. Export saves files as modeled."
    },
};

/// What History does, for its tip.
const HISTORY: icara::ToolHelp = icara::ToolHelp {
    frames: &[],
    text: "Shows how this document came to be. Look at any earlier state, measure or export it, \
           or start a branch from there.",
};
/// What App settings does, for its tip.
const SETTINGS: icara::ToolHelp = icara::ToolHelp {
    frames: &[],
    text:
        "Holds the unit of new documents, how scrolling moves the view, your name and the slicer.",
};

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
            crate::goals::texts().search_tip.as_str(),
            Message::ToolSearch(ToolSearchMessage::Open),
        ))
        .id(SEARCH_BUTTON_ID);
        // In History the toolbar holds every tool there is.
        let end: iced::Element<'_, Message> = if page.class == SizeClass::Wide || page.history {
            search.into()
        } else {
            let open = self.gallery == Some(Gallery::Toolbar);
            let all_tools = icara::all_tools_button(
                open,
                Message::Gallery((!open).then_some(Gallery::Toolbar)),
            );
            row![search, all_tools].spacing(TOOLBAR_SPACING).into()
        };
        let band = icara::fitting_toolbar(groups, icara::waiting_panel(end, history_only), on_open);
        let band = self.page_part(Part::Toolbar, band);
        let band = container(band)
            .id(icara::TOOLS)
            .width(iced::Length::Fill)
            .padding(8)
            .style(icara::theme::header_band_style);
        if page.tabs() && history_only {
            icara::tab_strip(icara::inert(self.tab_bar()), band)
        } else if page.tabs() {
            icara::tab_strip(self.page_part(Part::Tabs, self.tab_bar()), band)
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

    /// The history group, then the groups of the workspace on screen, with the tools only the
    /// `gallery` lists for it. In History only the tools that work there.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn toolbar_groups(&self, gallery: bool) -> Vec<ToolGroup<Message>> {
        let Some((workspace, show)) = self.shown_workspace() else {
            return Vec::new();
        };
        let absent = self.view_absent();
        if absent && gallery {
            return Vec::new();
        }
        let read_only = self.shown_history().is_some();
        let history = workspace.history(show);
        let tool = |glyph,
                    label,
                    shortcut: String,
                    message,
                    enabled: bool,
                    tip: Option<std::borrow::Cow<'static, str>>| {
            Tool::new(glyph, label, false, enabled.then_some(message)).tip(if gallery {
                tip.filter(|_| !enabled).map(String::from)
            } else {
                Some(tip.filter(|_| !enabled).map_or(shortcut, String::from))
            })
        };
        let primary = icara::modifiers::primary_name();
        let named = |verb: &str, name: Option<&String>| {
            name.map_or_else(|| verb.into(), |name| format!("{verb} {name}"))
        };
        let undo_redo = [
            tool(
                icara::Icon::Undo,
                "Undo",
                format!(
                    "{} ({primary}+Z)",
                    named("Undo", history.undo_name.as_ref())
                ),
                Message::Undo,
                history.can_undo,
                history.undo_tip.or_else(|| Some("Nothing to undo".into())),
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
                history.redo_tip.or_else(|| Some("Nothing to redo".into())),
            ),
        ];
        let mut tools: Vec<_> = undo_redo.into_iter().filter(|_| !read_only).collect();
        let shows_file = |tip: Option<&str>| {
            if read_only {
                // The toolbar keeps it greyed, so its other tools stay in place from point to point.
                !gallery || tip.is_none()
            } else {
                gallery || !self.page().small()
            }
        };
        if let Some(export) = (history.export).filter(|_| shows_file(history.export_tip)) {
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
                .help(Some(EXPORT))
                .tip(history.export_tip),
            );
        }
        if let Some(print) = (history.print).filter(|_| shows_file(history.print_tip)) {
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
                .help(Some(PRINT))
                .tip(history.print_tip),
            );
        }
        if gallery && !read_only {
            let blocked = self.history_blocked();
            let open = Message::History(HistoryMessage::Open);
            tools.push(
                Tool::new(
                    icara::Icon::Recent,
                    "History",
                    false,
                    blocked.is_none().then_some(open),
                )
                .search_names(&["timeline", "version", "branch", "earlier", "changes"])
                .help(Some(HISTORY))
                .tip(blocked),
            );
        }
        if gallery {
            let open = Message::Settings(SettingsMessage::Open);
            let settings = Tool::new(
                icara::Icon::Settings,
                words::settings_app(),
                false,
                Some(open),
            );
            let found_by = texts::list(words::settings_search());
            tools.push(settings.search_names(found_by).help(Some(SETTINGS)));
        }
        let mut groups = workspace.toolbar(show);
        crate::tool_places::set(&mut groups);
        if read_only {
            groups = working(groups);
        }
        // Greyed in place, so the header keeps its height.
        let absent_greys = |mut group: ToolGroup<Message>| {
            for tool in group.tools.iter_mut().filter(|_| absent) {
                tool.on_press = None;
                tool.inert = true;
            }
            group
        };
        std::iter::once(ToolGroup::new(history.label, tools))
            .filter(|group| !group.tools.is_empty())
            .chain(groups.into_iter().map(|mut group| {
                group.tools.retain(|tool| gallery || !tool.gallery_only);
                group.map(Message::Workspace)
            }))
            .map(absent_greys)
            .collect()
    }

    /// The branch menu above its button at `position`, whose branches scroll where the window has
    /// no room for all of them.
    fn branch_menu(&self, position: iced::Point) -> Option<iced::Element<'_, Message>> {
        let [branches, picked] = self.branch_menu_items()?;
        let window = self.tab()?.viewport.bounds();
        let button = icara::density::height(crate::history_mode::BRANCH_BUTTON);
        let above = position.y - button - STRIP_GAP;
        let most = (above - FLOAT_MARGIN)
            .max(LEAST_MENU)
            .min(2.0f32.mul_add(-FLOAT_MARGIN, window.height));
        let height = icara::menu::footed_height(&branches, &picked).min(most);
        let right = window.width - icara::menu::MENU_WIDTH - FLOAT_MARGIN;
        let position = iced::Point::new(
            position.x.min(right).max(FLOAT_MARGIN),
            (above - height).max(FLOAT_MARGIN),
        );
        Some(icara::menu::footed_context_menu(
            position,
            most,
            &branches,
            &picked,
            Message::HoverMenu,
            Message::CloseMenu,
        ))
    }

    /// The armed tool of the workspace on screen, unless `strip` holds it.
    pub(crate) fn tool_beside(&self, strip: &[Tool<Message>]) -> Option<Tool<Message>> {
        let groups = self.toolbar_groups(false).into_iter();
        let armed = groups
            .flat_map(|group| group.tools)
            .find(|tool| tool.active)?;
        (!strip.iter().any(|tool| tool.active)).then_some(armed)
    }

    /// The open title or toolbar menu as a full-window layer, the title menu with the workspace's `title_entries`,
    /// the branch menu opening upward.
    pub(crate) fn menu_layer(
        &self,
        title_entries: Vec<icara::MenuItem<Message>>,
    ) -> Option<iced::Element<'_, Message>> {
        let tab = self.tab()?;
        let (target, position) = tab.menu?;
        let picked =
            |item: &icara::MenuItem<Message>| item.clone().map(&|m| Message::MenuPick(Box::new(m)));
        let items: Vec<_> = match target {
            ShellMenu::Title => self.title_menu_items(title_entries),
            ShellMenu::Toolbar(icara::Dropdown::Variants { group, tool }) => self
                .toolbar_groups(false)
                .get(group)?
                .tools
                .get(tool)?
                .variants
                .iter()
                .map(picked)
                .collect(),
            ShellMenu::Branches => return self.branch_menu(position),
            ShellMenu::Toolbar(icara::Dropdown::More { group, kept }) => {
                icara::more_menu(&self.toolbar_groups(false), group, kept)
                    .iter()
                    .map(picked)
                    .collect()
            }
        };
        let window = tab.viewport.bounds();
        // A long menu of the toolbar scrolls under its button instead of covering it.
        let more = matches!(target, ShellMenu::Toolbar(icara::Dropdown::More { .. }));
        let height = if more {
            icara::menu::menu_height(&items).min(window.height - position.y - FLOAT_MARGIN)
        } else {
            icara::menu::menu_height(&items)
        };
        let submenus = items.iter().any(icara::MenuItem::has_submenu);
        let width = icara::menu::MENU_WIDTH * if more && submenus { 2.0 } else { 1.0 };
        let position = iced::Point::new(
            position.x.clamp(0.0, (window.width - width).max(0.0)),
            position.y.clamp(0.0, (window.height - height).max(0.0)),
        );
        Some(icara::bounded_context_menu(
            position,
            window.size(),
            &items,
            self.menu_submenu,
            Message::HoverMenu,
            Message::CloseMenu,
        ))
    }
}

/// The tools and search entries of `groups` that take a press. What is left of a group that lost
/// tools leads the next one, whose name still fits.
fn working<M: Clone>(groups: Vec<ToolGroup<M>>) -> Vec<ToolGroup<M>> {
    let mut kept: Vec<ToolGroup<M>> = Vec::new();
    let mut left = Vec::new();
    let last = groups.len().saturating_sub(1);
    for (index, mut group) in groups.into_iter().enumerate() {
        let all = group.tools.len();
        group.tools.retain(|tool| tool.on_press.is_some());
        for tool in &mut group.tools {
            tool.search_entries.retain(|entry| entry.on_press.is_some());
        }
        let shrunk = group.tools.len() < all;
        group.tools.splice(0..0, std::mem::take(&mut left));
        if shrunk && index < last {
            left = group.tools;
        } else if !group.tools.is_empty() {
            kept.push(group);
        }
    }
    kept
}
