//! What a [`icara::text_area`] does with keys, the mouse, the clipboard and a system keyboard.

use icara::system_keyboard::{Edit, Keyboard};
use icara::{TextAreaChange, TextAreaContent};
use iced::advanced::clipboard::{self, Clipboard};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::{operation, Tree};
use iced::advanced::{layout, mouse, Layout, Shell};
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{self, Key, Location, Modifiers};
use iced::{touch, window, Element, Event, Font, Pixels, Point, Rectangle, Size};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

const SIZE: Size = Size::new(200.0, 300.0);

#[derive(Debug, Clone, PartialEq)]
enum Message {
    Change(TextAreaChange),
    Submit,
}

#[derive(Default)]
struct FakeClipboard(Option<String>);

impl Clipboard for FakeClipboard {
    fn read(&self, _kind: clipboard::Kind) -> Option<String> {
        self.0.clone()
    }

    fn write(&mut self, _kind: clipboard::Kind, contents: String) {
        self.0 = Some(contents);
    }
}

/// A field in an app that applies its changes like the real one.
struct Field {
    content: TextAreaContent,
    tree: Tree,
    renderer: iced::Renderer,
    clipboard: FakeClipboard,
    submitted: usize,
    /// Whether the last event stayed in the field.
    captured: bool,
    modifiers: Modifiers,
}

fn element(content: &TextAreaContent) -> Element<'_, Message> {
    icara::text_area("comment", "Write a comment", content, Message::Change)
        .on_submit(Some(Message::Submit))
        .into()
}

impl Field {
    fn new(text: &str) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        let content = TextAreaContent::new(text);
        let tree = Tree::new(element(&content));
        Self {
            content,
            tree,
            renderer,
            clipboard: FakeClipboard::default(),
            submitted: 0,
            captured: false,
            modifiers: Modifiers::empty(),
        }
    }

    fn focused(text: &str) -> Self {
        let mut field = Self::new(text);
        let mut element = element(&field.content);
        let node = element.as_widget_mut().layout(
            &mut field.tree,
            &field.renderer,
            &layout::Limits::new(Size::ZERO, SIZE),
        );
        element.as_widget_mut().operate(
            &mut field.tree,
            Layout::new(&node),
            &field.renderer,
            &mut operation::focusable::focus::<()>("comment".into()),
        );
        drop(element);
        field
    }

    fn height(&mut self) -> f32 {
        let mut element = element(&self.content);
        element.as_widget_mut().diff(&mut self.tree);
        let node = element.as_widget_mut().layout(
            &mut self.tree,
            &self.renderer,
            &layout::Limits::new(Size::ZERO, SIZE),
        );
        node.size().height
    }

    /// The pixels of the field without its caret.
    fn drawn(&mut self) -> Vec<u8> {
        self.height();
        let mut element = element(&self.content);
        element.as_widget_mut().diff(&mut self.tree);
        let node = element.as_widget_mut().layout(
            &mut self.tree,
            &self.renderer,
            &layout::Limits::new(Size::ZERO, SIZE),
        );
        let bounds = Rectangle::with_size(SIZE);
        iced::advanced::Renderer::reset(&mut self.renderer, bounds);
        element.as_widget().draw(
            &Tree::new(&element),
            &mut self.renderer,
            &iced::Theme::Light,
            &iced::advanced::renderer::Style {
                text_color: iced::Color::BLACK,
            },
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &bounds,
        );
        self.renderer
            .screenshot(Size::new(200, 300), 1.0, iced::Color::WHITE)
    }

    fn event_at(&mut self, event: &Event, cursor: mouse::Cursor) {
        let mut messages = Vec::new();
        {
            let mut element = element(&self.content);
            element.as_widget_mut().diff(&mut self.tree);
            let node = element.as_widget_mut().layout(
                &mut self.tree,
                &self.renderer,
                &layout::Limits::new(Size::ZERO, SIZE),
            );
            let mut shell = Shell::new(&mut messages);
            element.as_widget_mut().update(
                &mut self.tree,
                event,
                Layout::new(&node),
                cursor,
                &self.renderer,
                &mut self.clipboard,
                &mut shell,
                &Rectangle::with_size(SIZE),
            );
            self.captured = shell.is_event_captured();
        }
        for message in messages {
            match message {
                Message::Change(change) => self.content.apply(change),
                Message::Submit => self.submitted += 1,
            }
        }
    }

    fn event(&mut self, event: &Event) {
        self.event_at(event, mouse::Cursor::Unavailable);
    }

    fn redraw(&mut self) {
        self.event(&Event::Window(window::Event::RedrawRequested(
            iced::time::Instant::now(),
        )));
    }

    fn press(&mut self, key: Key, code: Code, modifiers: Modifiers, text: Option<&str>) {
        if modifiers != self.modifiers {
            self.modifiers = modifiers;
            self.event(&Event::Keyboard(keyboard::Event::ModifiersChanged(
                modifiers,
            )));
        }
        self.event(&Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat: false,
        }));
    }

    fn write(&mut self, text: &str) {
        for c in text.chars() {
            let c = c.to_string();
            self.press(
                Key::Character(c.as_str().into()),
                Code::KeyQ,
                Modifiers::empty(),
                Some(&c),
            );
        }
    }

    fn named(&mut self, named: Named, modifiers: Modifiers) {
        self.press(Key::Named(named), Code::F35, modifiers, None);
    }

    fn command(&mut self, letter: &str, code: Code, more: Modifiers) {
        self.press(
            Key::Character(letter.into()),
            code,
            Modifiers::COMMAND | more,
            None,
        );
    }
}

#[test]
fn typing_with_enter_makes_lines_and_the_field_grows() {
    let mut field = Field::focused("");
    let one = field.height();
    field.write("The wall is thin");
    field.named(Named::Enter, Modifiers::empty());
    field.write("Make it 3 mm");
    assert_eq!(field.content.text(), "The wall is thin\nMake it 3 mm");
    assert!(field.height() > one, "two lines are as tall as one");
    assert_eq!(field.submitted, 0);
    let many = TextAreaContent::new(&"line\n".repeat(60));
    let mut tall = Field::new("");
    tall.content = many;
    assert!(
        tall.height() < 160.0,
        "a long text is as tall as {}",
        tall.height()
    );
}

#[test]
fn every_line_shows_after_the_field_grew() {
    let text = "The wall is\nthin here\nand there";
    let mut fresh = Field::new(text);
    let shown = fresh.drawn();
    assert_ne!(shown, Field::new("\n\n").drawn(), "the text does not draw");

    let mut typed = Field::focused("");
    for line in ["The wall is", "thin here", "and there"] {
        if !typed.content.is_blank() {
            typed.named(Named::Enter, Modifiers::empty());
        }
        typed.write(line);
        typed.redraw();
    }
    assert_eq!(typed.content.text(), text);
    assert!(
        typed.drawn() == shown,
        "typed lines scrolled out of the field"
    );

    let mut pasted = Field::focused("");
    pasted.redraw();
    pasted.clipboard.0 = Some(text.to_owned());
    pasted.command("v", Code::KeyV, Modifiers::empty());
    pasted.redraw();
    assert!(
        pasted.drawn() == shown,
        "pasted lines scrolled out of the field"
    );

    pasted.command("z", Code::KeyZ, Modifiers::empty());
    pasted.redraw();
    pasted.command("y", Code::KeyY, Modifiers::empty());
    pasted.redraw();
    assert!(
        pasted.drawn() == shown,
        "redone lines scrolled out of the field"
    );
}

#[test]
fn shift_and_the_arrows_select_and_typing_replaces_the_selection() {
    let mut field = Field::focused("one\ntwo");
    field.named(Named::ArrowLeft, Modifiers::SHIFT);
    field.named(Named::ArrowLeft, Modifiers::SHIFT);
    assert_eq!(field.content.selection(), 5..7);
    field.named(Named::ArrowUp, Modifiers::SHIFT);
    assert_eq!(field.content.selection(), 1..7);
    field.write("x");
    assert_eq!(field.content.text(), "ox");
    assert_eq!(field.content.selection(), 2..2);
}

#[test]
fn copy_cut_and_paste_keep_the_lines() {
    let mut field = Field::focused("one\ntwo");
    field.command("a", Code::KeyA, Modifiers::empty());
    assert_eq!(field.content.selection(), 0..7);
    field.command("x", Code::KeyX, Modifiers::empty());
    assert_eq!(field.content.text(), "");
    assert_eq!(field.clipboard.0.as_deref(), Some("one\ntwo"));
    field.command("v", Code::KeyV, Modifiers::empty());
    assert_eq!(field.content.text(), "one\ntwo");
    field.clipboard.0 = Some("\r\nthree\rfour".to_owned());
    field.command("v", Code::KeyV, Modifiers::empty());
    assert_eq!(field.content.text(), "one\ntwo\nthree\nfour");
}

#[test]
fn undo_takes_back_a_word_at_a_time_and_redo_brings_it_back() {
    let mut field = Field::focused("");
    field.write("thin wall");
    field.command("z", Code::KeyZ, Modifiers::empty());
    assert_eq!(field.content.text(), "thin ");
    field.command("z", Code::KeyZ, Modifiers::empty());
    assert_eq!(field.content.text(), "");
    assert!(field.captured);
    field.command("z", Code::KeyZ, Modifiers::empty());
    assert!(
        field.captured,
        "an undo with nothing left reaches the design"
    );
    field.command("z", Code::KeyZ, Modifiers::SHIFT);
    field.command("y", Code::KeyY, Modifiers::empty());
    assert_eq!(field.content.text(), "thin wall");
}

#[test]
fn a_focused_field_keeps_command_keys_and_escape_goes_on() {
    let mut field = Field::focused("a");
    for (letter, code) in [("s", Code::KeyS), ("n", Code::KeyN), ("w", Code::KeyW)] {
        field.command(letter, code, Modifiers::empty());
        assert!(field.captured, "Ctrl+{letter} reaches the app");
    }
    assert_eq!(field.content.text(), "a");
    field.command("enter", Code::Enter, Modifiers::empty());
    assert_eq!(field.submitted, 0);
    field.named(Named::Enter, Modifiers::COMMAND);
    assert_eq!((field.submitted, field.content.text()), (1, "a".to_owned()));
    field.named(Named::Escape, Modifiers::empty());
    field.write("b");
    assert_eq!(field.content.text(), "a", "Escape keeps the focus");
    field.named(Named::Escape, Modifiers::empty());
    assert!(!field.captured, "Escape ends in a field without focus");

    let mut idle = Field::new("a");
    idle.command("z", Code::KeyZ, Modifiers::empty());
    assert!(!idle.captured, "a field without focus takes a key");
}

/// The press of `key` with Cmd held as a field sees it in a browser on a Mac.
fn cmd(key: Key, code: Code, text: Option<&str>) -> Event {
    let event = Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers: Modifiers::LOGO,
        text: text.map(Into::into),
        repeat: false,
    });
    icara::modifiers::command_as_control(&event).expect("Cmd is held")
}

#[test]
fn cmd_works_like_ctrl_in_a_browser_on_a_mac() {
    let letter = |letter: &str, code| cmd(Key::Character(letter.into()), code, Some(letter));
    let mut field = Field::focused("");
    field.write("thin");
    field.event(&letter("z", Code::KeyZ));
    assert_eq!(field.content.text(), "");
    field.write("thin");
    field.event(&letter("a", Code::KeyA));
    field.event(&letter("c", Code::KeyC));
    assert_eq!(field.clipboard.0.as_deref(), Some("thin"));
    field.event(&letter("x", Code::KeyX));
    field.event(&letter("v", Code::KeyV));
    field.event(&letter("s", Code::KeyS));
    assert_eq!(field.content.text(), "thin");
    assert!(field.captured, "Cmd+S reaches the app");
    field.event(&cmd(Key::Named(Named::Enter), Code::Enter, Some("\r")));
    assert_eq!((field.submitted, field.content.text()), (1, "thin".into()));
    let plain = Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::SHIFT));
    assert_eq!(icara::modifiers::command_as_control(&plain), None);
}

type Synced = Option<(String, Range<usize>)>;

#[derive(Clone, Default)]
struct Phone {
    lines: bool,
    synced: Rc<RefCell<Synced>>,
    edit: Rc<RefCell<Option<Edit>>>,
    shown: Rc<RefCell<bool>>,
    textarea: Option<Box<Phone>>,
}

impl Keyboard for Phone {
    fn show(&self, _bounds: Rectangle) {
        assert!(self.lines, "the keyboard of a single line opens");
        *self.shown.borrow_mut() = true;
    }

    fn sync(&self, value: &str, selection: Range<usize>) {
        *self.synced.borrow_mut() = Some((value.to_owned(), selection));
    }

    fn hide(&self) {
        *self.shown.borrow_mut() = false;
    }

    fn take(&self) -> Option<Edit> {
        self.edit.borrow_mut().take()
    }

    fn lines(&self) -> Option<&dyn Keyboard> {
        self.textarea.as_deref().map(|t| t as &dyn Keyboard)
    }
}

#[test]
fn a_tap_opens_the_keyboard_of_several_lines_which_writes_into_the_field() {
    let phone = Phone {
        lines: true,
        ..Phone::default()
    };
    icara::system_keyboard::install(Phone {
        textarea: Some(Box::new(phone.clone())),
        ..Phone::default()
    });
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    let mut field = Field::new("one");
    let at = Point::new(30.0, 10.0);
    let finger = touch::Finger(1);
    for event in [
        touch::Event::FingerPressed {
            id: finger,
            position: at,
        },
        touch::Event::FingerLifted {
            id: finger,
            position: at,
        },
    ] {
        field.event_at(&Event::Touch(event), mouse::Cursor::Available(at));
    }
    field.redraw();
    assert!(*phone.shown.borrow(), "the keyboard stays closed");
    assert_eq!(
        phone.synced.borrow().as_ref().map(|s| s.0.clone()),
        Some("one".to_owned())
    );
    *phone.edit.borrow_mut() = Some(Edit::Text {
        value: "one\ntw".to_owned(),
        selection: 6..6,
        typed: true,
    });
    field.redraw();
    assert_eq!(field.content.text(), "one\ntw");
    assert_eq!(field.content.selection(), 6..6);
    field.redraw();
    assert_eq!(
        phone.synced.borrow().as_ref().map(|s| s.0.clone()),
        Some("one".to_owned()),
        "the field writes back what the keyboard holds, which ends a composition"
    );
    field.write("o");
    field.redraw();
    assert_eq!(
        *phone.synced.borrow(),
        Some((
            "one
two"
            .to_owned(),
            7..7
        ))
    );

    let outside = Point::new(30.0, 290.0);
    let away = Point::new(30.0, 250.0);
    for event in [
        touch::Event::FingerPressed {
            id: finger,
            position: outside,
        },
        touch::Event::FingerMoved {
            id: finger,
            position: away,
        },
        touch::Event::FingerLifted {
            id: finger,
            position: outside,
        },
    ] {
        field.event_at(&Event::Touch(event), mouse::Cursor::Unavailable);
    }
    field.redraw();
    assert!(
        *phone.shown.borrow(),
        "a drag beside the field closed the keyboard"
    );
    field.event_at(
        &Event::Touch(touch::Event::FingerPressed {
            id: finger,
            position: outside,
        }),
        mouse::Cursor::Available(outside),
    );
    assert!(*phone.shown.borrow(), "the finger has not lifted yet");
    field.event_at(
        &Event::Touch(touch::Event::FingerLifted {
            id: finger,
            position: outside,
        }),
        mouse::Cursor::Available(outside),
    );
    field.redraw();
    assert!(
        !*phone.shown.borrow(),
        "a tap beside the field keeps the keyboard"
    );
}
