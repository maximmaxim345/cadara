//! In-place editing of one paragraph of text that wraps.

use crate::inline_text::MAX_INPUT;
use crate::theme::{OUTLINE, PANEL, RADIUS_SM, TEXT_BODY};
use iced::keyboard::{key::Named, Key};
use iced::widget::text_editor::{self, Action, Binding, Content, Cursor, Edit, Position};
use iced::{Background, Border, Element};
use std::ops::Range;
use std::sync::Arc;

/// The text of a [`paragraph_field`] being edited, with its caret and selection.
#[derive(Debug, Clone)]
pub struct Paragraph(Content);

/// What the user did in a [`paragraph_field`], for [`Paragraph::edit`].
#[derive(Debug, Clone)]
pub enum ParagraphEdit {
    Action(Action),
    /// The system keyboard left this text, with `selection` as byte offsets into it.
    Replace {
        value: String,
        selection: Range<usize>,
    },
}

impl Paragraph {
    /// `text` with the caret at its end.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let text = one_line(text);
        let end = text.len();
        let mut content = Content::with_text(&text);
        content.move_to(cursor(end..end));
        Self(content)
    }

    #[must_use]
    pub fn text(&self) -> String {
        self.0.text()
    }

    /// Takes over an edit. Line breaks become spaces, since a paragraph has none, and what does not
    /// fit into [`MAX_INPUT`] bytes is left out.
    pub fn edit(&mut self, edit: ParagraphEdit) {
        let room = || MAX_INPUT.saturating_sub(self.text().len() - self.selection().len());
        match edit {
            ParagraphEdit::Action(Action::Edit(Edit::Enter)) => {}
            ParagraphEdit::Action(Action::Edit(Edit::Insert(c))) if room() < c.len_utf8() => {}
            ParagraphEdit::Action(Action::Edit(Edit::Paste(text))) => {
                let mut text = one_line(&text);
                text.truncate(text.floor_char_boundary(room()));
                let text = Edit::Paste(Arc::new(text));
                self.0.perform(Action::Edit(text));
            }
            // The system keyboard leaves the whole text, so a longer one loses what was added.
            ParagraphEdit::Replace { value, .. }
                if value.len() > MAX_INPUT.max(self.text().len()) => {}
            ParagraphEdit::Action(action) => self.0.perform(action),
            ParagraphEdit::Replace { value, selection } => {
                self.0 = Content::with_text(&one_line(&value));
                let at = |offset| {
                    value
                        .get(..offset)
                        .map_or(0, |before| one_line(before).len())
                };
                self.0
                    .move_to(cursor(at(selection.start)..at(selection.end)));
            }
        }
    }

    /// The caret or selection as byte offsets into the text.
    pub(crate) fn selection(&self) -> Range<usize> {
        let cursor = self.0.cursor();
        let caret = cursor.position.column;
        let other = cursor.selection.map_or(caret, |s| s.column);
        caret.min(other)..caret.max(other)
    }
}

/// `text` with every line break and other end of a paragraph as one space. The text layout
/// panics on a line of two paragraphs that run in different directions.
fn one_line(text: &str) -> String {
    let ends = |c| matches!(c, '\n' | '\r' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2029}');
    text.replace("\r\n", " ").replace(ends, " ")
}

fn cursor(selection: Range<usize>) -> Cursor {
    let at = |column| Position { line: 0, column };
    Cursor {
        position: at(selection.end),
        selection: (!selection.is_empty()).then(|| at(selection.start)),
    }
}

/// A field for `paragraph` that wraps and grows with its text. Enter sends `on_submit`.
pub fn paragraph_field<'a, Message: Clone + 'a>(
    id: impl Into<iced::widget::Id>,
    placeholder: &'a str,
    paragraph: &'a Paragraph,
    on_edit: impl Fn(ParagraphEdit) -> Message + Clone + 'a,
    on_submit: Message,
) -> Element<'a, Message> {
    let edit = on_edit.clone();
    let editor = text_editor::TextEditor::new(&paragraph.0)
        .id(id)
        .placeholder(placeholder)
        .on_action(move |action| edit(ParagraphEdit::Action(action)))
        .key_binding(move |press| {
            if press.key == Key::Named(Named::Enter) {
                return matches!(press.status, text_editor::Status::Focused { .. })
                    .then(|| Binding::Custom(on_submit.clone()));
            }
            // A shortcut the field has no use for belongs to the app.
            let shortcut = press.modifiers.command();
            Binding::from_key_press(press)
                .filter(|binding| !(shortcut && matches!(binding, Binding::Insert(_))))
        })
        .size(TEXT_BODY)
        .padding([4, 6])
        .min_height(64)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        .style(|theme, status| {
            let mut style = text_editor::default(theme, status);
            style.background = Background::Color(PANEL);
            style.border = Border {
                color: OUTLINE,
                width: 1.0,
                radius: RADIUS_SM.into(),
            };
            style
        });
    crate::system_keyboard::paragraph_keyboard(editor, paragraph, on_edit)
}
