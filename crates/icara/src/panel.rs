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

/// A titled panel whose body collapses behind a chevron, with an optional heading `action`.
pub fn collapsible_panel<'a, Message: Clone + 'a>(
    title: &'a str,
    collapsed: bool,
    on_toggle: Message,
    action: Option<(&'a str, Message)>,
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    let chevron = if collapsed { "\u{2304}" } else { "\u{2303}" };
    let header = iced::widget::row![
        container::Container::new(heading(title)).padding([2, 8]),
        iced::widget::space().width(iced::Length::Fill),
    ]
    .push(action.map(|(label, message)| crate::theme::link_button(label, Some(message))))
    .push(crate::theme::icon_button(chevron, Some(on_toggle)))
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

/// A dialog's full-width action bar, secondary action left and primary right.
pub fn dialog_footer<'a, Message: Clone + 'a>(
    secondary: (&'a str, Option<Message>),
    primary: (&'a str, Option<Message>),
) -> Element<'a, Message> {
    let action = |(label, on_press): (&'a str, Option<Message>)| {
        iced::widget::button(
            iced::widget::text(label)
                .size(13)
                .width(iced::Length::Fill)
                .align_x(iced::Alignment::Center),
        )
        .style(|_theme, status| crate::theme::button_style(status, false, 0.0, 6.0))
        .padding([6, 10])
        .width(iced::Length::Fill)
        .on_press_maybe(on_press)
    };
    column![
        rule::horizontal(1).style(heading_rule),
        iced::widget::row![
            action(secondary),
            rule::vertical(1).style(heading_rule),
            action(primary),
        ]
        .height(32),
    ]
    .into()
}

/// The document title box: plain wrapping text in a translucent panel,
/// with a hover fill and a chevron hinting at the menu a press opens.
pub fn title_box<'a, Message: Clone + 'a>(
    label: String,
    on_press: Message,
) -> Element<'a, Message> {
    let body = move |hovered: bool| {
        let mut content = iced::widget::row![iced::widget::text(label.clone())
            .size(16)
            .width(iced::Length::Fill)]
        .spacing(6)
        .align_y(iced::Alignment::Center);
        if hovered {
            content = content.push(iced::widget::text("\u{2304}").size(16));
        }
        container::Container::new(content)
            .style(move |theme| {
                let mut style = crate::theme::panel_translucent_style(theme);
                if hovered {
                    style.background = Some(iced::Background::Color(crate::theme::HOVER_FILL));
                }
                style
            })
            .padding([8, 12])
            .width(iced::Length::Fill)
    };
    iced::widget::mouse_area(iced::widget::hover(body(false), body(true)))
        .on_press(on_press)
        .interaction(iced::mouse::Interaction::Pointer)
        .into()
}
