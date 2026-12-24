//! The parts of a card that guides the user: text naming controls, and marks for its steps.

use crate::theme::{
    ACCENT, HOVER_FILL, INK, OUTLINE, PANEL, RADIUS_XS, SUCCESS, TEXT_BODY, TEXT_SMALL,
};
use crate::Icon;
use iced::widget::text::{LineHeight, Span};
use iced::widget::{container, rich_text, row, space};
use iced::{Border, Element, Padding};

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
                    .padding(Padding::from([1.0, 0.0]))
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
