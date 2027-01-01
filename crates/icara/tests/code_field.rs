//! Typing, pasting and clicking in the boxes of a code.

use icara::system_keyboard::{Edit, Keyboard};
use icara::CodeSigns;
use iced::advanced::clipboard::{self, Clipboard};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::{operation, Tree};
use iced::advanced::{layout, mouse, Layout, Shell};
use iced::keyboard::{self, key, Key, Modifiers};
use iced::{touch, window, Element, Event, Pixels, Point, Rectangle, Size};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

const SIGNS: CodeSigns = CodeSigns {
    allowed: b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789",
    groups: &[4, 4],
};
const ROOM: Size = Size::new(300.0, 60.0);

type Synced = Option<(String, Range<usize>)>;

/// What the system keyboard was given last, and the edit it makes next.
#[derive(Clone, Default)]
struct Typing {
    synced: Rc<RefCell<Synced>>,
    edit: Rc<RefCell<Option<Edit>>>,
}

impl Keyboard for Typing {
    fn show(&self, _bounds: Rectangle) {}

    fn sync(&self, value: &str, selection: Range<usize>) {
        *self.synced.borrow_mut() = Some((value.to_owned(), selection));
    }

    fn hide(&self) {}

    fn take(&self) -> Option<Edit> {
        self.edit.borrow_mut().take()
    }
}

struct Copied(String);

impl Clipboard for Copied {
    fn read(&self, _kind: clipboard::Kind) -> Option<String> {
        Some(self.0.clone())
    }

    fn write(&mut self, _kind: clipboard::Kind, contents: String) {
        self.0 = contents;
    }
}

/// A focused field in an app that keeps what it reads.
struct Field {
    value: String,
    /// The texts the app got.
    typed: Vec<String>,
    submitted: usize,
    copied: Copied,
    tree: Tree,
    renderer: iced::Renderer,
}

impl Field {
    fn holding(value: &str) -> Self {
        icara::pointer::note_kind(icara::pointer::Kind::Mouse);
        icara::fonts::load();
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            icara::fonts::SANS,
            Pixels(16.0),
            Some("tiny-skia"),
        ));
        let mut field = Self {
            value: value.to_owned(),
            typed: Vec::new(),
            submitted: 0,
            copied: Copied(String::new()),
            tree: Tree::empty(),
            renderer: renderer.expect("tiny-skia renders headless"),
        };
        let mut element = field.element();
        field.tree = Tree::new(&element);
        let node = field.lay_out(&mut element);
        element.as_widget_mut().operate(
            &mut field.tree,
            Layout::new(&node),
            &field.renderer,
            &mut operation::focusable::focus("code".into()),
        );
        field
    }

    fn element(&self) -> Element<'static, Option<String>> {
        icara::code_field(SIGNS, "code", &self.value, Some, None)
    }

    fn lay_out(&mut self, element: &mut Element<'static, Option<String>>) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, ROOM);
        let widget = element.as_widget_mut();
        widget.layout(&mut self.tree, &self.renderer, &limits)
    }

    fn event_at(&mut self, event: &Event, cursor: mouse::Cursor) {
        let mut element = self.element();
        self.tree.diff(&element);
        let node = self.lay_out(&mut element);
        let mut messages = Vec::new();
        element.as_widget_mut().update(
            &mut self.tree,
            event,
            Layout::new(&node),
            cursor,
            &self.renderer,
            &mut self.copied,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(ROOM),
        );
        for message in messages {
            if let Some(typed) = message {
                self.value = SIGNS.read(&typed);
                self.typed.push(typed);
            } else {
                self.submitted += 1;
            }
        }
    }

    fn event(&mut self, event: impl Into<Event>) {
        self.event_at(&event.into(), mouse::Cursor::Unavailable);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        let text = match &key {
            Key::Character(text) if modifiers.is_empty() => Some(text.clone()),
            _ => None,
        };
        self.event(Event::Keyboard(keyboard::Event::ModifiersChanged(
            modifiers,
        )));
        self.event(Event::Keyboard(keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: keyboard::Location::Standard,
            modifiers,
            text,
            repeat: false,
        }));
        self.event(Event::Keyboard(keyboard::Event::ModifiersChanged(
            Modifiers::empty(),
        )));
    }

    fn types(&mut self, text: &str) {
        for sign in text.chars() {
            self.press(
                Key::Character(sign.to_string().into()),
                Modifiers::default(),
            );
        }
    }

    fn named(&mut self, key: key::Named) {
        self.press(Key::Named(key), Modifiers::default());
    }

    fn command(&mut self, key: &str) {
        self.press(Key::Character(key.into()), Modifiers::COMMAND);
    }

    fn pastes(&mut self, text: &str) {
        text.clone_into(&mut self.copied.0);
        self.command("v");
    }

    /// Where the middle of box `i` lies.
    fn middle(&mut self, i: u8) -> Point {
        let mut element = self.element();
        self.tree.diff(&element);
        let size = self.lay_out(&mut element).size();
        // Six gaps of 4 px and one of 14.
        let width = (size.width - 38.0) / 8.0;
        let wider = if i < 4 { 0.0 } else { 10.0 };
        let x = f32::from(i).mul_add(width + 4.0, width / 2.0 + wider);
        Point::new(x, size.height / 2.0)
    }

    fn moves(&mut self, position: Point) {
        let moved = Event::Mouse(mouse::Event::CursorMoved { position });
        self.event_at(&moved, mouse::Cursor::Available(position));
    }

    /// Clicks box `i` as a hand does, which moves a little.
    fn clicks(&mut self, i: u8) {
        let at = self.middle(i);
        let button = mouse::Button::Left;
        let cursor = mouse::Cursor::Available(at);
        self.event_at(&Event::Mouse(mouse::Event::ButtonPressed(button)), cursor);
        self.moves(Point::new(at.x + 2.0, at.y + 1.0));
        self.event_at(&Event::Mouse(mouse::Event::ButtonReleased(button)), cursor);
    }
}

#[test]
fn only_signs_of_a_code_get_in() {
    let mut field = Field::holding("");
    field.types("4k7-p w");
    assert_eq!(field.value, "4K7PW");
    field.types("o0iI1.ß");
    assert_eq!(field.value, "4K7PW");
    field.types("q2ma");
    assert_eq!(field.value, "4K7PWQ2M");
    field.named(key::Named::Enter);
    assert_eq!(field.submitted, 1);
}

#[test]
fn the_caret_stays_where_a_sign_was_left_out() {
    let mut field = Field::holding("4K7P");
    field.named(key::Named::ArrowLeft);
    field.named(key::Named::ArrowLeft);
    field.types("o0");
    field.types("w");
    assert_eq!(field.value, "4KW7P");
    field.named(key::Named::Backspace);
    field.named(key::Named::Backspace);
    assert_eq!(field.value, "47P");
}

#[test]
fn a_click_on_a_box_goes_to_its_sign_or_behind_the_last() {
    for i in 0..8 {
        let mut field = Field::holding("4K7PW");
        field.clicks(i);
        field.types("x");
        let mut expected = "4K7PW".to_owned();
        expected.insert(usize::from(i.min(5)), 'X');
        assert_eq!(field.value, expected, "box {i}");
    }
}

#[test]
fn a_sign_typed_into_a_full_code_takes_the_place_of_the_marked_one() {
    let mut field = Field::holding("4K7PWQ2M");
    field.types("x");
    assert_eq!(field.value, "4K7PWQ2M", "nothing goes past the end");
    field.clicks(3);
    field.types("x");
    assert_eq!(field.value, "4K7XWQ2M");
    field.types("y");
    assert_eq!(field.value, "4K7XYQ2M");
}

#[test]
fn a_whole_code_pasted_replaces_what_was_typed() {
    for before in ["", "4", "4K7PW", "ABCDEFGH"] {
        let mut field = Field::holding(before);
        field.pastes("4K7P-WQ2M, over wss://meet.example");
        assert_eq!(field.value, "4K7PWQ2M", "after {before:?}");
        assert!(field.typed[0].ends_with(", over wss://meet.example"));
    }
    let mut field = Field::holding("4K");
    field.pastes("7p wq");
    assert_eq!(field.value, "4K7PWQ");
}

#[test]
fn a_selection_is_dragged_copied_and_typed_over() {
    let mut field = Field::holding("4K7PWQ2M");
    let (from, to) = (field.middle(1), field.middle(4));
    let button = mouse::Button::Left;
    let press = Event::Mouse(mouse::Event::ButtonPressed(button));
    field.event_at(&press, mouse::Cursor::Available(from));
    field.moves(to);
    field.command("c");
    assert_eq!(field.copied.0, "K7P");
    field.types("x");
    assert_eq!(field.value, "4XWQ2M");
    field.command("a");
    field.named(key::Named::Backspace);
    assert_eq!(field.value, "");
}

#[test]
fn the_system_keyboard_gets_back_what_the_boxes_hold() {
    let keyboard = Typing::default();
    icara::system_keyboard::install(keyboard.clone());
    let mut field = Field::holding("4K7P");
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    let at = field.middle(2);
    let id = touch::Finger(1);
    for event in [
        touch::Event::FingerPressed { id, position: at },
        touch::Event::FingerLifted { id, position: at },
    ] {
        field.event_at(&Event::Touch(event), mouse::Cursor::Available(at));
    }
    let redraw = || window::Event::RedrawRequested(iced::time::Instant::now());
    let synced = |text: &str, at| Some((text.to_owned(), at..at));
    field.event(Event::Window(redraw()));
    assert_eq!(*keyboard.synced.borrow(), synced("4K7P", 2));

    for (edited, at, held, caret) in [
        ("4Ko7P", 3, "4K7P", 2),
        ("4Kx7P", 3, "4KX7P", 3),
        ("4KX7PWQ2", 8, "4KX7PWQ2", 8),
        ("4KmX7PWQ2", 3, "4KM7PWQ2", 3),
        ("4K7P WQ2M", 9, "4K7PWQ2M", 8),
    ] {
        *keyboard.edit.borrow_mut() = Some(Edit::Text {
            value: edited.to_owned(),
            selection: at..at,
            typed: true,
        });
        field.event(Event::Window(redraw()));
        field.event(Event::Window(redraw()));
        assert_eq!(field.value, held, "after {edited}");
        let last = keyboard.synced.borrow().clone();
        if edited == held {
            continue;
        }
        assert_eq!(last, synced(held, caret), "after {edited}");
    }
}

#[test]
fn the_canvas_clipboard_keeps_a_selection_on_failure_and_takes_a_whole_code() {
    use icara::canvas_clipboard as page;
    page::install();
    let mut field = Field::holding("4K7PWQ2M");
    field.clicks(3);
    field.command("a");
    assert!(page::copy(false, |text| text == "4K7PWQ2M"));
    assert!(!page::copy(true, |_| false));
    assert!(!page::paste(String::new()));
    field.moves(Point::ORIGIN);
    assert_eq!(field.value, "4K7PWQ2M");
    assert!(page::copy(true, |text| text == "4K7PWQ2M"));
    field.moves(Point::ORIGIN);
    assert_eq!(field.value, "");
    field.types("ABC");
    assert!(page::paste("4K7P-WQ2M, over wss://meet.example".into()));
    field.moves(Point::ORIGIN);
    assert_eq!(field.value, "4K7PWQ2M");
    assert!(field
        .typed
        .last()
        .unwrap()
        .ends_with(", over wss://meet.example"));
    drop(field);
    assert!(!page::active());

    // The first group read out and typed, then the whole invitation pasted over it.
    let mut field = Field::holding("4K7P");
    field.clicks(3);
    field.command("a");
    let invitation = "4K7P-WQ2M, signaling service wss://meet.example";
    field.moves(Point::ORIGIN);
    assert!(page::paste(invitation.into()));
    field.moves(Point::ORIGIN);
    assert_eq!(field.value, "4K7PWQ2M");
    assert_eq!(field.typed.last().unwrap(), invitation);
}
