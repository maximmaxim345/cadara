//! Floating panels: the framed, titled surfaces of the mockups.

use crate::theme::{heading, panel_style, OUTLINE};
use iced::widget::{column, container, rule};
use iced::Element;

fn heading_rule(theme: &iced::Theme) -> rule::Style {
    let mut style = rule::default(theme);
    style.color = OUTLINE;
    style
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

/// A floating dialog panel without inner padding rules, for tool options.
pub fn dialog<'a, Message: 'a>(
    title: &'a str,
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    panel(title, content)
}
