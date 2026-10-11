//! Toolbar strips holding groups of buttons.

use crate::menu::{menu_item, MenuItem};
use crate::overflow::{anchored, overflow};
use crate::theme::{toolbar_group_style, TEXT_CAPTION};
use iced::widget::{container, row, scrollable, text};
use iced::{Element, Point};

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

/// One button of a [`ToolGroup`].
#[derive(Debug, Clone)]
pub struct Tool<Message> {
    pub glyph: String,
    pub label: String,
    pub active: bool,
    /// Disabled when `None`.
    pub on_press: Option<Message>,
    /// Shown on hover, e.g. why the tool is disabled.
    pub tip: Option<String>,
}

impl<Message> Tool<Message> {
    pub fn new(
        glyph: impl Into<String>,
        label: impl Into<String>,
        active: bool,
        on_press: Option<Message>,
    ) -> Self {
        Self {
            glyph: glyph.into(),
            label: label.into(),
            active,
            on_press,
            tip: None,
        }
    }

    #[must_use]
    pub fn tip(mut self, tip: Option<impl Into<String>>) -> Self {
        self.tip = tip.map(Into::into);
        self
    }
}

/// A captioned group of toolbar buttons that collapses into a dropdown when space is short.
#[derive(Debug, Clone)]
pub struct ToolGroup<Message> {
    pub caption: String,
    pub tools: Vec<Tool<Message>>,
    /// Stays expanded however narrow the toolbar gets.
    pub pinned: bool,
    /// Shows only the glyphs, with the labels as hover tips.
    pub icons_only: bool,
}

impl<Message: Clone> ToolGroup<Message> {
    pub fn new(caption: impl Into<String>, tools: Vec<Tool<Message>>) -> Self {
        Self {
            caption: caption.into(),
            tools,
            pinned: false,
            icons_only: false,
        }
    }

    #[must_use]
    pub const fn pinned(mut self) -> Self {
        self.pinned = true;
        self
    }

    #[must_use]
    pub const fn icons_only(mut self) -> Self {
        self.icons_only = true;
        self
    }

    fn expanded<'a>(&self) -> Element<'a, Message>
    where
        Message: 'a,
    {
        if self.icons_only {
            let buttons = self.tools.iter().map(|tool| {
                let tip = tool.tip.clone().unwrap_or_else(|| tool.label.clone());
                crate::tooltip(
                    crate::icon_button(tool.glyph.clone(), tool.on_press.clone()),
                    tip,
                )
            });
            return captioned_group(self.caption.clone(), row(buttons).spacing(3));
        }
        let buttons = self.tools.iter().map(|tool| {
            let button = crate::labeled_button(
                tool.glyph.clone(),
                tool.label.clone(),
                tool.active,
                tool.on_press.clone(),
            );
            match &tool.tip {
                Some(tip) => crate::tooltip(button, tip.clone()),
                None => button.into(),
            }
        });
        captioned_group(self.caption.clone(), row(buttons).spacing(3))
    }

    fn collapsed<'a>(&self, on_open: impl Fn(Point) -> Message + 'a) -> Element<'a, Message>
    where
        Message: 'a,
    {
        let glyph = self
            .tools
            .first()
            .map(|t| t.glyph.clone())
            .unwrap_or_default();
        let active = self.tools.iter().any(|t| t.active);
        let button = crate::labeled_button(
            glyph,
            "Tools \u{25be}",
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
