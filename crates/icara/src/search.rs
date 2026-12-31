//! Navigation chrome: breadcrumbs, search fields and their results.

use crate::button::{self, button};
use crate::icon::{icon, Icon};
use crate::inline_text::{cut_to, MAX_INPUT};
use crate::theme::{
    ghost_button_style, panel_style, ACTIVE_FILL, DIMMED_INK, DISABLED_INK, INK, OUTLINE, PANEL,
    RADIUS_LG, RADIUS_XL, TEXT_BODY, TEXT_CAPTION, TEXT_GLYPH, TEXT_LARGE, TEXT_ROW, TEXT_SMALL,
};
use iced::widget::{column, container, row, text, text_input};
use iced::{Background, Border, Color, Element, Length, Shadow};

/// Clickable path segments after a `root` crumb the keyboard knows by its name, the last one is
/// plain text.
/// The segment `menu` counts after the root sends its message on a right press.
///
/// The path takes the width it is given. The longest names give way where it doesn't fit, the last
/// one only down to about 12 letters while the others have room to, each cut with an ellipsis and
/// whole in its tip.
pub fn breadcrumb<'a, Message: Clone + 'a>(
    root: (&'a str, Element<'a, Message>, Message),
    segments: Vec<(String, Message)>,
    menu: Option<(usize, Message)>,
) -> Element<'a, Message> {
    let (name, root, open_root) = root;
    let alone = segments.is_empty();
    let root = if alone {
        crumb(name.to_owned(), root, None)
    } else {
        // Taller than a name, so padded like one it would not fit the header.
        crate::touch_target(
            button(root)
                .name(name)
                .style(ghost_button_style)
                .padding([2.0, CRUMB_PAD / 2.0])
                .on_press(open_root),
        )
    };
    let path = iced::widget::responsive(move |room| {
        #[allow(clippy::cast_precision_loss, reason = "a path has few segments")]
        let names = (-separator_width()).mul_add(segments.len() as f32, room.width);
        let widths: Vec<f32> = (segments.iter())
            .map(|(label, _)| crate::text_width(label, TEXT_GLYPH))
            .collect();
        let (others, last_name) = name_widths(&widths, names);
        let mut path = row![].spacing(CRUMB_GAP).align_y(iced::Alignment::Center);
        for (index, (label, open)) in segments.iter().enumerate() {
            let last = index + 1 == segments.len();
            let widest = if last { last_name } else { others };
            let shown = crate::cut_line(label, TEXT_GLYPH, crate::TEXT_FONT, widest);
            let crumb = crumb(label.clone(), shown, (!last).then(|| open.clone()));
            path = path
                .push(text("/").size(SEPARATOR_SIZE).color(INK))
                .push(match &menu {
                    Some((at, menu)) if *at == index => {
                        crate::tap_area(crumb).on_right_press(menu.clone()).into()
                    }
                    _ => crumb,
                });
        }
        path.into()
    })
    .height(Length::Shrink);
    row![root, path]
        .spacing(if alone { 0.0 } else { CRUMB_GAP })
        .align_y(iced::Alignment::Center)
        .into()
}

const SEPARATOR_SIZE: f32 = 18.0;
const CRUMB_GAP: f32 = 10.0;
/// Left and right padding of a crumb together.
const CRUMB_PAD: f32 = 8.0;
/// The narrowest a name of a path gets, room for its ellipsis and two letters.
const LEAST_NAME: f32 = 32.0;
/// What the last name of a path keeps before the others, about 12 letters.
const KEPT_NAME: f32 = 110.0;

/// Width a name of a path takes beside its letters, with the separator before it.
fn separator_width() -> f32 {
    crate::text_width("/", SEPARATOR_SIZE) + 2.0f32.mul_add(CRUMB_GAP, CRUMB_PAD)
}

/// Width `count` names of a path take after its root with room for about 12 letters each.
#[must_use]
pub fn breadcrumb_room(count: usize) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "a path has few segments")]
    let count = count as f32;
    count * (separator_width() + KEPT_NAME)
}

/// The widths the names before the last one of `widths` and the last one are cut to in `room`.
fn name_widths(widths: &[f32], room: f32) -> (f32, f32) {
    let shared = share_width(widths, room).max(LEAST_NAME);
    let Some((last, others)) = widths.split_last() else {
        return (shared, shared);
    };
    #[allow(clippy::cast_precision_loss, reason = "a path has few segments")]
    let spare = LEAST_NAME.mul_add(-(others.len() as f32), room);
    let kept = last.min(KEPT_NAME).min(spare).max(shared);
    if kept > shared {
        (share_width(others, room - kept).max(LEAST_NAME), kept)
    } else {
        (shared, shared)
    }
}

/// One `name` of a path shown as `label`, a button sending `open` or plain text without it.
fn crumb<'a, Message: Clone + 'a>(
    name: String,
    label: Element<'a, Message>,
    open: Option<Message>,
) -> Element<'a, Message> {
    match open {
        Some(open) => button(crate::hit_area::touch_wide(label, CRUMB_PAD / 2.0))
            .style(ghost_button_style)
            .padding([
                crate::density::padding(2.0, crate::density::line(TEXT_GLYPH)),
                CRUMB_PAD / 2.0,
            ])
            .name(name)
            .on_press(open)
            .into(),
        None => container(label).padding([2.0, CRUMB_PAD / 2.0]).into(),
    }
}

/// The width the widest of `widths` are cut to so that all of them fit `room`.
fn share_width(widths: &[f32], room: f32) -> f32 {
    let mut widths = widths.to_vec();
    widths.sort_by(f32::total_cmp);
    let (mut left, mut over) = (room, widths.len());
    for width in widths {
        #[allow(clippy::cast_precision_loss, reason = "a path has few segments")]
        let share = left / over as f32;
        if width > share {
            return share;
        }
        left -= width;
        over -= 1;
    }
    f32::INFINITY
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
    width: Option<f32>,
}

/// The widest the label of a scope chip gets, so the typed text keeps room beside it.
const SCOPE_WIDTH: f32 = 130.0;
/// What a search field with a scope chip needs beside its label, with room for a word.
const BESIDE_SCOPE: f32 = 144.0;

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
        width: None,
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

    /// Makes the field `width` wide, which shortens the label of the scope chip in a narrow one.
    /// It fills its place without.
    #[must_use]
    pub const fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
}

impl<'a, Message: Clone + 'a> From<SearchField<'a, Message>> for Element<'a, Message> {
    fn from(field: SearchField<'a, Message>) -> Self {
        let mut input = crate::one_line::line_input(field.placeholder, field.value)
            .size(TEXT_LARGE)
            .padding([
                crate::density::padding(4.0, crate::density::line(TEXT_LARGE)),
                2.0,
            ])
            .style(|theme, status| {
                let mut style = text_input::default(theme, status);
                style.background = Background::Color(Color::TRANSPARENT);
                style.border = Border::default();
                style.placeholder = DIMMED_INK;
                style
            });
        if let Some(id) = field.id {
            input = input.id(id);
        }
        if let Some(on_input) = field.on_input {
            input = input.on_input(cut_to(MAX_INPUT, field.value, on_input));
        }
        if let Some(message) = field.on_submit {
            input = input.on_submit(message);
        }
        let mut content = row![icon(Icon::Search, 20.0, INK)]
            .spacing(8)
            .align_y(iced::Alignment::Center);
        let scope_width = field.width.map_or(SCOPE_WIDTH, |width| {
            (width - BESIDE_SCOPE).clamp(LEAST_NAME, SCOPE_WIDTH)
        });
        if let Some((label, on_remove)) = field.scope {
            content = content.push(crate::touch_target(
                button(
                    row![
                        crate::cut_line(&label, TEXT_SMALL, crate::TEXT_FONT, scope_width),
                        icon(Icon::Close, 12.0, INK)
                    ]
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
                .name(label.clone())
                .on_press(on_remove),
            ));
        }
        let input = match field.on_escape {
            Some(message) => crate::select_on_focus(input, None, None, Some(message)),
            None => input.into(),
        };
        let rim = if crate::density::touch() { 0.0 } else { 4.0 };
        container(content.push(crate::focus::field(
            field.placeholder,
            field.value,
            crate::system_keyboard(input, field.value),
        )))
        .padding([rim, 12.0])
        .width(field.width.map_or(Length::Fill, Length::Fixed))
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
    /// The key that does the same, shown at the right edge.
    pub key: Option<&'static str>,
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

/// Container of the highlighted result, for scrolling it into view with [`crate::show_field()`].
pub const HIGHLIGHTED_RESULT: &str = "highlighted-search-result";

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
            container(text(title).size(TEXT_SMALL).color(DIMMED_INK)).padding(iced::Padding {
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
                    text(result.location).size(TEXT_CAPTION).color(DIMMED_INK),
                ]
                .spacing(1)
                .width(Length::Fill),
            ]
            .push(
                result
                    .key
                    .map(|key| text(key).size(TEXT_SMALL).color(DIMMED_INK)),
            )
            .spacing(10)
            .align_y(iced::Alignment::Center);
            let item = container(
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
            list = list.push(if highlighted {
                item.id(HIGHLIGHTED_RESULT)
            } else {
                item
            });
        }
    }
    if !any {
        list =
            list.push(container(text(empty_message).size(TEXT_BODY).color(DIMMED_INK)).padding(10));
    }
    list.width(Length::Fill).into()
}
