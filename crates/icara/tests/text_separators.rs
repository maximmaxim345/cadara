//! A paragraph separator (U+2029) in a one line field, which ends the app when it reaches the
//! text layout between texts of different directions.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::{operation, Operation, Tree};
use iced::advanced::{clipboard, input_method, layout, mouse, Clipboard, Layout, Shell};
use iced::keyboard::{self, key, Key, Location, Modifiers};
use iced::{Element, Event, Font, Pixels, Rectangle, Size};

const FIELD: &str = "field";
const TWO_DIRECTIONS: &str = "Bolt\u{2029}בורג";
const ON_ONE_LINE: &str = "Bolt בורג";

struct Copied(String);

impl Clipboard for Copied {
    fn read(&self, _kind: clipboard::Kind) -> Option<String> {
        Some(self.0.clone())
    }

    fn write(&mut self, _kind: clipboard::Kind, contents: String) {
        self.0 = contents;
    }
}

struct Field<'a> {
    element: Element<'a, String>,
    tree: Tree,
    node: layout::Node,
    renderer: iced::Renderer,
    clipboard: Copied,
}

impl<'a> Field<'a> {
    /// Lays `element` out and focuses its text input with all of the text selected.
    fn new(element: Element<'a, String>) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        let mut field = Self {
            tree: Tree::new(&element),
            element,
            node: layout::Node::default(),
            renderer,
            clipboard: Copied(String::new()),
        };
        field.lay_out();
        field.operate(&mut operation::focusable::focus(FIELD.into()));
        field.operate(&mut operation::text_input::select_all(FIELD.into()));
        field
    }

    fn lay_out(&mut self) {
        self.node = self.element.as_widget_mut().layout(
            &mut self.tree,
            &self.renderer,
            &layout::Limits::new(Size::ZERO, Size::new(300.0, 100.0)),
        );
    }

    fn operate(&mut self, operation: &mut dyn Operation) {
        self.element.as_widget_mut().operate(
            &mut self.tree,
            Layout::new(&self.node),
            &self.renderer,
            operation,
        );
    }

    /// The text the field sends for `event`.
    fn after(&mut self, event: &Event) -> Option<String> {
        let mut messages = Vec::new();
        self.element.as_widget_mut().update(
            &mut self.tree,
            event,
            Layout::new(&self.node),
            mouse::Cursor::Unavailable,
            &self.renderer,
            &mut self.clipboard,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(Size::INFINITE),
        );
        self.lay_out();
        messages.pop()
    }

    fn command(&mut self, letter: &str, code: key::Code) -> Option<String> {
        self.after(&Event::Keyboard(keyboard::Event::ModifiersChanged(
            Modifiers::COMMAND,
        )));
        let key = Key::Character(letter.into());
        self.after(&Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: key::Physical::Code(code),
            location: Location::Standard,
            modifiers: Modifiers::COMMAND,
            text: None,
            repeat: false,
        }))
    }

    fn paste(&mut self, text: &str) -> Option<String> {
        self.clipboard = Copied(text.to_owned());
        self.command("v", key::Code::KeyV)
    }

    /// The text the field shows, as it copies it.
    fn shown(&mut self) -> String {
        self.command("c", key::Code::KeyC);
        self.clipboard.0.clone()
    }
}

fn name_field(value: &str) -> Field<'_> {
    Field::new(icara::system_keyboard(
        icara::inline_text(FIELD, value, |text| text, String::new()),
        value,
    ))
}

fn number_field(value: &str) -> Field<'_> {
    let field = icara::value_field("Length", value, "mm").on_input(|text| text);
    Field::new(field.id(FIELD.into()).into())
}

fn search_field(value: &str) -> Field<'_> {
    let field = icara::search_field("Search", value).on_input(|text| text);
    Field::new(field.id(FIELD).into())
}

#[test]
fn a_name_field_takes_a_pasted_paragraph_separator_as_a_space() {
    let pasted = name_field("").paste(TWO_DIRECTIONS);
    assert_eq!(pasted.as_deref(), Some(ON_ONE_LINE));
}

#[test]
fn a_number_field_takes_a_pasted_paragraph_separator_as_a_space() {
    let pasted = number_field("").paste(TWO_DIRECTIONS);
    assert_eq!(pasted.as_deref(), Some(ON_ONE_LINE));
}

#[test]
fn a_search_field_takes_a_pasted_paragraph_separator_as_a_space() {
    let pasted = search_field("").paste(TWO_DIRECTIONS);
    assert_eq!(pasted.as_deref(), Some(ON_ONE_LINE));
}

#[test]
fn a_name_field_shows_a_stored_paragraph_separator_as_a_space() {
    assert_eq!(name_field(TWO_DIRECTIONS).shown(), ON_ONE_LINE);
}

#[test]
fn a_number_field_shows_a_stored_paragraph_separator_as_a_space() {
    assert_eq!(number_field(TWO_DIRECTIONS).shown(), ON_ONE_LINE);
}

#[test]
fn a_search_field_shows_a_stored_paragraph_separator_as_a_space() {
    assert_eq!(search_field(TWO_DIRECTIONS).shown(), ON_ONE_LINE);
}

#[test]
fn a_box_typing_a_stored_text_with_a_paragraph_separator_measures_it() {
    let typing =
        |text: &str| icara::ValueBox::typing("Length", FIELD, text, "mm", |_| (), (), ()).width();
    assert!((typing(TWO_DIRECTIONS) - typing(ON_ONE_LINE)).abs() < f32::EPSILON);
}

#[test]
fn an_input_method_commits_every_end_of_a_paragraph_as_a_space() {
    for end in [
        "\u{2029}", "\u{85}", "\u{1c}", "\u{1d}", "\u{1e}", "\n", "\r\n",
    ] {
        let text = TWO_DIRECTIONS.replace('\u{2029}', end);
        let committed = Event::InputMethod(input_method::Event::Commit(text));
        let typed = name_field("").after(&committed);
        assert_eq!(typed.as_deref(), Some(ON_ONE_LINE), "{end:?}");
    }
}

#[test]
fn a_pasted_line_break_after_a_number_still_goes() {
    assert_eq!(number_field("").paste("12.5\r\n").as_deref(), Some("12.5"));
}
