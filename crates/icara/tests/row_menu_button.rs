//! The `⋮` a list row shows under the mouse opens the menu of a right press.

use iced::advanced::renderer::{Headless, Style};
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::{touch, Color, Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};

const WINDOW: Size = Size::new(300.0, 32.0);
/// Left of the trailing control and the gap before it, at the end of the name.
const BUTTON: Point = Point::new(250.0, 16.0);
const NAME: Point = Point::new(50.0, 16.0);
const TRAILING: Point = Point::new(280.0, 16.0);

#[derive(Debug, Clone, PartialEq)]
enum Sent {
    Select,
    Edit,
    Eye,
    Menu(Point),
}

fn row(name: &str) -> icara::TreeRow<'static, Sent> {
    let eye = icara::eye_toggle(false, Some(Sent::Eye));
    icara::tree_row(icara::RowIcon::Icon(icara::Icon::Part), name.to_owned())
        .trailing(eye)
        .on_press(Sent::Select)
        .on_double_click(Sent::Edit)
        .on_right_press(Sent::Menu)
}

struct Shown {
    element: Element<'static, Sent>,
    tree: Tree,
    node: layout::Node,
    renderer: iced::Renderer,
    /// How far a list scrolled the row up from where it is laid out.
    scrolled: Vector,
}

impl Shown {
    fn new(row: icara::TreeRow<'static, Sent>) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        let mut element: Element<'static, Sent> = row.into();
        let mut tree = Tree::new(&element);
        let limits = layout::Limits::new(Size::ZERO, WINDOW);
        let node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        Self {
            element,
            tree,
            node,
            renderer,
            scrolled: Vector::ZERO,
        }
    }

    fn send(&mut self, at: Point, event: Event) -> Vec<Sent> {
        let mut sent = Vec::new();
        self.element.as_widget_mut().update(
            &mut self.tree,
            &event,
            Layout::new(&self.node),
            mouse::Cursor::Available(at),
            &self.renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut sent),
            &Rectangle::with_size(WINDOW),
        );
        sent
    }

    /// What a click of the mouse at `at` in the row sends.
    fn click(&mut self, at: Point) -> Vec<Sent> {
        icara::pointer::note_kind(icara::pointer::Kind::Mouse);
        let position = at - self.scrolled;
        let left = mouse::Button::Left;
        [
            mouse::Event::CursorMoved { position },
            mouse::Event::ButtonPressed(left),
            mouse::Event::ButtonReleased(left),
        ]
        .into_iter()
        .flat_map(|event| self.send(at, Event::Mouse(event)))
        .collect()
    }

    /// Whether the row takes a press at `at` for a control of its own, which starts no drag.
    fn takes_press(&self, at: Point) -> bool {
        self.element.as_widget().mouse_interaction(
            &self.tree,
            Layout::new(&self.node),
            mouse::Cursor::Available(at),
            &Rectangle::with_size(WINDOW),
            &self.renderer,
        ) != mouse::Interaction::None
    }

    /// The pixels of the row with the mouse at `cursor`.
    fn pixels(&mut self, cursor: mouse::Cursor) -> Vec<u8> {
        use iced::advanced::Renderer as _;
        let viewport = Rectangle::with_size(WINDOW);
        self.renderer.reset(viewport);
        self.element.as_widget().draw(
            &self.tree,
            &mut self.renderer,
            &iced::Theme::Light,
            &Style {
                text_color: Color::BLACK,
            },
            Layout::new(&self.node),
            cursor,
            &viewport,
        );
        let size = Size::new(300, 32);
        self.renderer.screenshot(size, 1.0, Color::WHITE)
    }
}

/// The columns of the window where `a` and `b` differ.
fn columns(a: &[u8], b: &[u8]) -> Vec<usize> {
    (0..300)
        .filter(|x| {
            (0..32).any(|y| (0..4).any(|c| a[(y * 300 + x) * 4 + c] != b[(y * 300 + x) * 4 + c]))
        })
        .collect()
}

#[test]
fn a_click_opens_the_menu_at_the_button_and_leaves_the_row_alone() {
    let mut shown = Shown::new(row("Extrude 1").menu_button());
    let sent = shown.click(BUTTON);
    let [Sent::Menu(at)] = sent[..] else {
        panic!("the click sent {sent:?}");
    };
    assert!(
        (at.x - BUTTON.x).abs() <= 20.0 && at.x <= BUTTON.x,
        "{at:?}"
    );
    assert!((at.y - 32.0).abs() < f32::EPSILON, "below the row: {at:?}");
    let again = shown.click(BUTTON);
    assert_eq!(again, sent, "a second click is no double click");
}

#[test]
fn the_menu_opens_at_the_button_of_a_scrolled_row() {
    let mut shown = Shown::new(row("Extrude 1").menu_button());
    let at_rest = shown.click(BUTTON);
    shown.scrolled = Vector::new(0.0, 100.0);
    let scrolled = shown.click(BUTTON);
    let ([Sent::Menu(rest)], [Sent::Menu(up)]) = (&at_rest[..], &scrolled[..]) else {
        panic!("the clicks sent {at_rest:?} and {scrolled:?}");
    };
    assert_eq!(*rest - *up, shown.scrolled);
}

#[test]
fn the_name_and_the_eye_keep_their_clicks() {
    let mut shown = Shown::new(row("Extrude 1").menu_button());
    assert_eq!(shown.click(NAME), [Sent::Select]);
    assert_eq!(shown.click(TRAILING), [Sent::Eye]);
}

#[test]
fn a_press_on_the_button_starts_no_drag() {
    icara::pointer::note_kind(icara::pointer::Kind::Mouse);
    let shown = Shown::new(row("Extrude 1").menu_button());
    assert!(shown.takes_press(BUTTON));
    assert!(!shown.takes_press(NAME));
    assert!(!Shown::new(row("Extrude 1")).takes_press(BUTTON));
}

#[test]
fn a_finger_finds_no_button() {
    let mut shown = Shown::new(row("Extrude 1").menu_button());
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    let id = touch::Finger(1);
    let tap = [
        touch::Event::FingerPressed {
            id,
            position: BUTTON,
        },
        touch::Event::FingerLifted {
            id,
            position: BUTTON,
        },
    ];
    let sent: Vec<Sent> = tap
        .into_iter()
        .flat_map(|event| shown.send(BUTTON, Event::Touch(event)))
        .collect();
    assert_eq!(sent, [Sent::Select]);
}

#[test]
fn a_row_that_picks_or_has_no_menu_shows_no_button() {
    let picks = row("Extrude 1").menu_button().picks(true);
    assert_eq!(Shown::new(picks).click(BUTTON), [Sent::Select]);
    let bare = icara::tree_row(
        icara::RowIcon::Icon(icara::Icon::Part),
        "Extrude 1".to_owned(),
    )
    .on_press(Sent::Select)
    .menu_button();
    assert_eq!(Shown::new(bare).click(BUTTON), [Sent::Select]);
}

#[test]
fn the_button_shows_under_the_mouse_and_moves_nothing() {
    icara::pointer::note_kind(icara::pointer::Kind::Mouse);
    let on_row = mouse::Cursor::Available(NAME);
    let away = mouse::Cursor::Unavailable;
    let long = "A name much longer than the row it stands in has any room for";
    for name in ["Extrude 1", long] {
        let mut with = Shown::new(row(name).menu_button());
        let mut without = Shown::new(row(name));
        assert_eq!(with.pixels(away), without.pixels(away), "{name}: at rest");
        let changed = columns(&with.pixels(on_row), &without.pixels(on_row));
        let (first, last) = (changed[0], changed[changed.len() - 1]);
        assert!(
            BUTTON.x as usize - first < 20 && last < TRAILING.x as usize - 10,
            "{name}: only the end of the name changes, not {first} to {last}"
        );
    }
}
