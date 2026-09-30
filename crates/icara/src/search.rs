//! Navigation chrome: breadcrumbs, search fields and their results.

use crate::icon::{icon, Icon};
use crate::theme::{panel_style, ACTIVE_FILL, DISABLED_INK, HOVER_FILL, INK, OUTLINE, PANEL};
use iced::widget::{button, column, container, row, text, text_input};
use iced::{Background, Border, Element, Length, Shadow};

fn plain_button_style(_theme: &iced::Theme, status: button::Status) -> button::Style {
    button::Style {
        background: matches!(status, button::Status::Hovered | button::Status::Pressed)
            .then_some(Background::Color(HOVER_FILL)),
        text_color: INK,
        border: Border {
            radius: 6.0.into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

/// Clickable path segments after a `root` crumb, the last one is plain text.
pub fn breadcrumb<'a, Message: Clone + 'a>(
    root: (Element<'a, Message>, Message),
    segments: Vec<(String, Message)>,
) -> Element<'a, Message> {
    let count = segments.len() + 1;
    let labels = std::iter::once(root).chain(
        segments
            .into_iter()
            .map(|(label, message)| (text(label).size(17).color(INK).into(), message)),
    );
    let mut crumbs = row![].spacing(10).align_y(iced::Alignment::Center);
    for (index, (label, message)) in labels.enumerate() {
        if index > 0 {
            crumbs = crumbs.push(text("/").size(18).color(INK));
        }
        crumbs = crumbs.push(if index + 1 == count {
            container(label).padding([2, 4]).into()
        } else {
            Element::from(
                button(label)
                    .style(plain_button_style)
                    .padding([2, 4])
                    .on_press(message),
            )
        });
    }
    crumbs.into()
}

/// An outlined search field with a magnifier and an optional removable scope chip.
pub fn search_field<'a, Message: Clone + 'a>(
    id: impl Into<iced::widget::Id>,
    placeholder: &str,
    value: &str,
    on_input: impl Fn(String) -> Message + 'a,
    on_submit: Message,
    scope: Option<(String, Message)>,
) -> Element<'a, Message> {
    let input = text_input(placeholder, value)
        .id(id)
        .on_input(on_input)
        .on_submit(on_submit)
        .size(15)
        .padding([4, 2])
        .style(|theme, status| {
            let mut style = text_input::default(theme, status);
            style.background = Background::Color(PANEL);
            style.border = Border::default();
            style.placeholder = DISABLED_INK;
            style
        });
    let mut content = row![icon(Icon::Search, 20.0, INK)]
        .spacing(8)
        .align_y(iced::Alignment::Center);
    if let Some((label, on_remove)) = scope {
        content = content.push(
            button(
                row![text(label).size(12), text("\u{2715}").size(11)]
                    .spacing(6)
                    .align_y(iced::Alignment::Center),
            )
            .style(|_theme, _status| button::Style {
                background: Some(Background::Color(ACTIVE_FILL)),
                text_color: INK,
                border: Border {
                    radius: 10.0.into(),
                    ..Border::default()
                },
                shadow: Shadow::default(),
                snap: false,
            })
            .padding([2, 8])
            .on_press(on_remove),
        );
    }
    container(content.push(input))
        .padding([4, 12])
        .width(Length::Fill)
        .style(|_theme| container::Style {
            background: Some(Background::Color(PANEL)),
            border: Border {
                color: OUTLINE,
                width: 1.5,
                radius: 12.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// One entry of a [`results_dropdown`].
pub struct SearchResult<'a, Message> {
    pub preview: Element<'a, Message>,
    pub name: String,
    /// Where the result lives, like `Personal / Engine / Parts`.
    pub location: String,
    pub highlighted: bool,
    pub on_press: Message,
}

/// Grouped search results under a search field.
pub fn results_dropdown<'a, Message: Clone + 'a>(
    groups: Vec<(&'static str, Vec<SearchResult<'a, Message>>)>,
    empty_message: &'a str,
) -> Element<'a, Message> {
    let mut list = column![].spacing(2);
    let mut any = false;
    for (title, results) in groups {
        if results.is_empty() {
            continue;
        }
        any = true;
        list = list.push(container(text(title).size(12).color(DISABLED_INK)).padding(
            iced::Padding {
                top: 6.0,
                left: 8.0,
                right: 8.0,
                bottom: 2.0,
            },
        ));
        for result in results {
            let highlighted = result.highlighted;
            let content = row![
                result.preview,
                column![
                    text(result.name).size(14).color(INK),
                    text(result.location).size(11).color(DISABLED_INK),
                ]
                .spacing(1),
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center);
            list = list.push(
                button(content)
                    .style(move |theme, status| {
                        let mut style = plain_button_style(theme, status);
                        if highlighted {
                            style.background = Some(Background::Color(ACTIVE_FILL));
                        }
                        style
                    })
                    .padding([4, 8])
                    .width(Length::Fill)
                    .on_press(result.on_press),
            );
        }
    }
    if !any {
        list = list.push(container(text(empty_message).size(13).color(DISABLED_INK)).padding(10));
    }
    container(list)
        .style(panel_style)
        .padding(6)
        .width(Length::Fill)
        .into()
}
