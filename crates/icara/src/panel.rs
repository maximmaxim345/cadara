//! Floating panels: framed, titled surfaces.

use crate::button::{self, button, Button};
use crate::theme::{
    error_banner_style, panel_style, INK, OUTLINE, PANEL_OUTLINE, RADIUS_SM, RADIUS_XL, SERIF,
    TEXT_BODY, TEXT_HEADING,
};
use iced::border::Radius;
use iced::widget::{column, container, rule, text};
use iced::{Element, Font, Padding};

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

/// Space between a [`footed_panel`]'s outline and its content.
const CONTENT_INSET: f32 = 4.0 - PANEL_OUTLINE + 8.0;

/// A [`panel`] with `footer` across its bottom from edge to edge, such as a [`dialog_footer`],
/// whose `content` gives up height first so the footer stays in a short window.
pub fn footed_panel<'a, Message: 'a>(
    title: impl text::IntoFragment<'a>,
    content: impl Into<Element<'a, Message>>,
    footer: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    footed(footed_title(title), content, footer)
}

/// A [`footed_panel`] that a press on its title line folds to that line and opens again.
pub fn folding_footed_panel<'a, Message: Clone + 'a>(
    title: impl text::IntoFragment<'a>,
    folded: bool,
    on_toggle: Message,
    content: impl Into<Element<'a, Message>>,
    footer: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    let chevron = if folded {
        crate::Icon::ChevronDown
    } else {
        crate::Icon::ChevronUp
    };
    let title = footed_title(title).width(iced::Length::Fill);
    let chevron = crate::button::icon_button(chevron, Some(on_toggle.clone()));
    // Its own background stays clear of the rounded corner.
    let chevron = container::Container::new(chevron).padding(4.0 - PANEL_OUTLINE);
    let line = iced::widget::row![title, chevron].align_y(iced::Alignment::Center);
    let line = crate::tap_area(line).on_press(on_toggle);
    if folded {
        container::Container::new(line)
            .style(panel_style)
            .padding(PANEL_OUTLINE)
    } else {
        footed(line, content, footer)
    }
}

fn footed_title<'a, Message: 'a>(
    title: impl text::IntoFragment<'a>,
) -> container::Container<'a, Message> {
    container::Container::new(heading(title)).padding(Padding {
        top: 4.0 - PANEL_OUTLINE + 2.0,
        right: CONTENT_INSET,
        bottom: 2.0,
        left: CONTENT_INSET,
    })
}

fn footed<'a, Message: 'a>(
    title: impl Into<Element<'a, Message>>,
    content: impl Into<Element<'a, Message>>,
    footer: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    let head = column![title.into(), rule::horizontal(1).style(heading_rule)].spacing(2);
    let content = container::Container::new(content).padding(Padding {
        top: 10.0,
        right: CONTENT_INSET,
        bottom: 8.0,
        left: CONTENT_INSET,
    });
    container::Container::new(crate::share_column(
        vec![head.into(), content.into(), footer.into()],
        1,
        0.0,
        0.0,
        0.0,
    ))
    .style(panel_style)
    .padding(PANEL_OUTLINE)
}

/// A titled panel whose body collapses behind a chevron, with an optional heading `action`:
/// its label, its message, and the tip it shows while greyed without one.
pub fn collapsible_panel<'a, Message: Clone + 'a>(
    title: impl text::IntoFragment<'a>,
    collapsed: bool,
    on_toggle: Message,
    action: Option<(&'a str, Option<Message>, &'a str)>,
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
    .push(action.map(|(label, message, tip)| {
        let greyed = message.is_none();
        let button = crate::button::link_button(label, message);
        if greyed {
            crate::tooltip(button, tip)
        } else {
            button.into()
        }
    }))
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
    footer_bar(secondary, primary, FOOTER_CORNER, FOOTER_CORNER)
}

/// Radius of a footer's corner that follows a rounded corner of the panel's outline.
pub(crate) const FOOTER_CORNER: f32 = RADIUS_XL - PANEL_OUTLINE;

/// A [`dialog_footer`] whose bottom corners round by `left` and `right`.
pub(crate) fn footer_bar<'a, Message: Clone + 'a>(
    secondary: (&'a str, Option<Message>),
    primary: (&'a str, Option<Message>),
    left: f32,
    right: f32,
) -> Element<'a, Message> {
    let action = |(label, on_press): (&'a str, Option<Message>), radius: Radius| {
        footer_button(
            text(label)
                .size(TEXT_BODY)
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .align_x(iced::Alignment::Center)
                .align_y(iced::Alignment::Center),
            on_press,
            radius,
        )
    };
    column![
        rule::horizontal(1).style(heading_rule),
        iced::widget::row![
            action(secondary, Radius::new(0).bottom_left(left)),
            rule::vertical(1).style(heading_rule),
            action(primary, Radius::new(0).bottom_right(right)),
        ]
        .height(crate::density::height(32.0)),
    ]
    .into()
}

/// A footer's button, filled only while hovered or pressed.
pub(crate) fn footer_button<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_press: Option<Message>,
    radius: Radius,
) -> Button<'a, Message> {
    button(content)
        .style(move |_theme, status| {
            let mut style = crate::theme::button_style(status, false, 0.0, 0.0);
            if matches!(status, button::Status::Active | button::Status::Disabled) {
                style.background = None;
            }
            style.border.radius = radius;
            style
        })
        .padding([0, 10])
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .on_press_maybe(on_press)
}

/// A [`footed_panel`] footer of one control, such as a lone `Close`, inset like the content.
pub fn lone_footer<'a, Message: 'a>(
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container::Container::new(control)
        .padding(Padding {
            top: 0.0,
            right: CONTENT_INSET,
            bottom: CONTENT_INSET,
            left: CONTENT_INSET,
        })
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

/// Non-blocking notice shown over a page, telling of something that went well.
pub fn notice_banner<'a, Message: 'a>(
    message: impl text::IntoFragment<'a>,
) -> container::Container<'a, Message> {
    container::Container::new(text(message).size(TEXT_BODY))
        .style(panel_style)
        .padding([6, 12])
}
