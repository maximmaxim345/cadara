//! Navigation chrome: breadcrumbs, search fields and their results.

use crate::button::{self, button};
use crate::icon::{icon, Icon};
use crate::theme::{
    ghost_button_style, panel_style, ACTIVE_FILL, DISABLED_INK, INK, OUTLINE, PANEL, RADIUS_LG,
    RADIUS_XL, TEXT_BODY, TEXT_CAPTION, TEXT_GLYPH, TEXT_LARGE, TEXT_ROW, TEXT_SMALL,
};
use iced::widget::{column, container, row, text, text_input};
use iced::{Background, Border, Element, Length, Shadow};

/// Clickable path segments after a `root` crumb the keyboard knows by its name, the last one is
/// plain text.
/// The segment `menu` counts after the root sends its message on a right press.
pub fn breadcrumb<'a, Message: Clone + 'a>(
    root: (&'a str, Element<'a, Message>, Message),
    segments: Vec<(String, Message)>,
    mut menu: Option<(usize, Message)>,
) -> Element<'a, Message> {
    let count = segments.len() + 1;
    let (name, root, open) = root;
    let labels = std::iter::once((name.to_owned(), root, open)).chain(segments.into_iter().map(
        |(label, message)| {
            let shown = text(label.clone()).size(TEXT_GLYPH).color(INK).into();
            (label, shown, message)
        },
    ));
    let mut crumbs = row![].spacing(10).align_y(iced::Alignment::Center);
    for (index, (name, label, message)) in labels.enumerate() {
        if index > 0 {
            crumbs = crumbs.push(text("/").size(18).color(INK));
        }
        let crumb: Element<'a, Message> = if index + 1 == count {
            container(label).padding([2, 4]).into()
        } else {
            button(label)
                .style(ghost_button_style)
                .padding([2, 4])
                .name(name)
                .on_press(message)
                .into()
        };
        crumbs = crumbs.push(match menu.take_if(|(at, _)| *at + 1 == index) {
            Some((_, open)) => crate::tap_area(crumb).on_right_press(open).into(),
            None => crumb,
        });
    }
    crumbs.into()
}

/// An outlined search field with a magnifier, built with [`search_field`].
pub struct SearchField<'a, Message> {
    placeholder: &'a str,
    value: &'a str,
    id: Option<iced::widget::Id>,
    on_input: Option<Box<dyn Fn(String) -> Message + 'a>>,
    on_submit: Option<Message>,
    on_escape: Option<Message>,
    scope: Option<(String, Message)>,
}

/// A search field showing `value`, or `placeholder` while it is empty.
#[must_use]
pub fn search_field<'a, Message>(placeholder: &'a str, value: &'a str) -> SearchField<'a, Message> {
    SearchField {
        placeholder,
        value,
        id: None,
        on_input: None,
        on_submit: None,
        on_escape: None,
        scope: None,
    }
}

impl<'a, Message> SearchField<'a, Message> {
    /// Names the text input, so focus operations can target it.
    #[must_use]
    pub fn id(mut self, id: impl Into<iced::widget::Id>) -> Self {
        self.id = Some(id.into());
        self
    }

    #[must_use]
    pub fn on_input(mut self, on_input: impl Fn(String) -> Message + 'a) -> Self {
        self.on_input = Some(Box::new(on_input));
        self
    }

    #[must_use]
    pub fn on_submit(mut self, message: Message) -> Self {
        self.on_submit = Some(message);
        self
    }

    /// Sends `message` on Esc while the field has the caret, which else only loses it.
    #[must_use]
    pub fn on_escape(mut self, message: Message) -> Self {
        self.on_escape = Some(message);
        self
    }

    /// Shows a chip with `label` before the input, removed by sending its message.
    #[must_use]
    pub fn scope(mut self, scope: Option<(String, Message)>) -> Self {
        self.scope = scope;
        self
    }
}

impl<'a, Message: Clone + 'a> From<SearchField<'a, Message>> for Element<'a, Message> {
    fn from(field: SearchField<'a, Message>) -> Self {
        let mut input = text_input(field.placeholder, field.value)
            .size(TEXT_LARGE)
            .padding([4, 2])
            .style(|theme, status| {
                let mut style = text_input::default(theme, status);
                style.background = Background::Color(PANEL);
                style.border = Border::default();
                style.placeholder = DISABLED_INK;
                style
            });
        if let Some(id) = field.id {
            input = input.id(id);
        }
        if let Some(on_input) = field.on_input {
            input = input.on_input(on_input);
        }
        if let Some(message) = field.on_submit {
            input = input.on_submit(message);
        }
        let mut content = row![icon(Icon::Search, 20.0, INK)]
            .spacing(8)
            .align_y(iced::Alignment::Center);
        if let Some((label, on_remove)) = field.scope {
            let name = label.clone();
            content = content.push(
                button(
                    row![text(label).size(TEXT_SMALL), icon(Icon::Close, 12.0, INK)]
                        .spacing(6)
                        .align_y(iced::Alignment::Center),
                )
                .style(|_theme, _status| button::Style {
                    background: Some(Background::Color(ACTIVE_FILL)),
                    text_color: INK,
                    border: Border {
                        radius: RADIUS_LG.into(),
                        ..Border::default()
                    },
                    shadow: Shadow::default(),
                    snap: false,
                })
                .padding([2, 8])
                .name(name)
                .on_press(on_remove),
            );
        }
        let input = match field.on_escape {
            Some(message) => crate::select_on_focus(input, None, None, Some(message)),
            None => input.into(),
        };
        container(content.push(crate::system_keyboard(input, field.value)))
            .padding([4, 12])
            .width(Length::Fill)
            .style(|_theme| container::Style {
                background: Some(Background::Color(PANEL)),
                border: Border {
                    color: OUTLINE,
                    width: 1.5,
                    radius: RADIUS_XL.into(),
                },
                ..container::Style::default()
            })
            .into()
    }
}

/// One entry of a [`results_dropdown`].
pub struct SearchResult<'a, Message> {
    pub preview: Element<'a, Message>,
    pub name: String,
    /// Marks the name with a pencil while the document keeps an open draft.
    pub kept: bool,
    /// Where the result lives, like `Personal / Engine / Parts`.
    pub location: String,
    pub highlighted: bool,
    /// Greys the result when `None`.
    pub on_press: Option<Message>,
}

/// Grouped search results under a search field, in a panel of their own.
pub fn results_dropdown<'a, Message: Clone + 'a>(
    groups: Vec<(&'a str, Vec<SearchResult<'a, Message>>)>,
    empty_message: &'a str,
) -> Element<'a, Message> {
    container(results_list(groups, empty_message))
        .style(panel_style)
        .padding(6)
        .width(Length::Fill)
        .into()
}

/// Grouped search results without a panel, a group with an empty title shown without one.
#[must_use]
pub fn results_list<'a, Message: Clone + 'a>(
    groups: Vec<(&'a str, Vec<SearchResult<'a, Message>>)>,
    empty_message: &'a str,
) -> Element<'a, Message> {
    let mut list = column![].spacing(2);
    let mut any = false;
    for (title, results) in groups {
        if results.is_empty() {
            continue;
        }
        any = true;
        list = list.push((!title.is_empty()).then(|| {
            container(text(title).size(TEXT_SMALL).color(DISABLED_INK)).padding(iced::Padding {
                top: 6.0,
                left: 8.0,
                right: 8.0,
                bottom: 2.0,
            })
        }));
        for result in results {
            let highlighted = result.highlighted;
            let name = result.name.clone();
            let ink = if result.on_press.is_some() {
                INK
            } else {
                DISABLED_INK
            };
            let content = row![
                result.preview,
                column![
                    row![]
                        .push(result.kept.then(|| icon(Icon::Draft, 14.0, INK)))
                        .push(text(result.name).size(TEXT_ROW).color(ink))
                        .spacing(4)
                        .align_y(iced::Alignment::Center),
                    text(result.location).size(TEXT_CAPTION).color(DISABLED_INK),
                ]
                .spacing(1),
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center);
            list = list.push(
                button(content)
                    .style(move |theme, status| {
                        let mut style = ghost_button_style(theme, status);
                        if highlighted {
                            style.background = Some(Background::Color(ACTIVE_FILL));
                        }
                        style
                    })
                    .padding([4, 8])
                    .width(Length::Fill)
                    .name(name)
                    .on_press_maybe(result.on_press),
            );
        }
    }
    if !any {
        list = list
            .push(container(text(empty_message).size(TEXT_BODY).color(DISABLED_INK)).padding(10));
    }
    list.width(Length::Fill).into()
}
