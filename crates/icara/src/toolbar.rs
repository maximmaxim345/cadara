//! Toolbar strips holding groups of buttons.

use crate::button::tool_button;
use crate::icon::{inline_icon, Icon};
use crate::menu::{menu_item, MenuItem};
use crate::overflow::{anchored, overflow};
use crate::share_row::{share_row, Cell};
use crate::side_scroll::side_scroll;
use crate::theme::{toolbar_group_style, ACCENT, TEXT_CAPTION, TEXT_TINY, TOOL_ICON};
use iced::widget::{container, row, scrollable, text};
use iced::{Element, Point};

/// Fewest tools a group that scrolls keeps in view.
const MIN_TOOLS: usize = 3;

/// An outlined toolbar strip holding a row of buttons.
pub fn toolbar_group<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    container::Container::new(content)
        .style(toolbar_group_style)
        .padding(4)
}

/// Toolbar group with a small caption above it.
pub fn captioned_group<'a, Message: 'a>(
    caption: impl text::IntoFragment<'a>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    iced::widget::column![text(caption).size(TEXT_CAPTION), toolbar_group(content)]
        .spacing(1)
        .into()
}

/// How the document and the selection fit a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// The document lacks what the tool needs.
    Invalid,
    /// The tool opens with some inputs or none filled.
    Partial,
    /// The selection fills every input the tool needs.
    Complete,
}

/// One button of a [`ToolGroup`].
#[derive(Debug, Clone)]
pub struct Tool<Message> {
    pub icon: Icon,
    pub label: String,
    pub active: bool,
    /// Draws the icon in [`ACCENT`], e.g. for a constraint the selection completes.
    ///
    /// [`ACCENT`]: crate::theme::ACCENT
    pub accent: bool,
    /// Disabled when `None`.
    pub on_press: Option<Message>,
    /// Shown on hover, e.g. why the tool is disabled, which a press also shows.
    pub tip: Option<String>,
    /// The key that runs the tool, shown on hover after the tip or else the label.
    pub key: Option<&'static str>,
    /// [`Fit::Partial`] for an enabled tool and [`Fit::Invalid`] for a disabled one unless set.
    pub fit: Fit,
}

impl<Message> Tool<Message> {
    pub fn new(
        icon: Icon,
        label: impl Into<String>,
        active: bool,
        on_press: Option<Message>,
    ) -> Self {
        Self {
            icon,
            label: label.into(),
            active,
            accent: false,
            fit: if on_press.is_some() {
                Fit::Partial
            } else {
                Fit::Invalid
            },
            on_press,
            tip: None,
            key: None,
        }
    }

    #[must_use]
    pub const fn fit(mut self, fit: Fit) -> Self {
        self.fit = fit;
        self
    }

    #[must_use]
    pub fn tip(mut self, tip: Option<impl Into<String>>) -> Self {
        self.tip = tip.map(Into::into);
        self
    }

    #[must_use]
    pub const fn key(mut self, key: &'static str) -> Self {
        self.key = Some(key);
        self
    }

    #[must_use]
    pub const fn accent(mut self, accent: bool) -> Self {
        self.accent = accent;
        self
    }

    /// The same tool sending `f` of its message.
    pub fn map<B>(self, f: impl Fn(Message) -> B) -> Tool<B> {
        Tool {
            icon: self.icon,
            label: self.label,
            active: self.active,
            accent: self.accent,
            on_press: self.on_press.map(f),
            tip: self.tip,
            key: self.key,
            fit: self.fit,
        }
    }
}

/// A captioned group of toolbar buttons that collapses into a dropdown when space is short.
#[derive(Debug, Clone)]
pub struct ToolGroup<Message> {
    pub caption: String,
    pub tools: Vec<Tool<Message>>,
    /// Stays expanded however narrow the toolbar gets.
    pub pinned: bool,
}

impl<Message: Clone> ToolGroup<Message> {
    pub fn new(caption: impl Into<String>, tools: Vec<Tool<Message>>) -> Self {
        Self {
            caption: caption.into(),
            tools,
            pinned: false,
        }
    }

    #[must_use]
    pub const fn pinned(mut self) -> Self {
        self.pinned = true;
        self
    }

    /// The same group sending `f` of its tools' messages.
    pub fn map<B>(self, f: impl Fn(Message) -> B) -> ToolGroup<B> {
        ToolGroup {
            caption: self.caption,
            tools: self.tools.into_iter().map(|tool| tool.map(&f)).collect(),
            pinned: self.pinned,
        }
    }

    fn expanded<'a>(&self) -> Element<'a, Message>
    where
        Message: 'a,
    {
        captioned_group(self.caption.clone(), row(self.buttons()).spacing(3))
    }

    /// A button per tool, in toolbar order.
    fn buttons<'a>(&self) -> impl Iterator<Item = Element<'a, Message>> + '_
    where
        Message: 'a,
    {
        self.tools.iter().map(|tool| {
            let icon = if tool.accent {
                crate::icon(tool.icon, TOOL_ICON, ACCENT)
            } else {
                inline_icon(tool.icon, TOOL_ICON)
            };
            let button = crate::hit_area(tool_button(
                icon,
                text(tool.label.clone()).size(TEXT_TINY).into(),
                tool.active,
                tool.on_press.clone(),
            ));
            match &tool.tip {
                Some(tip) if tool.on_press.is_none() => {
                    crate::press_tip::press_tip(crate::tooltip(button, tip.clone()), tip.clone())
                }
                Some(tip) => crate::tooltip(
                    button,
                    tool.key
                        .map_or_else(|| tip.clone(), |key| format!("{tip} ({key})")),
                ),
                None => match tool.key {
                    Some(key) => crate::tooltip(button, format!("{} ({key})", tool.label)),
                    None => button,
                },
            }
        })
    }

    /// The group scrolling its tools sideways when it gets less than their width.
    fn scrolling<'a>(&self) -> Cell<'a, Message>
    where
        Message: 'a,
    {
        let tools = row(self.buttons().map(crate::finger_tap)).spacing(3);
        let minimum = (!self.pinned && self.tools.len() > MIN_TOOLS).then(|| {
            captioned_group(
                self.caption.clone(),
                row(self.buttons().take(MIN_TOOLS)).spacing(3),
            )
        });
        Cell {
            content: captioned_group(self.caption.clone(), side_scroll(tools)),
            minimum,
        }
    }

    fn collapsed<'a>(&self, on_open: impl Fn(Point) -> Message + 'a) -> Element<'a, Message>
    where
        Message: 'a,
    {
        let icon = self.tools.first().map_or(Icon::ChevronDown, |t| t.icon);
        let active = self.tools.iter().any(|t| t.active);
        let label = row![
            text("Tools").size(TEXT_TINY),
            inline_icon(Icon::ChevronDown, 10.0)
        ]
        .spacing(2)
        .align_y(iced::Alignment::Center);
        let button = tool_button(
            inline_icon(icon, TOOL_ICON),
            label.into(),
            active,
            Some(on_open(Point::ORIGIN)),
        );
        captioned_group(self.caption.clone(), anchored(button, on_open))
    }

    /// The group's tools as dropdown entries, each sending `wrap` of its message.
    pub fn menu_items(&self, wrap: impl Fn(Message) -> Message) -> Vec<MenuItem<Message>> {
        self.tools
            .iter()
            .map(|tool| menu_item(tool.label.clone(), tool.on_press.clone().map(&wrap)))
            .collect()
    }
}

/// Lays out `groups` in a row whose groups scroll their tools sideways
/// when it runs out of room, pinned ones never, followed by `end` at its right end.
pub fn scrolling_toolbar<'a, Message: Clone + 'a>(
    groups: &[ToolGroup<Message>],
    end: Element<'a, Message>,
) -> Element<'a, Message> {
    share_row(
        groups.iter().map(ToolGroup::scrolling).collect(),
        Some(end),
        10.0,
    )
}

/// Lays out `groups` in a row that collapses them into dropdowns until it fits.
///
/// Groups with the most tools collapse first, pinned ones never, and a row
/// that still does not fit scrolls sideways. `on_open` receives the group
/// index and where its dropdown opens.
pub fn toolbar_band<'a, Message: Clone + 'a>(
    groups: &[ToolGroup<Message>],
    on_open: impl Fn(usize, Point) -> Message + Clone + 'a,
) -> Element<'a, Message> {
    let mut by_size: Vec<usize> = (0..groups.len()).filter(|&i| !groups[i].pinned).collect();
    by_size.sort_by_key(|&i| std::cmp::Reverse(groups[i].tools.len()));
    let stage = |collapsed: &[usize]| -> Element<'a, Message> {
        let cells = groups.iter().enumerate().map(|(index, group)| {
            if collapsed.contains(&index) {
                let on_open = on_open.clone();
                group.collapsed(move |at| on_open(index, at))
            } else {
                group.expanded()
            }
        });
        row(cells).spacing(10).into()
    };
    let mut band = scrollable(stage(&by_size))
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ))
        .into();
    for count in (0..by_size.len()).rev() {
        band = overflow(stage(&by_size[..count]), band);
    }
    band
}
