//! Step and tool dialogs, which float beside the panels or lie as a sheet along a window edge.

use crate::panel::panel;
use crate::theme::panel_translucent_style;
use iced::widget::{column, text};
use iced::Element;

/// A dialog's title, inputs and footer, laid out by whoever places it.
pub struct Dialog<'a, Message> {
    pub title: text::Fragment<'a>,
    /// The status block and the inputs.
    pub body: Element<'a, Message>,
    /// Cancel and Accept, which stay in view in a sheet.
    pub footer: Option<Element<'a, Message>>,
}

impl<'a, Message: 'a> Dialog<'a, Message> {
    pub fn new(title: impl text::IntoFragment<'a>, body: impl Into<Element<'a, Message>>) -> Self {
        Self {
            title: title.into_fragment(),
            body: body.into(),
            footer: None,
        }
    }

    #[must_use]
    pub fn footer(mut self, footer: impl Into<Element<'a, Message>>) -> Self {
        self.footer = Some(footer.into());
        self
    }

    /// The same dialog sending `f` of its messages.
    pub fn map<B: 'a>(self, f: impl Fn(Message) -> B + Clone + 'a) -> Dialog<'a, B> {
        Dialog {
            title: self.title,
            body: self.body.map(f.clone()),
            footer: self.footer.map(|footer| footer.map(f)),
        }
    }

    /// The dialog as a floating panel `width` wide.
    pub fn floating(self, width: f32) -> Element<'a, Message> {
        panel(self.title, column![self.body].push(self.footer).spacing(8))
            .style(panel_translucent_style)
            .width(width)
            .into()
    }
}
