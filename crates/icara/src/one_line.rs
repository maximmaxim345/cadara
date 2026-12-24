//! Keeps texts free of the characters that end a paragraph within a line, on which the text layout
//! panics between texts of different directions.

use iced::advanced::clipboard::{Clipboard, Kind};
use iced::advanced::input_method;
use iced::keyboard;
use iced::widget::text_input;
use iced::Event;
use std::borrow::Cow;
use std::ops::Range;

pub(crate) const fn ends_paragraph(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2029}')
}

/// `text` with every line break and other end of a paragraph as one space.
#[must_use]
pub fn one_line(text: &str) -> Cow<'_, str> {
    if text.contains(ends_paragraph) {
        Cow::Owned(text.replace("\r\n", " ").replace(ends_paragraph, " "))
    } else {
        Cow::Borrowed(text)
    }
}

/// `text` with each end of a paragraph as the `\n` that ends a line.
#[must_use]
pub fn lines(text: &str) -> Cow<'_, str> {
    let ends_line = |c| c != '\n' && ends_paragraph(c);
    if text.contains(ends_line) {
        Cow::Owned(text.replace("\r\n", "\n").replace(ends_line, "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// Where the byte offsets `range` into `text` lie in its [`lines`].
pub(crate) fn lines_range(text: &str, range: &Range<usize>) -> Range<usize> {
    let at = |offset: usize| lines(&text[..text.floor_char_boundary(offset)]).len();
    at(range.start)..at(range.end)
}

/// Where the byte offsets `range` into `text` lie in its [`one_line`].
pub(crate) fn one_line_range(text: &str, range: &Range<usize>) -> Range<usize> {
    let at = |offset: usize| one_line(&text[..text.floor_char_boundary(offset)]).len();
    at(range.start)..at(range.end)
}

/// The text input every field is built on, showing `value` on one line. The field wraps it in
/// [`crate::system_keyboard()`], which passes it no end of a paragraph either.
pub(crate) fn line_input<'a, Message: Clone>(
    placeholder: &str,
    value: &str,
) -> text_input::TextInput<'a, Message> {
    text_input(&one_line(placeholder), &one_line(value))
}

/// `event` with the text it types on one line.
pub(crate) fn one_line_event(event: &Event) -> Cow<'_, Event> {
    match event {
        Event::InputMethod(input_method::Event::Commit(text)) if text.contains(ends_paragraph) => {
            let text = one_line(text).into_owned();
            Cow::Owned(Event::InputMethod(input_method::Event::Commit(text)))
        }
        // The input drops the control characters keys type, such as the `\r` of Enter.
        Event::Keyboard(keyboard::Event::KeyPressed {
            text: Some(text), ..
        }) if text.contains('\u{2029}') => {
            let mut event = event.clone();
            if let Event::Keyboard(keyboard::Event::KeyPressed { text, .. }) = &mut event {
                *text = Some(" ".into());
            }
            Cow::Owned(event)
        }
        _ => Cow::Borrowed(event),
    }
}

/// A clipboard that reads its text on one line.
pub(crate) struct OneLine<'a>(pub &'a mut dyn Clipboard);

impl Clipboard for OneLine<'_> {
    fn read(&self, kind: Kind) -> Option<String> {
        // Pasting drops control characters, so the line break after a copied number goes.
        let text = self.0.read(kind)?.replace(char::is_control, "");
        Some(one_line(&text).into_owned())
    }

    fn write(&mut self, kind: Kind, contents: String) {
        self.0.write(kind, contents);
    }
}
