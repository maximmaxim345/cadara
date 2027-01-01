//! Floating panels: framed, titled surfaces.

use crate::button::{self, button, Button};
use crate::theme::{
    error_banner_style, panel_style, INK, OUTLINE, PANEL_OUTLINE, RADIUS_SM, RADIUS_XL, TEXT_BODY,
    TEXT_HEADING,
};
use iced::border::Radius;
use iced::widget::{column, container, rule, text};
use iced::{Element, Padding};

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
pub(crate) const CONTENT_INSET: f32 = 4.0 - PANEL_OUTLINE + 8.0;
pub(crate) const CONTENT_TOP: f32 = 10.0;
pub(crate) const CONTENT_BOTTOM: f32 = 8.0;

/// A [`panel`] with `footer` across its bottom from edge to edge, such as a [`dialog_footer`],
/// whose `content` gives up height first so the footer stays in a short window.
pub fn footed_panel<'a, Message: 'a>(
    title: impl text::IntoFragment<'a>,
    content: impl Into<Element<'a, Message>>,
    footer: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    let content = container::Container::new(content).padding(Padding {
        top: CONTENT_TOP,
        right: CONTENT_INSET,
        bottom: CONTENT_BOTTOM,
        left: CONTENT_INSET,
    });
    footed_panel_edge_to_edge(heading(title), content, footer)
}

/// A [`footed_panel`] whose `content` shows its title, where a window is too low for a line of its
/// own. A field in the content keeps its focus from one to the other.
pub fn untitled_footed_panel<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    footer: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    let content = container::Container::new(content).padding(Padding {
        top: CONTENT_TOP,
        right: CONTENT_INSET,
        bottom: CONTENT_BOTTOM,
        left: CONTENT_INSET,
    });
    under_head(iced::widget::space(), content, footer)
}

/// A [`footed_panel`] whose `content` brings its own space to the outline.
pub(crate) fn footed_panel_edge_to_edge<'a, Message: 'a>(
    title: impl Into<Element<'a, Message>>,
    content: impl Into<Element<'a, Message>>,
    footer: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    // What the dialog is for, which a control on the page may be called too.
    let title = footed_title(title).id(crate::NO_CONTROL);
    footed(title, content, footer)
}

/// A [`footed_panel`] that a press on its title line folds to that line and opens again.
pub fn folding_footed_panel<'a, Message: Clone + 'a>(
    title: impl text::IntoFragment<'a>,
    folded: bool,
    on_toggle: Message,
    content: impl Into<Element<'a, Message>>,
    footer: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    let title = title.into_fragment();
    let chevron = crate::button::fold_button(folded, on_toggle.clone()).name(title.clone());
    let title = footed_title(heading(title)).width(iced::Length::Fill);
    // Its own background stays clear of the rounded corner.
    let chevron = container::Container::new(chevron).padding(4.0 - PANEL_OUTLINE);
    let line = iced::widget::row![title, chevron].align_y(iced::Alignment::Center);
    let line = crate::tap_area(line).on_press(on_toggle);
    if folded {
        container::Container::new(line)
            .style(panel_style)
            .padding(PANEL_OUTLINE)
    } else {
        let content = container::Container::new(content).padding(Padding {
            top: CONTENT_TOP,
            right: CONTENT_INSET,
            bottom: CONTENT_BOTTOM,
            left: CONTENT_INSET,
        });
        footed(line, content, footer)
    }
}

fn footed_title<'a, Message: 'a>(
    title: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    container::Container::new(title).padding(Padding {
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
    under_head(head, content, footer)
}

/// `content` between `head` and `footer` in a panel's outline, giving up height first.
fn under_head<'a, Message: 'a>(
    head: impl Into<Element<'a, Message>>,
    content: impl Into<Element<'a, Message>>,
    footer: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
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

/// A panel's title with room for what follows at the right.
fn title_row<'a, Message: 'a>(
    title: impl text::IntoFragment<'a>,
) -> iced::widget::Row<'a, Message> {
    iced::widget::row![
        container::Container::new(heading(title)).padding([2, 8]),
        iced::widget::space().width(iced::Length::Fill),
    ]
    .align_y(iced::Alignment::Center)
}

/// The action of a panel's title: its label, its message, and its tip while greyed without one.
fn title_action<'a, Message: Clone + 'a>(
    (label, message, tip): (&'a str, Option<Message>, &'a str),
) -> Element<'a, Message> {
    let greyed = message.is_none();
    let button =
        container::Container::new(crate::button::link_button(label, message)).id(crate::CONTROL);
    if greyed {
        crate::tooltip(button, tip)
    } else {
        button.into()
    }
}

/// A panel with nothing in it yet: its title and the `action` that adds to it, as in
/// [`collapsible_panel`].
pub fn title_panel<'a, Message: Clone + 'a>(
    title: impl text::IntoFragment<'a>,
    action: (&'a str, Option<Message>, &'a str),
) -> container::Container<'a, Message> {
    container::Container::new(
        title_row(title)
            .push(title_action(action))
            .height(title_height()),
    )
    .style(panel_style)
    .padding(4)
}

/// Height of a panel's title row.
fn title_height() -> f32 {
    crate::density::height(crate::density::line(TEXT_HEADING) + 4.0)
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
    let title = title.into_fragment();
    let name = title.clone();
    let header = title_row(title)
        .push(action.map(title_action))
        .push(crate::button::fold_button(collapsed, on_toggle).name(name));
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

/// Height of a [`collapsible_panel`] that shows `rows` tree rows.
#[must_use]
pub fn height_of_rows(rows: u8) -> f32 {
    let title = title_height();
    let row = crate::density::height(crate::tree_row::ROW_HEIGHT);
    // The outline's padding, the line under the title with the space around it, the body's padding.
    f32::from(rows).mul_add(row, 8.0 + title + 5.0 + 16.0)
}

/// An open panel whose title row ends in `controls`, like a list its rows are being picked in.
pub fn controls_panel<'a, Message: 'a>(
    title: impl text::IntoFragment<'a>,
    controls: impl Into<Element<'a, Message>>,
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    let header = iced::widget::row![
        container::Container::new(heading(title)).padding([2, 8]),
        iced::widget::space().width(iced::Length::Fill),
        controls.into(),
    ]
    .align_y(iced::Alignment::Center);
    container::Container::new(
        column![
            header,
            rule::horizontal(1).style(heading_rule),
            container::Container::new(content).padding(8),
        ]
        .spacing(2),
    )
    .style(panel_style)
    .padding(4)
}

/// A panel folded to its title row, which shows `count` unless zero and opens on a press.
pub fn folded_panel<'a, Message: Clone + 'a>(
    title: impl text::IntoFragment<'a>,
    count: usize,
    on_open: Message,
) -> container::Container<'a, Message> {
    let title = title.into_fragment();
    let name = title.clone();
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
        crate::button::fold_button(true, on_open.clone()).name(name),
    ]
    .spacing(4)
    .align_y(iced::Alignment::Center);
    container::Container::new(crate::tap_area(header).on_press(on_open))
        .style(crate::theme::panel_style)
        .padding(4)
}

/// A captioned control row of a dialog.
pub fn caption<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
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
    column![
        rule::horizontal(1).style(heading_rule),
        iced::widget::row![
            footer_action(secondary, Radius::new(0).bottom_left(FOOTER_CORNER)),
            rule::vertical(1).style(heading_rule),
            footer_action(primary, Radius::new(0).bottom_right(FOOTER_CORNER)),
        ]
        .height(crate::density::height(32.0)),
    ]
    .into()
}

/// Radius of a footer's corner that follows a rounded corner of the panel's outline.
pub(crate) const FOOTER_CORNER: f32 = RADIUS_XL - PANEL_OUTLINE;

/// A footer's action, greyed without a message, with its corners rounded by `radius`.
fn footer_action<'a, Message: Clone + 'a>(
    (label, on_press): (impl Into<text::Fragment<'a>>, Option<Message>),
    radius: Radius,
) -> Button<'a, Message> {
    let label = label.into();
    let named = text(label.clone())
        .size(TEXT_BODY)
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .align_x(iced::Alignment::Center)
        .align_y(iced::Alignment::Center);
    let named = match on_press {
        Some(_) => container(named),
        None => container(named).id(crate::point_out::GREYED),
    };
    footer_button(named, on_press, radius).name(label)
}

/// The [`dialog_footer`] of a dialog Enter accepts, its bottom corners rounded by `left` and `right`.
///
/// The keyboard reaches `accept` before `cancel`, also while it is greyed, so the control after
/// the last input never discards the dialog.
pub(crate) fn accept_bar<'a, Message: Clone + 'a>(
    cancel: (&'a str, Option<Message>),
    accept: (&'a str, Option<Message>),
    left: f32,
    right: f32,
) -> Element<'a, Message> {
    let cancel = footer_action(cancel, Radius::new(0).bottom_left(left)).takes_enter(true);
    let accept = footer_action(accept, Radius::new(0).bottom_right(right))
        .takes_enter(true)
        .greyed_too(true);
    action_first(cancel, accept)
}

/// The [`dialog_footer`] of a dialog with one `action`, its bottom corners rounded by `left` and
/// `right`.
pub(crate) fn action_bar<'a, Message: Clone + 'a>(
    action: (&'a str, Option<Message>),
    left: f32,
    right: f32,
) -> Element<'a, Message> {
    let radius = Radius::new(0).bottom_left(left).bottom_right(right);
    column![
        rule::horizontal(1).style(heading_rule),
        container(footer_action(action, radius)).height(crate::density::height(32.0)),
    ]
    .into()
}

/// A [`dialog_footer`] whose `action`, like Export, the keyboard reaches before `cancel`, also
/// while it is greyed, for a dialog Enter doesn't accept.
pub fn action_footer<'a, Message: Clone + 'a>(
    cancel: (&'a str, Option<Message>),
    action: (impl Into<text::Fragment<'a>>, Option<Message>),
) -> Element<'a, Message> {
    action_first(
        footer_action(cancel, Radius::new(0).bottom_left(FOOTER_CORNER)),
        footer_action(action, Radius::new(0).bottom_right(FOOTER_CORNER)).greyed_too(true),
    )
}

/// `cancel` left and `action` right, which the keyboard reaches first.
fn action_first<'a, Message: Clone + 'a>(
    cancel: Button<'a, Message>,
    action: Button<'a, Message>,
) -> Element<'a, Message> {
    column![
        rule::horizontal(1).style(heading_rule),
        crate::action_row::action_row(
            cancel,
            rule::vertical(1).style(heading_rule),
            action,
            crate::density::height(32.0),
        ),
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
        .font(crate::fonts::SERIF_SEMIBOLD)
        .size(TEXT_HEADING)
        .color(INK)
        .wrapping(text::Wrapping::WordOrGlyph)
}

/// Non-blocking error notice shown over a page.
pub fn error_banner<'a, Message: 'a>(
    message: impl text::IntoFragment<'a>,
) -> container::Container<'a, Message> {
    container::Container::new(crate::focus::alert(text(message).size(TEXT_BODY)))
        .style(error_banner_style)
        .padding([6, 12])
}

/// Non-blocking notice shown over a page, telling of something that went well.
pub fn notice_banner<'a, Message: 'a>(
    message: impl text::IntoFragment<'a>,
) -> container::Container<'a, Message> {
    container::Container::new(crate::focus::alert(text(message).size(TEXT_BODY)))
        .style(panel_style)
        .padding([6, 12])
}
