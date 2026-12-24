//! A text field of several lines that grows with its text, for comments and notes.
//!
//! The app keeps the text in a [`TextAreaContent`] and hands it every [`TextAreaChange`] the
//! field sends. While the field has focus no command key reaches the app, so Ctrl+Z undoes
//! typing and nothing else.

use crate::one_line::{ends_paragraph, lines, lines_range};
use crate::theme::{ACCENT, DISABLED_INK, INK, OUTLINE, PANEL, RADIUS_SM, TEXT_SMALL};
use iced::keyboard::key::Named;
use iced::keyboard::Key;
use iced::widget::text_editor::{
    self, Action, Binding, Content, Cursor, Edit, KeyPress, Motion, Position, Status,
};
use iced::{Background, Border, Element};
use std::ops::Range;
use std::sync::Arc;

/// How many edits Ctrl+Z takes back at most.
const UNDO_STEPS: usize = 200;

/// What the user did in a [`text_area`].
#[derive(Debug, Clone, PartialEq)]
pub enum TextAreaChange {
    /// An edit, a caret move or a selection made with the mouse or the keys.
    Action(Action),
    /// The system keyboard left `value` in the field, with `selection` as byte offsets.
    Keyboard {
        value: String,
        selection: Range<usize>,
    },
    Undo,
    Redo,
}

/// The kind of the last edit, since edits of one kind in a row are undone together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Run {
    Word,
    Space,
    Removal,
    Keyboard,
}

type Snapshot = (String, Range<usize>);

/// The text of a [`text_area`] with its caret, selection and undo history.
#[derive(Debug, Default)]
pub struct TextAreaContent {
    content: Content,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    run: Option<Run>,
}

impl Clone for TextAreaContent {
    fn clone(&self) -> Self {
        Self {
            undo: self.undo.clone(),
            redo: self.redo.clone(),
            run: self.run,
            ..Self::selected(&self.text(), &self.selection())
        }
    }
}

impl TextAreaContent {
    /// `text` with the caret at its end.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let text = lines(text);
        Self::selected(&text, &(text.len()..text.len()))
    }

    fn selected(text: &str, selection: &Range<usize>) -> Self {
        let mut content = Self {
            content: Content::with_text(text),
            ..Self::default()
        };
        content.select(text, selection);
        content
    }

    /// The whole text, its lines separated by `\n`.
    #[must_use]
    pub fn text(&self) -> String {
        let lines: Vec<_> = self
            .content
            .lines()
            .map(|line| line.text.into_owned())
            .collect();
        lines.join("\n")
    }

    /// Whether the text holds nothing but spaces and empty lines.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.content.lines().all(|line| line.text.trim().is_empty())
    }

    /// The selection as byte offsets into [`Self::text`], empty at the caret without one.
    #[must_use]
    pub fn selection(&self) -> Range<usize> {
        let cursor = self.content.cursor();
        let caret = self.offset(cursor.position);
        let anchor = cursor.selection.map_or(caret, |at| self.offset(at));
        caret.min(anchor)..caret.max(anchor)
    }

    /// Makes the change the field sent.
    pub fn apply(&mut self, change: TextAreaChange) {
        match change {
            TextAreaChange::Action(action) => self.act(action),
            TextAreaChange::Keyboard { value, selection } => {
                let selection = lines_range(&value, &selection);
                let value = lines(&value);
                if value != self.text() {
                    self.remember(Some(Run::Keyboard));
                }
                self.put(&value, &selection);
            }
            TextAreaChange::Undo => {
                if let Some((text, selection)) = self.undo.pop() {
                    self.redo.push((self.text(), self.selection()));
                    self.put(&text, &selection);
                }
                self.run = None;
            }
            TextAreaChange::Redo => {
                if let Some((text, selection)) = self.redo.pop() {
                    self.undo.push((self.text(), self.selection()));
                    self.put(&text, &selection);
                }
                self.run = None;
            }
        }
    }

    fn act(&mut self, action: Action) {
        match &action {
            Action::Edit(edit) => self.remember(match edit {
                Edit::Insert(c) if c.is_whitespace() => Some(Run::Space),
                Edit::Insert(_) => Some(Run::Word),
                Edit::Backspace | Edit::Delete => Some(Run::Removal),
                _ => None,
            }),
            Action::Scroll { .. } => {}
            _ => self.run = None,
        }
        self.content.perform(match action {
            Action::Edit(Edit::Paste(text)) => {
                Action::Edit(Edit::Paste(Arc::new(lines(&text).into_owned())))
            }
            Action::Edit(Edit::Insert(c)) if ends_paragraph(c) => Action::Edit(Edit::Enter),
            action => action,
        });
    }

    /// Keeps the text for undo before an edit, once for all edits of a run.
    fn remember(&mut self, run: Option<Run>) {
        let goes_on = run.is_some() && run == self.run
            || (self.run, run) == (Some(Run::Word), Some(Run::Space));
        self.run = run;
        self.redo.clear();
        if goes_on {
            return;
        }
        if self.undo.len() == UNDO_STEPS {
            self.undo.remove(0);
        }
        self.undo.push((self.text(), self.selection()));
    }

    fn put(&mut self, text: &str, selection: &Range<usize>) {
        if text == self.text() {
            // Moving the caret alone would keep the selection.
            self.content.perform(Action::Move(Motion::DocumentStart));
        } else {
            self.content.perform(Action::SelectAll);
            self.content
                .perform(Action::Edit(Edit::Paste(Arc::new(text.to_owned()))));
        }
        self.select(text, selection);
    }

    fn select(&mut self, text: &str, selection: &Range<usize>) {
        let end = position(text, selection.end);
        let start = position(text, selection.start);
        self.content.move_to(Cursor {
            position: end,
            selection: (start != end).then_some(start),
        });
    }

    fn offset(&self, at: Position) -> usize {
        let before: usize = self
            .content
            .lines()
            .take(at.line)
            .map(|line| line.text.len() + 1)
            .sum();
        before + at.column
    }
}

/// The line and the byte in it at the byte `offset` of `text`.
fn position(text: &str, offset: usize) -> Position {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &text[..offset];
    Position {
        line: before.matches('\n').count(),
        column: offset - before.rfind('\n').map_or(0, |at| at + 1),
    }
}

/// A field of several lines, built with [`text_area`].
pub struct TextArea<'a, Message> {
    id: iced::widget::Id,
    placeholder: &'a str,
    content: &'a TextAreaContent,
    on_change: Box<dyn Fn(TextAreaChange) -> Message + 'a>,
    on_submit: Option<Message>,
    max_height: f32,
}

/// A field for `content` that shows `placeholder` while empty and grows with its lines.
pub fn text_area<'a, Message>(
    id: impl Into<iced::widget::Id>,
    placeholder: &'a str,
    content: &'a TextAreaContent,
    on_change: impl Fn(TextAreaChange) -> Message + 'a,
) -> TextArea<'a, Message> {
    TextArea {
        id: id.into(),
        placeholder,
        content,
        on_change: Box::new(on_change),
        on_submit: None,
        max_height: 140.0,
    }
}

impl<Message> TextArea<'_, Message> {
    /// Sends `message` on Ctrl+Enter or Cmd+Enter, since Enter starts a new line.
    #[must_use]
    pub fn on_submit(mut self, message: Option<Message>) -> Self {
        self.on_submit = message;
        self
    }

    /// Scrolls the text once it is `height` tall.
    #[must_use]
    pub const fn max_height(mut self, height: f32) -> Self {
        self.max_height = height;
        self
    }
}

/// What a key does in the field. Commands it does not know do nothing, so none reaches the app.
fn binding<Message: Clone>(
    press: KeyPress,
    on_change: &dyn Fn(TextAreaChange) -> Message,
    on_submit: Option<&Message>,
) -> Option<Binding<Message>> {
    if !matches!(press.status, Status::Focused { .. }) {
        return None;
    }
    let modifiers = press.modifiers;
    if crate::modifiers::primary_held(modifiers) && !modifiers.alt() {
        let nothing = || Some(Binding::Sequence(Vec::new()));
        match press.key.to_latin(press.physical_key) {
            Some('z') if modifiers.shift() => {
                return Some(Binding::Custom(on_change(TextAreaChange::Redo)))
            }
            Some('z') => return Some(Binding::Custom(on_change(TextAreaChange::Undo))),
            Some('y') => return Some(Binding::Custom(on_change(TextAreaChange::Redo))),
            // On a Mac Ctrl with a letter moves the caret, as in its other text fields.
            Some(_) if !modifiers.command() => {
                return Binding::from_key_press(press).or_else(nothing);
            }
            Some('a' | 'c' | 'v' | 'x') => {}
            Some(_) => return nothing(),
            None => {
                if press.key == Key::Named(Named::Enter) {
                    return on_submit.map_or_else(nothing, |m| Some(Binding::Custom(m.clone())));
                }
            }
        }
    }
    Binding::from_key_press(press)
}

impl<'a, Message: Clone + 'a> From<TextArea<'a, Message>> for Element<'a, Message> {
    fn from(area: TextArea<'a, Message>) -> Self {
        let on_change: Arc<dyn Fn(TextAreaChange) -> Message + 'a> = Arc::from(area.on_change);
        let (on_key, on_keyboard) = (on_change.clone(), on_change.clone());
        let on_submit = area.on_submit;
        let editor = text_editor::TextEditor::new(&area.content.content)
            .id(area.id)
            .placeholder(area.placeholder)
            .size(TEXT_SMALL)
            .padding([
                crate::density::padding(4.0, crate::density::line(TEXT_SMALL)),
                6.0,
            ])
            .max_height(area.max_height)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
            .on_action(move |action| on_change(TextAreaChange::Action(action)))
            .key_binding(move |press| binding(press, &*on_key, on_submit.as_ref()))
            .style(|_theme, status| {
                let focused = matches!(status, Status::Focused { .. });
                text_editor::Style {
                    background: Background::Color(PANEL),
                    border: Border {
                        color: if focused { ACCENT } else { OUTLINE },
                        width: if focused { 1.5 } else { 1.0 },
                        radius: RADIUS_SM.into(),
                    },
                    placeholder: DISABLED_INK,
                    value: INK,
                    selection: ACCENT,
                }
            });
        crate::system_keyboard::system_keyboard_lines(
            editor,
            area.content.text(),
            area.content.selection(),
            move |value, selection| on_keyboard(TextAreaChange::Keyboard { value, selection }),
        )
    }
}
