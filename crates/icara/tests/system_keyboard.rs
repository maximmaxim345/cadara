use icara::system_keyboard::{Edit, Keyboard};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::{operation, Operation, Tree};
use iced::advanced::{clipboard, layout, mouse, InputMethod, Layout, Shell};
use iced::widget::text_input;
use iced::{window, Element, Event, Font, Pixels, Rectangle, Size};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

type Synced = Option<(String, Range<usize>)>;

#[derive(Clone, Default)]
struct FakeKeyboard {
    synced: Rc<RefCell<Synced>>,
    edit: Rc<RefCell<Option<Edit>>>,
}

impl Keyboard for FakeKeyboard {
    fn show(&self, _bounds: Rectangle) {}

    fn sync(&self, value: &str, selection: Range<usize>) {
        *self.synced.borrow_mut() = Some((value.to_owned(), selection));
    }

    fn hide(&self) {}

    fn take(&self) -> Option<Edit> {
        self.edit.borrow_mut().take()
    }
}

/// Focuses a field holding `value` for a finger and selects its text. Returns whether the field
/// draws its selection and what the keyboard was given.
fn opened(value: &str, password: bool) -> (bool, Synced) {
    let keyboard = FakeKeyboard::default();
    icara::system_keyboard::install(keyboard.clone());
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let id = iced::widget::Id::new("value");
    let input = text_input("", value).id(id.clone()).on_input(|_| ());
    let mut element: Element<'_, ()> = if password {
        icara::system_keyboard::password(input.secure(true), value)
    } else {
        icara::system_keyboard(input, value)
    };
    let mut tree = Tree::new(&element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(200.0, 40.0)),
    );
    let mut operate = |tree: &mut Tree, operation: &mut dyn Operation| {
        element
            .as_widget_mut()
            .operate(tree, Layout::new(&node), &renderer, operation);
    };
    operate(&mut tree, &mut operation::focusable::focus(id.clone()));
    operate(&mut tree, &mut operation::text_input::select_all(id));
    let mut messages = Vec::new();
    let mut input_method = InputMethod::Disabled;
    // The hidden input the keyboard types into takes the window's focus as the finger lifts.
    for event in [
        window::Event::Unfocused,
        window::Event::RedrawRequested(iced::time::Instant::now()),
    ] {
        let mut shell = Shell::new(&mut messages);
        element.as_widget_mut().update(
            &mut tree,
            &Event::Window(event),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(Size::new(200.0, 40.0)),
        );
        input_method = shell.input_method().clone();
    }
    let synced = keyboard.synced.borrow().clone();
    (matches!(input_method, InputMethod::Enabled { .. }), synced)
}

#[test]
fn a_field_focused_for_a_finger_draws_its_selection_after_the_keyboard_takes_the_window_focus() {
    let (drawn, synced) = opened("12.5", false);
    assert!(drawn, "the field draws no caret or selection");
    assert_eq!(synced, Some(("12.5".to_owned(), 0..4)));
}

#[test]
fn an_empty_field_empties_the_keyboard_that_holds_the_text_of_the_field_before() {
    assert_eq!(opened("", false).1, Some((String::new(), 0..0)));
}

#[test]
fn the_keyboard_never_gets_a_password_as_ordinary_text() {
    assert!(opened("fictional", true).1.is_none());
}

#[test]
fn a_browser_keyboard_passes_on_what_the_app_does_with_a_key() {
    use icara::system_keyboard::is_for_app;
    let one_line = |key| is_for_app(key, false, false, false);
    let lines = |key, command| is_for_app(key, command, true, false);
    for key in ["Enter", "Escape", "Tab", "Shift", "Control", "Meta"] {
        assert!(one_line(key), "{key} stays in the field");
    }
    assert!(
        !lines("Enter", false),
        "Enter posts instead of starting a line"
    );
    assert!(lines("Enter", true), "Ctrl+Enter does not post");
    for key in ["ArrowUp", "ArrowDown"] {
        assert!(lines(key, false));
        assert!(!one_line(key));
        assert!(is_for_app(key, false, false, true));
    }
    for key in ["a", "z", "ArrowLeft", "Backspace"] {
        assert!(!one_line(key) && !lines(key, true), "{key} reaches the app");
    }
}

#[test]
fn the_system_keyboard_types_a_paragraph_separator_as_a_space_and_keeps_the_caret_behind_it() {
    let keyboard = FakeKeyboard::default();
    icara::system_keyboard::install(keyboard.clone());
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let id = iced::widget::Id::new("value");
    let mut element: Element<'_, String> = icara::system_keyboard(
        icara::inline_text(id.clone(), "", |text| text, String::new()),
        "",
    );
    let mut tree = Tree::new(&element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(200.0, 40.0)),
    );
    element.as_widget_mut().operate(
        &mut tree,
        Layout::new(&node),
        &renderer,
        &mut operation::focusable::focus(id),
    );
    let mut messages = Vec::new();
    let mut redraw = || {
        element.as_widget_mut().update(
            &mut tree,
            &Event::Window(window::Event::RedrawRequested(iced::time::Instant::now())),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(Size::new(200.0, 40.0)),
        );
    };
    redraw();
    let typed = "Bolt\u{2029}בורג";
    let caret = "Bolt\u{2029}ב".len();
    *keyboard.edit.borrow_mut() = Some(Edit::Text {
        value: typed.to_owned(),
        selection: caret..caret,
        typed: true,
    });
    redraw();
    redraw();
    let caret = "Bolt ב".len();
    assert_eq!(
        *keyboard.synced.borrow(),
        Some(("Bolt בורג".to_owned(), caret..caret)),
        "the keyboard keeps the separator"
    );
    assert_eq!(messages, ["Bolt בורג"]);
}
