//! A row that scrolls sideways under a finger (`docs/specs/ux-core.md` section 6.1).

use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::row;
use iced::{touch, Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};

const FINGER: touch::Finger = touch::Finger(1);
const VIEW: Size = Size::new(200.0, 60.0);

/// A row of `count` buttons that send their number, in a window 200 px wide.
struct Page {
    element: Element<'static, usize>,
    tree: Tree,
    node: layout::Node,
    renderer: iced::Renderer,
    pressed: Vec<usize>,
}

impl Page {
    fn new(count: usize) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        let buttons = (0..count).map(|n| icara::pill_button("Branch from here", Some(n)).into());
        let mut element = icara::side_scroll::side_scroll(row(buttons).spacing(8));
        let mut tree = Tree::new(&element);
        let limits = layout::Limits::new(Size::ZERO, VIEW);
        let node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        Self {
            element,
            tree,
            node,
            renderer,
            pressed: Vec::new(),
        }
    }

    /// Sends the finger event `event`, returning whether it was captured.
    fn send(&mut self, event: touch::Event, at: Point) -> bool {
        let mut shell = Shell::new(&mut self.pressed);
        self.element.as_widget_mut().update(
            &mut self.tree,
            &Event::Touch(event),
            Layout::new(&self.node),
            mouse::Cursor::Available(at),
            &self.renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(VIEW),
        );
        shell.is_event_captured()
    }

    /// Drags a finger from `from` by `by` in steps and lifts it, returning whether the row took
    /// one of its moves.
    fn swipe(&mut self, from: Point, by: Vector) -> bool {
        let id = FINGER;
        self.send(touch::Event::FingerPressed { id, position: from }, from);
        let mut taken = false;
        for step in 1..=10_u8 {
            let position = from + by * (f32::from(step) / 10.0);
            taken |= self.send(touch::Event::FingerMoved { id, position }, position);
        }
        let position = from + by;
        self.send(touch::Event::FingerLifted { id, position }, position);
        taken
    }
}

const START: Point = Point::new(150.0, 16.0);

#[test]
fn a_swipe_scrolls_the_row_and_presses_nothing() {
    let mut page = Page::new(6);
    assert!(page.swipe(START, Vector::new(-60.0, 0.0)));
    assert!(page.swipe(START, Vector::new(-90.0, 0.0)));
    assert!(page.swipe(START, Vector::new(40.0, 0.0)));
    // There and back ends in place too.
    page.swipe(START, Vector::new(-30.0, 0.0));
    assert_eq!(page.pressed, []);
}

/// The finger ends on the button it went down on, which a row that cannot follow leaves under it.
#[test]
fn a_swipe_past_either_end_of_the_row_presses_nothing() {
    let mut page = Page::new(2);
    let start = Point::new(60.0, 16.0);
    page.swipe(start, Vector::new(40.0, 0.0));
    assert_eq!(page.pressed, [], "before the first scroll");
    let start = Point::new(170.0, 16.0);
    page.swipe(start, Vector::new(-160.0, 0.0));
    page.swipe(start, Vector::new(-40.0, 0.0));
    assert_eq!(page.pressed, [], "at the end");
    page.swipe(start, Vector::ZERO);
    assert_eq!(page.pressed, [1], "a tap there still presses");
}

#[test]
fn a_tap_presses_the_button_the_row_scrolled_under_the_finger() {
    let mut page = Page::new(6);
    page.swipe(START, Vector::ZERO);
    let before = page.pressed.pop().expect("a tap presses");
    page.swipe(START, Vector::new(-140.0, 0.0));
    page.swipe(START, Vector::new(-3.0, 2.0));
    assert_eq!(page.pressed, [before + 1]);
}

#[test]
fn a_row_that_fits_leaves_the_finger_to_the_list_around_it() {
    let mut page = Page::new(1);
    let start = Point::new(40.0, 16.0);
    assert!(!page.swipe(start, Vector::new(-30.0, 0.0)));
    assert_eq!(page.pressed, [0], "the finger lifted on its button");
}
