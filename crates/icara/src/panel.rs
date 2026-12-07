//! Floating panels: framed, titled surfaces.

use crate::theme::{
    error_banner_style, panel_style, INK, OUTLINE, RADIUS_SM, SERIF, TEXT_BODY, TEXT_HEADING,
};
use iced::widget::{column, container, rule, text};
use iced::{Element, Font};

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

/// A floating titled panel, like the `Design` and `Parts` panels.
pub fn panel<'a, Message: 'a>(
    title: impl text::IntoFragment<'a>,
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
    title: impl text::IntoFragment<'a>,
    collapsed: bool,
    on_toggle: Message,
    action: Option<(&'a str, Message)>,
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    let chevron = if collapsed {
        crate::Icon::ChevronDown
    } else {
        crate::Icon::ChevronUp
    };
    let header = iced::widget::row![
        container::Container::new(heading(title)).padding([2, 8]),
        iced::widget::space().width(iced::Length::Fill),
    ]
    .push(action.map(|(label, message)| crate::button::link_button(label, Some(message))))
    .push(crate::button::icon_button(chevron, Some(on_toggle)))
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

/// A panel folded to its title row, which shows `count` unless zero and opens on a press.
pub fn folded_panel<'a, Message: Clone + 'a>(
    title: impl text::IntoFragment<'a>,
    count: usize,
    on_open: Message,
) -> container::Container<'a, Message> {
    let header = iced::widget::row![
        container::Container::new(heading(title)).padding([2, 8]),
        iced::widget::space().width(iced::Length::Fill),
        text(if count == 0 {
            String::new()
        } else {
            count.to_string()
        })
        .size(crate::theme::TEXT_SMALL)
        .color(crate::theme::DIMMED_INK),
        crate::button::icon_button(crate::Icon::ChevronDown, Some(on_open.clone())),
    ]
    .spacing(4)
    .align_y(iced::Alignment::Center);
    container::Container::new(crate::tap_area(header).on_press(on_open))
        .style(crate::theme::panel_style)
        .padding(4)
}

/// A captioned control row of a dialog.
pub fn caption<'a, Message: 'a>(
    label: &'a str,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    column![text(label).size(crate::theme::TEXT_SMALL), content.into()]
        .spacing(2)
        .into()
}

/// A small label lettered in [`DANGER`](crate::theme::DANGER) on the panel color, naming
/// something at fault where it shows.
#[must_use]
pub fn alert_caption<'a, Message: 'a>(label: String) -> Element<'a, Message> {
    container(
        text(label)
            .size(crate::theme::TEXT_SMALL)
            .color(crate::theme::DANGER),
    )
    .padding([1, 4])
    .style(|_| container::Style {
        background: Some(iced::Background::Color(crate::theme::PANEL)),
        border: iced::Border {
            radius: RADIUS_SM.into(),
            ..iced::Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// A dialog's full-width action bar, secondary action left and primary right.
pub fn dialog_footer<'a, Message: Clone + 'a>(
    secondary: (&'a str, Option<Message>),
    primary: (&'a str, Option<Message>),
) -> Element<'a, Message> {
    let action = |(label, on_press): (&'a str, Option<Message>)| {
        iced::widget::button(
            iced::widget::text(label)
                .size(TEXT_BODY)
                .width(iced::Length::Fill)
                .align_x(iced::Alignment::Center),
        )
        .style(|_theme, status| crate::theme::button_style(status, false, 0.0, RADIUS_SM))
        .padding([
            crate::density::padding(6.0, crate::density::line(TEXT_BODY)),
            10.0,
        ])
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
        .height(crate::density::height(32.0)),
    ]
    .into()
}

/// Serif heading used as panel titles.
pub fn heading<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label)
        .font(Font {
            family: SERIF,
            weight: iced::font::Weight::Semibold,
            ..Font::DEFAULT
        })
        .size(TEXT_HEADING)
        .color(INK)
}

/// Non-blocking error notice shown over a page.
pub fn error_banner<'a, Message: 'a>(
    message: impl text::IntoFragment<'a>,
) -> container::Container<'a, Message> {
    container::Container::new(text(message).size(TEXT_BODY))
        .style(error_banner_style)
        .padding([6, 12])
}
