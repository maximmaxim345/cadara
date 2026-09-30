//! Toolbar strips holding groups of buttons.

use crate::theme::{toolbar_group_style, TEXT_CAPTION};
use iced::widget::{container, row, text};
use iced::Element;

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

/// A captioned group of toolbar buttons.
#[derive(Debug, Clone)]
pub struct ToolGroup<Message> {
    pub caption: String,
    pub tools: Vec<Tool<Message>>,
}

impl<Message: Clone> ToolGroup<Message> {
    pub fn new(caption: impl Into<String>, tools: Vec<Tool<Message>>) -> Self {
        Self {
            caption: caption.into(),
            tools,
        }
    }

    fn expanded<'a>(&self) -> Element<'a, Message>
    where
        Message: 'a,
    {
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
}

/// Lays out `groups` in a row.
pub fn toolbar_band<'a, Message: Clone + 'a>(
    groups: &[ToolGroup<Message>],
) -> Element<'a, Message> {
    row(groups.iter().map(ToolGroup::expanded))
        .spacing(14)
        .into()
}
