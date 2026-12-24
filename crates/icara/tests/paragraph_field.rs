use icara::system_keyboard::{Edit, Keyboard};
use icara::{Paragraph, ParagraphEdit};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::{operation, Tree};
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::keyboard::{self, key};
use iced::widget::text_editor::{Action, Edit as EditorEdit};
use iced::{event, touch, window, Element, Event, Font, Pixels, Point, Rectangle, Size};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

const FIELD: &str = "description";
const WINDOW: Size = Size::new(200.0, 300.0);

#[derive(Debug, Clone)]
enum Message {
    Edit(ParagraphEdit),
    Submit,
}

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

/// A field for `paragraph`, focused, that takes `events` one by one.
fn field(paragraph: &Paragraph, focused: bool, events: &[Event]) -> (Vec<Message>, event::Status) {
    let renderer = renderer();
    let mut element: Element<'_, Message> =
        icara::paragraph_field(FIELD, "", paragraph, Message::Edit, Message::Submit);
    let mut tree = Tree::new(&element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, WINDOW),
    );
    if focused {
        element.as_widget_mut().operate(
            &mut tree,
            Layout::new(&node),
            &renderer,
            &mut operation::focusable::focus(FIELD.into()),
        );
    }
    let mut messages = Vec::new();
    let mut status = event::Status::Ignored;
    for event in events {
        let mut shell = Shell::new(&mut messages);
        element.as_widget_mut().update(
            &mut tree,
            event,
            Layout::new(&node),
            mouse::Cursor::Available(Point::new(20.0, 12.0)),
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(WINDOW),
        );
        status = shell.event_status();
    }
    (messages, status)
}

fn press(key: keyboard::Key, text: Option<&str>, modifiers: keyboard::Modifiers) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
        location: keyboard::Location::Standard,
        modifiers,
        text: text.map(Into::into),
        repeat: false,
    })
}

#[test]
fn a_pasted_text_keeps_no_line_break() {
    let mut paragraph = Paragraph::new("Engine");
    let pasted = Arc::new(", six\r\ncylinders\nin line".to_owned());
    paragraph.edit(ParagraphEdit::Action(Action::Edit(EditorEdit::Paste(
        pasted,
    ))));
    assert_eq!(paragraph.text(), "Engine, six cylinders in line");
}

#[test]
fn a_pasted_paragraph_separator_beside_right_to_left_text_becomes_a_space() {
    for separator in ['\u{2029}', '\u{85}', '\u{1c}', '\u{1d}', '\u{1e}'] {
        let pasted = format!("Motor{separator}\u{5de}\u{5e0}\u{5d5}\u{5e2}");
        let mut paragraph = Paragraph::new("");
        paragraph.edit(ParagraphEdit::Action(Action::Edit(EditorEdit::Paste(
            Arc::new(pasted.clone()),
        ))));
        // Its layout panics on a line of two paragraphs running in two directions.
        field(&paragraph, false, &[]);
        assert_eq!(paragraph.text(), pasted.replace(separator, " "));
        field(&Paragraph::new(&pasted), false, &[]);
    }
}

#[test]
fn the_caret_of_the_system_keyboard_stays_in_place_behind_a_replaced_separator() {
    let mut paragraph = Paragraph::new("");
    let value = "a\u{2029}b\r\nc".to_owned();
    let end = value.len();
    paragraph.edit(ParagraphEdit::Replace {
        value,
        selection: end..end,
    });
    paragraph.edit(ParagraphEdit::Action(Action::Edit(EditorEdit::Insert('d'))));
    assert_eq!(paragraph.text(), "a b cd");
}

#[test]
fn enter_submits() {
    let enter = press(
        keyboard::Key::Named(key::Named::Enter),
        Some("\r"),
        keyboard::Modifiers::empty(),
    );
    let (messages, _) = field(&Paragraph::new("Engine"), true, &[enter]);
    assert!(
        matches!(messages.as_slice(), [Message::Submit]),
        "{messages:?}"
    );
}

#[test]
fn a_shortcut_the_field_does_not_know_stays_with_the_app() {
    let find = press(
        keyboard::Key::Character("f".into()),
        Some("f"),
        keyboard::Modifiers::COMMAND,
    );
    let (messages, status) = field(&Paragraph::new("Engine"), true, &[find]);
    assert!(messages.is_empty(), "{messages:?}");
    assert_eq!(status, event::Status::Ignored);
}

/// A keyboard on which the user types ` block` after what the field holds.
#[derive(Clone, Default)]
struct TypingKeyboard(Rc<RefCell<Option<String>>>);

impl Keyboard for TypingKeyboard {
    fn show(&self, _bounds: Rectangle) {}

    fn sync(&self, value: &str, _selection: Range<usize>) {
        *self.0.borrow_mut() = Some(format!("{value} block"));
    }

    fn hide(&self) {}

    fn take(&self) -> Option<Edit> {
        let value = self.0.borrow_mut().take()?;
        Some(Edit::Text {
            selection: value.len()..value.len(),
            value,
            typed: true,
        })
    }
}

#[test]
fn a_tap_opens_the_system_keyboard_which_types_into_the_paragraph() {
    icara::system_keyboard::install(TypingKeyboard::default());
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    let (id, position) = (touch::Finger(1), Point::new(20.0, 12.0));
    let mut paragraph = Paragraph::new("Engine");
    let (messages, _) = field(
        &paragraph,
        false,
        &[
            Event::Touch(touch::Event::FingerPressed { id, position }),
            Event::Touch(touch::Event::FingerLifted { id, position }),
            Event::Window(window::Event::RedrawRequested(iced::time::Instant::now())),
        ],
    );
    for message in messages {
        if let Message::Edit(edit) = message {
            paragraph.edit(edit);
        }
    }
    assert_eq!(paragraph.text(), "Engine block");
}

#[test]
fn a_long_text_takes_no_more_than_its_lines() {
    let renderer = renderer();
    let height = |content: &str| {
        let mut element: Element<'_, ()> = icara::ellipsized_lines(content, 14.0, 2);
        let mut tree = Tree::new(&element);
        let limits = layout::Limits::new(Size::ZERO, WINDOW);
        element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits)
            .size()
            .height
    };
    let one = height("Engine");
    let two = height("A small engine with six cylinders in line");
    assert!(two > one * 1.5, "the text did not wrap: {one} and {two}");
    let long = height(&"A small engine with six cylinders in line. ".repeat(5));
    assert!((long - two).abs() < 0.5, "{two} and {long}");
}

#[test]
fn a_paragraph_keeps_to_the_length_of_a_field() {
    let paste =
        |text: String| ParagraphEdit::Action(Action::Edit(EditorEdit::Paste(Arc::new(text))));
    let mut paragraph = Paragraph::new("ab");
    paragraph.edit(paste("\u{e9}".repeat(icara::MAX_INPUT)));
    assert_eq!(paragraph.text().len(), icara::MAX_INPUT);
    let full = paragraph.text();
    paragraph.edit(ParagraphEdit::Action(Action::Edit(EditorEdit::Insert('x'))));
    paragraph.edit(paste("more".into()));
    paragraph.edit(ParagraphEdit::Replace {
        value: format!("{full}x"),
        selection: 0..0,
    });
    assert!(paragraph.text() == full);
    paragraph.edit(ParagraphEdit::Action(Action::Edit(EditorEdit::Backspace)));
    assert_eq!(paragraph.text().len(), icara::MAX_INPUT - 2);
}
