//! The parts of a card that guides the user: text naming controls, and marks for its steps.

use crate::density;
use crate::theme::{
    button_style, ACCENT, HOVER_FILL, INK, OUTLINE, PANEL, RADIUS_XS, SUCCESS, TEXT_BODY,
    TEXT_SMALL,
};
use crate::Icon;
use iced::widget::text::{LineHeight, Span};
use iced::widget::{container, rich_text, row, space};
use iced::{Border, Element, Padding};

/// Space between two words of a [`guide_links`].
const WORD_GAP: f32 = 4.0;
/// Space between two of its lines.
const LINE_GAP: f32 = 3.0;

/// How far a box around a label ends inside its line, so boxes on two lines stay apart.
const INSET: f32 = 1.0;

/// Side of the mark of a step.
const MARK: f32 = 10.0;

/// A piece of a guide's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuidePiece<'a> {
    Words(&'a str),
    /// The label of a control, which `[label]` marks in the text.
    Control(&'a str),
}

/// The pieces of `text`, a control for each `[label]` in it.
#[must_use]
pub fn guide_pieces(text: &str) -> Vec<GuidePiece<'_>> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while let Some((words, control, after)) = rest.split_once('[').and_then(|(words, tail)| {
        tail.split_once(']')
            .map(|(label, after)| (words, label, after))
    }) {
        if !words.is_empty() {
            pieces.push(GuidePiece::Words(words));
        }
        pieces.push(GuidePiece::Control(control));
        rest = after;
    }
    if !rest.is_empty() {
        pieces.push(GuidePiece::Words(rest));
    }
    pieces
}

/// Wrapping body text with each `[label]` in `text` drawn as a small button.
#[must_use]
pub fn guide_text<'a, Message: 'a>(text: &str) -> Element<'a, Message> {
    let spans: Vec<Span<'a, (), iced::Font>> = guide_pieces(text)
        .into_iter()
        .map(|piece| match piece {
            GuidePiece::Words(words) => Span::new(words.to_owned()),
            // The spaces that don't break leave room for the outline and keep the label on one line.
            GuidePiece::Control(label) => {
                Span::new(format!("\u{a0}{}\u{a0}", label.replace(' ', "\u{a0}")))
                    .background(HOVER_FILL)
                    .border(Border {
                        color: OUTLINE,
                        width: 1.0,
                        radius: RADIUS_XS.into(),
                    })
                    .padding(Padding::from([-INSET, 0.0]))
            }
        })
        .collect();
    rich_text(spans)
        .size(TEXT_BODY)
        .line_height(LineHeight::Relative(1.45))
        .color(INK)
        .width(iced::Length::Fill)
        .into()
}

/// A [`guide_text`] whose controls are small buttons, each sending `on_press` of its label.
#[must_use]
pub fn guide_links<'a, Message: Clone + 'a>(
    text: &str,
    on_press: impl Fn(&str) -> Message,
) -> Element<'a, Message> {
    let word = |word: &str| -> Element<'a, Message> {
        iced::widget::text(word.to_owned())
            .size(TEXT_BODY)
            .color(INK)
            .into()
    };
    let link = |label: &str| {
        let button = crate::button::button(iced::widget::text(label.to_owned()).size(TEXT_BODY))
            .style(|_theme, status| button_style(status, false, 1.0, RADIUS_XS))
            .padding(if density::touch() { [5, 8] } else { [1, 5] })
            .on_press(on_press(label));
        crate::finger_tap(button)
    };
    // What no space parts stays on one line, such as a button and the comma after it.
    let mut groups: Vec<Vec<Element<'a, Message>>> = Vec::new();
    let mut parted = true;
    let mut push = |parted: bool, element| match groups.last_mut() {
        Some(group) if !parted => group.push(element),
        _ => groups.push(vec![element]),
    };
    for piece in guide_pieces(text) {
        match piece {
            GuidePiece::Control(label) => push(std::mem::take(&mut parted), link(label)),
            GuidePiece::Words(words) => {
                parted |= words.starts_with(char::is_whitespace);
                for one in words.split_whitespace() {
                    push(std::mem::replace(&mut parted, true), word(one));
                }
                parted = words.ends_with(char::is_whitespace);
            }
        }
    }
    let groups = groups
        .into_iter()
        .map(|group| row(group).align_y(iced::Alignment::Center).into());
    row(groups)
        .spacing(WORD_GAP)
        .align_y(iced::Alignment::Center)
        .width(iced::Length::Fill)
        .wrap()
        .vertical_spacing(LINE_GAP)
        .into()
}

/// How a step's mark draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideMark {
    Done,
    Current,
    Open,
}

/// A mark for each step of a guide in a row, with `count` at its end.
pub fn guide_marks<'a, Message: 'a>(
    marks: impl IntoIterator<Item = GuideMark>,
    count: String,
) -> Element<'a, Message> {
    let mark = |mark: GuideMark| -> Element<'a, Message> {
        if mark == GuideMark::Done {
            return crate::icon(Icon::Check, MARK + 4.0, SUCCESS);
        }
        let (fill, color) = if mark == GuideMark::Current {
            (ACCENT, OUTLINE)
        } else {
            (PANEL, OUTLINE)
        };
        container(
            container(space().width(MARK).height(MARK)).style(move |_theme| container::Style {
                background: Some(fill.into()),
                border: Border {
                    color,
                    width: 1.0,
                    radius: (MARK / 2.0).into(),
                },
                ..container::Style::default()
            }),
        )
        .padding(2)
        .into()
    };
    row(marks.into_iter().map(mark))
        .push(space().width(iced::Length::Fill))
        .push(
            iced::widget::text(count)
                .size(TEXT_SMALL)
                .color(crate::theme::DIMMED_INK),
        )
        .spacing(3)
        .align_y(iced::Alignment::Center)
        .into()
}
