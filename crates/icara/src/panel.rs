//! Floating panels: the framed, titled surfaces of the mockups.

use crate::theme::{heading, panel_style, OUTLINE};
use iced::widget::{column, container, rule};
use iced::Element;

fn heading_rule(theme: &iced::Theme) -> rule::Style {
    let mut style = rule::default(theme);
    style.color = OUTLINE;
    style
}

/// A one pixel horizontal line in `color`.
#[must_use]
pub fn hairline<'a>(color: iced::Color) -> rule::Rule<'a> {
    rule::horizontal(1).style(move |theme| {
        let mut style = rule::default(theme);
        style.color = color;
        style
    })
}

/// A floating titled panel, like the mockups' `Design` and `Parts` panels.
pub fn panel<'a, Message: 'a>(
    title: &'a str,
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    container::Container::new(
        column![
            container::Container::new(heading(title)).padding([2, 8]),
            rule::horizontal(1).style(heading_rule),
            container::Container::new(content).padding(8),
        ]
        .spacing(2),
    )
    .style(panel_style)
    .padding(4)
}

/// A titled panel whose body collapses behind a chevron in the heading.
pub fn collapsible_panel<'a, Message: Clone + 'a>(
    title: &'a str,
    collapsed: bool,
    on_toggle: Message,
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    let chevron = if collapsed { "\u{2304}" } else { "\u{2303}" };
    let header = iced::widget::row![
        container::Container::new(heading(title)).padding([2, 8]),
        iced::widget::space().width(iced::Length::Fill),
        crate::theme::icon_button(chevron, Some(on_toggle)),
    ]
    .align_y(iced::Alignment::Center);
    let mut body = column![header];
    if !collapsed {
        body = body
            .push(rule::horizontal(1).style(heading_rule))
            .push(container::Container::new(content).padding(8));
    }
    container::Container::new(body.spacing(2))
        .style(crate::theme::panel_style)
        .padding(4)
}

/// A floating dialog panel without inner padding rules, for tool options.
pub fn dialog<'a, Message: 'a>(
    title: &'a str,
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    panel(title, content)
}
