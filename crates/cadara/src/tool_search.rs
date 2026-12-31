//! The search field Space opens over the view, and the gallery's, running a tool of the gallery
//! found by its name or opening the card of a goal.

use crate::goals::{self, Goal, GoalMessage};
use crate::layout::Page;
use crate::{home, App, Message};
use icara::focus::Direction;
use iced::keyboard::{key::Named, Key, Modifiers};
use std::path::PathBuf;
use workspace_kit::view_frame::FLOAT_MARGIN;

texts::area!(words, "tools");

/// The scrolling list under the search field over the view.
const RESULTS: &str = "tool-search-results";
/// Id of the tool search's text field.
pub const FIELD_ID: &str = "tool-search";
/// Width of the tool search and its rows.
const WIDTH: f32 = 360.0;
/// Matches shown at most after typing.
const MOST_ROWS: usize = 8;
/// Rows of goals shown at most.
const MOST_GOALS: usize = 5;
/// Rows of goals that stay when many tools are found.
const KEPT_GOALS: usize = 3;

/// The open tool search.
#[derive(Debug)]
pub struct ToolSearch {
    /// The project and data of the tab it searches.
    on: (PathBuf, project::DataId),
    pub text: String,
    /// Highlighted row.
    pub highlight: usize,
    /// Lives in the open tool gallery's field, not over the view.
    in_gallery: bool,
}

/// Interactions with the tool search.
#[derive(Debug, Clone)]
pub enum ToolSearchMessage {
    Open,
    /// Leaves the gallery to browse guides without bringing up the touch keyboard.
    OpenGoals,
    Input(String),
    Move(isize),
    /// Runs the tool or opens the goal of this row, else of the highlighted one.
    Run(Option<usize>),
    /// Gives the field the focus back after a press beside it in the search.
    Focus,
    Close,
}

/// A row of the search.
pub enum Found {
    Tool(Box<icara::FoundTool<Message>>),
    Goal(&'static Goal),
}

impl Found {
    /// What a press on the row does, `None` for a tool that can't run.
    fn on_press(self) -> Option<Message> {
        match self {
            Self::Tool(tool) => tool.on_press,
            Self::Goal(goal) => Some(Message::Goal(GoalMessage::Open(goal))),
        }
    }
}

impl App {
    /// The rows the search lists for its text: the tools before the goals, except that a goal whose
    /// title says the text comes before the tools the text doesn't name.
    pub(crate) fn found(&self, text: &str) -> Vec<Found> {
        let mut tools = icara::find_tools(&self.listed_groups(), text);
        let mut goals = self.found_goals(text);
        tools.truncate(MOST_ROWS - goals.len().min(KEPT_GOALS));
        goals.truncate(MOST_GOALS.min(MOST_ROWS - tools.len()));
        let titled = goals.iter().any(|goal| goals::names(text, goal));
        let (first, last): (Vec<_>, Vec<_>) =
            (tools.into_iter()).partition(|tool| tool.named || !titled);
        let row = |tool| Found::Tool(Box::new(tool));
        (first.into_iter().map(row))
            .chain(goals.into_iter().map(Found::Goal))
            .chain(last.into_iter().map(row))
            .collect()
    }

    /// The rows of the open `search`.
    pub(crate) fn rows(&self, search: &ToolSearch) -> Vec<Found> {
        if !search.in_gallery && search.text.trim().is_empty() {
            let goals = self.listed_goals().into_iter();
            return goals.map(Found::Goal).collect();
        }
        self.found(&search.text)
    }

    pub(crate) fn update_tool_search(&mut self, message: ToolSearchMessage) -> iced::Task<Message> {
        match message {
            ToolSearchMessage::Open | ToolSearchMessage::OpenGoals => {
                let busy = self
                    .tab()
                    .is_some_and(|tab| tab.doc_rename.is_some() || tab.workspace.asks());
                let Some(on) = self
                    .searched_tab()
                    .filter(|_| !busy && !self.history_only())
                else {
                    return iced::Task::none();
                };
                let browse = matches!(message, ToolSearchMessage::OpenGoals);
                if !browse
                    && self
                        .tool_search
                        .as_ref()
                        .is_some_and(|search| search.in_gallery)
                {
                    return icara::system_keyboard::focus(FIELD_ID);
                }
                self.gallery = None;
                if let Some(tab) = self.tab_mut() {
                    tab.menu = None;
                }
                self.tool_search = Some(ToolSearch {
                    on,
                    text: String::new(),
                    highlight: 0,
                    in_gallery: false,
                });
                if browse && icara::pointer::last_kind() == icara::pointer::Kind::Touch {
                    return iced::Task::none();
                }
                // The number a digit typed just before starts editing takes the focus only now.
                return icara::focus::drop_ring().then(|typing| {
                    if typing {
                        iced::Task::done(Message::ToolSearch(ToolSearchMessage::Close))
                    } else {
                        icara::system_keyboard::focus(FIELD_ID)
                    }
                });
            }
            ToolSearchMessage::Input(text) => {
                let highlight = self
                    .found(&text)
                    .into_iter()
                    .position(|row| row.on_press().is_some())
                    .unwrap_or(0);
                if let Some(search) = &mut self.tool_search {
                    search.text = text;
                    search.highlight = highlight;
                    if !search.in_gallery {
                        return iced::widget::operation::snap_to(
                            RESULTS,
                            iced::widget::scrollable::RelativeOffset::START,
                        );
                    }
                }
            }
            ToolSearchMessage::Move(step) => {
                let count = self
                    .tool_search
                    .as_ref()
                    .map_or(0, |search| self.rows(search).len());
                if let (Some(search), Some(last)) = (&mut self.tool_search, count.checked_sub(1)) {
                    search.highlight = search.highlight.saturating_add_signed(step).min(last);
                    if !search.in_gallery {
                        return icara::show_field(RESULTS, icara::search::HIGHLIGHTED_RESULT);
                    }
                }
            }
            ToolSearchMessage::Run(row) => {
                let Some(search) = &self.tool_search else {
                    return iced::Task::none();
                };
                let message = self
                    .rows(search)
                    .into_iter()
                    .nth(row.unwrap_or(search.highlight))
                    .and_then(Found::on_press);
                if let Some(message) = message {
                    self.tool_search = None;
                    self.gallery = None;
                    return self.handle(message);
                }
            }
            ToolSearchMessage::Focus if self.tool_search.is_some() => {
                return icara::system_keyboard::focus(FIELD_ID);
            }
            ToolSearchMessage::Focus => {}
            ToolSearchMessage::Close => self.tool_search = None,
        }
        iced::Task::none()
    }

    /// The empty search of the gallery's field while the gallery is open.
    pub(crate) fn gallery_tool_search(&self) -> Option<ToolSearch> {
        self.gallery
            .and_then(|_| self.searched_tab())
            .map(|on| ToolSearch {
                on,
                text: String::new(),
                highlight: 0,
                in_gallery: true,
            })
    }

    /// The project and data of the document tab on screen, which the search belongs to.
    fn searched_tab(&self) -> Option<(PathBuf, project::DataId)> {
        if self.active_tab != home::ActiveTab::Document {
            return None;
        }
        self.tab().map(|tab| (tab.path.clone(), tab.data))
    }

    /// Closes the search once its tab is no longer on screen, or the gallery holding it closed.
    pub(crate) fn drop_stale_tool_search(&mut self) {
        if self.tool_search.as_ref().is_some_and(|search| {
            Some(&search.on) != self.searched_tab().as_ref()
                || (search.in_gallery && self.gallery.is_none())
        }) {
            self.tool_search = None;
        }
    }

    /// A key no widget captured while the search is open: Up and Down move the highlight, Enter
    /// runs it, a letter or Space typed before the field has the focus goes into it, and the rest
    /// do nothing, so no key acts on the document behind the search.
    pub(crate) fn tool_search_key(
        &mut self,
        key: &Key,
        modifiers: Modifiers,
    ) -> iced::Task<Message> {
        let primary = icara::modifiers::primary_held(modifiers);
        // An empty field in the gallery leaves Down and Tab to the tiles under it.
        let tiles = self
            .tool_search
            .as_ref()
            .is_some_and(|search| search.in_gallery && search.text.trim().is_empty());
        let typed = match key.as_ref() {
            Key::Named(Named::ArrowDown) if tiles => {
                let from = Some(FIELD_ID.into());
                return icara::focus::step(Direction::Forward, from, false).discard();
            }
            Key::Named(Named::Tab) if tiles => {
                let from = Some(FIELD_ID.into());
                return icara::modifiers::tab_direction(modifiers)
                    .map_or_else(iced::Task::none, |direction| {
                        icara::focus::step(direction, from, false).discard()
                    });
            }
            Key::Named(Named::ArrowUp) => {
                return self.update_tool_search(ToolSearchMessage::Move(-1))
            }
            Key::Named(Named::ArrowDown) => {
                return self.update_tool_search(ToolSearchMessage::Move(1))
            }
            Key::Named(Named::Enter) => {
                return self.update_tool_search(ToolSearchMessage::Run(None))
            }
            Key::Character(typed) if !primary => typed,
            Key::Named(Named::Space) if !primary => " ",
            _ => return iced::Task::none(),
        };
        let Some(search) = &self.tool_search else {
            return iced::Task::none();
        };
        // A Space before any text only moves the focus into the field.
        let text = format!("{}{typed}", search.text).trim_start().to_owned();
        iced::Task::batch([
            self.update_tool_search(ToolSearchMessage::Input(text)),
            icara::system_keyboard::focus(FIELD_ID),
        ])
    }

    /// Logs the open tool search's text and rows, `>` before the highlighted one.
    #[cfg(debug_driver)]
    pub(crate) fn debug_dump_tool_search(&self) {
        let Some(search) = &self.tool_search else {
            return;
        };
        let place = if search.in_gallery {
            " in the gallery"
        } else {
            ""
        };
        log::error!("debug dump tool search: {:?}{place}", search.text);
        for (row, found) in self.rows(search).into_iter().enumerate() {
            let mark = if row == search.highlight { ">" } else { " " };
            let tool = match found {
                Found::Tool(tool) => tool,
                Found::Goal(goal) => {
                    log::error!("debug dump tool search row: {mark} goal {}", goal.title);
                    continue;
                }
            };
            let greyed = if tool.on_press.is_none() {
                format!(" greyed: {}", tool.reason.unwrap_or_default())
            } else {
                String::new()
            };
            let key = tool
                .key
                .map_or_else(String::new, |key| format!(" key: {key}"));
            log::error!(
                "debug dump tool search row: {mark} {}{greyed}{key}",
                tool.label
            );
        }
    }

    fn tool_search_field<'a>(placeholder: &'a str, text: &'a str) -> iced::Element<'a, Message> {
        let send = |message| Message::ToolSearch(message);
        icara::search_field(placeholder, text)
            .id(FIELD_ID)
            .on_input(move |text| send(ToolSearchMessage::Input(text)))
            .on_submit(send(ToolSearchMessage::Run(None)))
            .into()
    }

    /// An empty field leaves the gallery to its tiles and lists guides over the view.
    fn tool_search_rows(&self, search: &ToolSearch) -> Option<iced::Element<'_, Message>> {
        let send = |message| Message::ToolSearch(message);
        if search.text.trim().is_empty() && (search.in_gallery || self.shown_history().is_some()) {
            return None;
        }
        let (mut tools, mut goals, mut others) = (Vec::new(), Vec::new(), Vec::new());
        for (row, found) in self.rows(search).into_iter().enumerate() {
            let run = send(ToolSearchMessage::Run(Some(row)));
            let highlighted = row == search.highlight;
            match found {
                Found::Tool(tool) => if goals.is_empty() {
                    &mut tools
                } else {
                    &mut others
                }
                .push(icara::SearchResult {
                    preview: if tool.on_press.is_some() {
                        icara::inline_icon(tool.icon, icara::theme::TOOL_ICON)
                    } else {
                        icara::icon(tool.icon, icara::theme::TOOL_ICON, icara::theme::ink(false))
                    },
                    name: tool.label,
                    kept: false,
                    location: tool.reason.unwrap_or(tool.group),
                    key: tool.key,
                    highlighted,
                    on_press: tool.on_press.map(|_| run),
                }),
                Found::Goal(goal) => goals.push(icara::SearchResult {
                    preview: icara::inline_icon(icara::Icon::Book, icara::theme::TOOL_ICON),
                    name: goal.title.clone(),
                    kept: false,
                    location: goal.tools(),
                    key: None,
                    highlighted,
                    on_press: Some(run),
                }),
            }
        }
        let texts = goals::texts();
        Some(icara::results_list(
            vec![
                ("", tools),
                (&texts.heading, goals),
                (words::tools_others(), others),
            ],
            &texts.nothing,
        ))
    }

    /// The gallery's search field, and the rows it finds while it holds text.
    pub(crate) fn gallery_search(
        &self,
    ) -> (
        iced::Element<'_, Message>,
        Option<iced::Element<'_, Message>>,
    ) {
        let Some(search) = self.tool_search.as_ref().filter(|search| search.in_gallery) else {
            return (Self::tool_search_field(words::tools_find(), ""), None);
        };
        let guides = (search.text.trim().is_empty() && self.shown_history().is_none()).then(|| {
            icara::link_button(
                words::tools_guides(),
                Some(Message::ToolSearch(ToolSearchMessage::OpenGoals)),
            )
        });
        let field = iced::widget::row![Self::tool_search_field(words::tools_find(), &search.text)]
            .push(guides)
            .spacing(6)
            .align_y(iced::Alignment::Center);
        (field.into(), self.tool_search_rows(search))
    }

    /// The open tool search at the top of the view, one panel with its rows under the field.
    pub(crate) fn tool_search_layer(&self, page: Page) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{column, container};
        let search = self
            .tool_search
            .as_ref()
            .filter(|search| !search.in_gallery)?;
        let send = |message| Message::ToolSearch(message);
        let field =
            iced::widget::mouse_area(Self::tool_search_field(&goals::texts().field, &search.text))
                .on_press(send(ToolSearchMessage::Focus));
        let rows = self
            .tool_search_rows(search)
            .map(|rows| container(icara::scrollable(rows).id(RESULTS)).max_height(420));
        let width = WIDTH.min(2.0f32.mul_add(-FLOAT_MARGIN, page.window.width));
        let panel = container(column![field].push(rows).spacing(6))
            .style(icara::theme::panel_style)
            .padding(6)
            .width(width);
        Some(
            container(icara::shield(icara::commit_outside(
                icara::keep_focus(panel, FIELD_ID, send(ToolSearchMessage::Focus)),
                send(ToolSearchMessage::Close),
                send(ToolSearchMessage::Close),
            )))
            .center_x(iced::Length::Fill)
            .padding(iced::Padding {
                top: page.top() + FLOAT_MARGIN,
                bottom: FLOAT_MARGIN,
                ..iced::Padding::ZERO
            })
            .into(),
        )
    }
}
