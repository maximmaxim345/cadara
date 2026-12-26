//! Tags: short words on a card, that filter a list or that can be taken off again.

use crate::button::{button, Button, Status};
use crate::density;
use crate::icon::Icon;
use crate::theme::{button_style, RADIUS_MD, TEXT_BODY, TEXT_SMALL};
use iced::widget::{container, row, text};
use iced::Element;

/// The widest a tag gets, a longer one ends in an ellipsis.
const MAX_WIDTH: f32 = 200.0;
/// Height of the cross on a [`removable_tag`].
const CROSS: f32 = 18.0;

/// A tag to read, in the size of a card's small print.
fn tag_label<'a, Message: 'a>(tag: impl Into<String>) -> Element<'a, Message> {
    outlined(
        crate::ellipsized(tag, TEXT_SMALL, MAX_WIDTH),
        iced::Padding::from([2.0, 8.0]),
    )
}

/// A tag that filters by itself on a press, filled while `active`.
pub fn tag_pill<'a, Message: Clone + 'a>(
    tag: impl Into<String>,
    active: bool,
    on_press: Message,
) -> Button<'a, Message> {
    button(crate::ellipsized(tag, TEXT_BODY, MAX_WIDTH))
        .style(move |_theme, status| button_style(status, active, 1.2, RADIUS_MD))
        .padding([density::padding(4.0, density::line(TEXT_BODY)), 10.0])
        .on_press(on_press)
}

/// A tag whose cross sends `on_remove`.
pub fn removable_tag<'a, Message: Clone + 'a>(
    tag: impl Into<String>,
    on_remove: Message,
) -> Element<'a, Message> {
    let tag = tag.into();
    let cross = crate::glyph_button(Icon::Close, Some(on_remove))
        .name(crate::words::controls_remove_tag(&tag));
    outlined(
        row![crate::ellipsized(tag, TEXT_BODY, MAX_WIDTH), cross]
            .spacing(2)
            .align_y(iced::Alignment::Center),
        iced::Padding::from([density::padding(2.0, CROSS), 4.0]).left(10.0),
    )
}

/// `tags` side by side, wrapping onto more lines where they don't fit.
pub fn tag_row<'a, Message: 'a>(
    tags: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    iced::widget::Row::with_children(tags)
        .spacing(4)
        .align_y(iced::Alignment::Center)
        .wrap()
        .vertical_spacing(4)
        .into()
}

/// The first `shown` of `tags` to read, and how many more there are.
#[must_use]
pub fn tag_labels<'a, Message: 'a>(tags: &[&String], shown: usize) -> Element<'a, Message> {
    let more = tags.len().saturating_sub(shown);
    let labels = tags.iter().take(shown).map(|tag| tag_label(tag.as_str()));
    tag_row(labels.chain((more > 0).then(|| text(format!("+{more}")).size(TEXT_SMALL).into())))
}

fn outlined<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    padding: iced::Padding,
) -> Element<'a, Message> {
    container(content)
        .padding(padding)
        .style(|_theme| {
            let style = button_style(Status::Active, false, 1.2, RADIUS_MD);
            container::Style {
                background: style.background,
                border: style.border,
                text_color: Some(style.text_color),
                shadow: style.shadow,
                snap: false,
            }
        })
        .into()
}
