use iced::advanced::renderer::Headless;
use iced::advanced::widget::{Id, Operation, Tree};
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::{column, container, space};
use iced::{touch, window, Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};

const FINGER: touch::Finger = touch::Finger(1);
const VIEW: Size = Size::new(200.0, 100.0);

#[derive(Debug, Clone, PartialEq)]
enum Message {
    Pressed,
    Focused,
    Blurred,
    Committed,
    Toggled,
    Menu,
    Moved(usize, usize),
}

struct Page<'a> {
    element: Element<'a, Message>,
    tree: Tree,
    node: layout::Node,
    renderer: iced::Renderer,
    messages: Vec<Message>,
}

impl<'a> Page<'a> {
    fn new(element: impl Into<Element<'a, Message>>) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        let mut element = element.into();
        let mut tree = Tree::new(&element);
        let node = element.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, VIEW),
        );
        Self {
            element,
            tree,
            node,
            renderer,
            messages: Vec::new(),
        }
    }

    /// Sends `event` with the cursor at `at`, returning whether it was captured.
    fn send(&mut self, event: Event, at: Point) -> bool {
        let mut shell = Shell::new(&mut self.messages);
        self.element.as_widget_mut().update(
            &mut self.tree,
            &event,
            Layout::new(&self.node),
            mouse::Cursor::Available(at),
            &self.renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(VIEW),
        );
        shell.is_event_captured()
    }

    fn press(&mut self, position: Point) -> bool {
        let id = FINGER;
        self.send(
            Event::Touch(touch::Event::FingerPressed { id, position }),
            position,
        )
    }

    fn drag(&mut self, position: Point) {
        let id = FINGER;
        self.send(
            Event::Touch(touch::Event::FingerMoved { id, position }),
            position,
        );
    }

    fn lift(&mut self, position: Point) {
        let id = FINGER;
        self.send(
            Event::Touch(touch::Event::FingerLifted { id, position }),
            position,
        );
    }

    fn hold(&mut self, at: Point) {
        std::thread::sleep(icara::pointer::LONG_PRESS);
        let now = iced::time::Instant::now();
        self.send(Event::Window(window::Event::RedrawRequested(now)), at);
    }

    /// How far each list is scrolled down, the outer first.
    fn scrolled(&mut self) -> Vec<f32> {
        struct Find(Vec<f32>);
        impl Operation for Find {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }

            fn scrollable(
                &mut self,
                _id: Option<&Id>,
                _bounds: Rectangle,
                _content_bounds: Rectangle,
                translation: Vector,
                _state: &mut dyn iced::advanced::widget::operation::Scrollable,
            ) {
                self.0.push(translation.y);
            }
        }
        let mut find = Find(Vec::new());
        self.element.as_widget_mut().operate(
            &mut self.tree,
            Layout::new(&self.node),
            &self.renderer,
            &mut find,
        );
        find.0
    }
}

fn button<'a>() -> Element<'a, Message> {
    icara::segment_button("Slide", false, Some(Message::Pressed)).into()
}

fn row<'a>() -> Element<'a, Message> {
    icara::tree_row(icara::RowIcon::Icon(icara::Icon::Part), "Block".to_owned())
        .on_press(Message::Pressed)
        .on_right_press(|_| Message::Menu)
        .into()
}

/// Builds a control for a list.
type Control = fn() -> Element<'static, Message>;

const START: Point = Point::new(12.0, 12.0);

fn editing() -> Page<'static> {
    let input = iced::widget::text_input("", "12+").on_input(|_| Message::Pressed);
    let input = icara::select_on_focus(input, Some(Message::Focused), Some(Message::Blurred), None);
    let field = icara::commit_outside(
        icara::system_keyboard(input, "12+"),
        Message::Committed,
        Message::Pressed,
    );
    let mut page = Page::new(icara::scrollable(column![field, space().height(400)]).height(100));
    page.press(START);
    page.lift(START);
    assert_eq!(page.messages, [Message::Focused]);
    page.messages.clear();
    page
}

#[test]
fn scrolling_beside_or_from_the_field_keeps_typing_and_only_a_tap_outside_commits() {
    let outside = Point::new(20.0, 80.0);
    for start in [START, outside] {
        let mut page = editing();
        page.press(start);
        assert!(page.messages.is_empty());
        page.drag(start - Vector::new(0.0, 15.0));
        assert_eq!(page.scrolled(), [15.0]);
        page.drag(start);
        page.lift(start);
        assert!(page.messages.is_empty());
        page.press(outside);
        let near = outside + Vector::new(2.0, 1.0);
        page.drag(near);
        assert!(page.messages.is_empty());
        page.lift(near);
        assert_eq!(page.messages, [Message::Committed, Message::Blurred]);
    }
}

#[test]
fn a_press_outside_a_menu_still_reports_the_finger_down() {
    let mut page = Page::new(icara::press_outside(space().width(20).height(20), |_| {
        Message::Pressed
    }));
    page.press(Point::new(20.0, 80.0));
    assert_eq!(page.messages, [Message::Pressed]);
}

#[test]
fn a_cancelled_touch_keeps_the_field_and_a_mouse_press_still_commits_at_once() {
    let mut page = editing();
    let position = Point::new(20.0, 80.0);
    page.press(position);
    page.send(
        Event::Touch(touch::Event::FingerLost {
            id: FINGER,
            position,
        }),
        position,
    );
    assert!(page.messages.is_empty());
    page.send(
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        position,
    );
    assert_eq!(page.messages, [Message::Committed, Message::Blurred]);
}

#[test]
fn a_finger_scrolls_from_every_control_and_taps_it() {
    let checkbox = || icara::checkbox("Flip", false, |_| Message::Toggled);
    let controls: [(&str, Control, Message); 3] = [
        ("button", button, Message::Pressed),
        ("row", row, Message::Pressed),
        ("checkbox", checkbox, Message::Toggled),
    ];
    for (name, control, tapped) in controls {
        let list = || icara::scrollable(column![control(), space().height(400)]).height(100);
        let mut page = Page::new(list());
        page.press(START);
        page.drag(START - Vector::new(0.0, 6.0));
        assert_eq!(page.scrolled(), [0.0], "{name}: a wiggle scrolls nothing");
        page.drag(START - Vector::new(0.0, 30.0));
        page.drag(START - Vector::new(0.0, 60.0));
        page.drag(START);
        page.drag(START - Vector::new(0.0, 40.0));
        assert_eq!(page.scrolled(), [40.0], "{name}: the list follows");
        page.drag(START);
        page.lift(START);
        assert_eq!(page.messages, [], "{name}: a scroll presses nothing");

        let mut page = Page::new(list());
        page.press(START);
        page.drag(START - Vector::new(0.0, 6.0));
        page.lift(START - Vector::new(0.0, 6.0));
        assert_eq!(page.messages, [tapped], "{name}: a tap still presses");
    }
}

#[test]
fn a_list_with_nothing_left_to_show_leaves_the_finger_to_the_one_around_it() {
    for (inner, height) in [("a list that fits", 20), ("a list at its top", 200)] {
        let mut page = Page::new(
            icara::scrollable(column![
                space().height(100),
                container(icara::scrollable(column![row(), space().height(height)]))
                    .max_height(100),
                space().height(400),
            ])
            .height(100),
        );
        page.press(Point::new(12.0, 90.0));
        page.drag(Point::new(12.0, 0.0));
        page.lift(Point::new(12.0, 0.0));
        assert_eq!(page.scrolled(), [90.0, 0.0]);

        // The row lies 10 px down the view now.
        page.press(START);
        page.drag(START + Vector::new(0.0, 50.0));
        page.drag(START + Vector::new(0.0, 60.0));
        page.lift(START + Vector::new(0.0, 60.0));
        assert_eq!(page.scrolled(), [30.0, 0.0], "{inner}");
        assert_eq!(page.messages, [], "{inner}");
    }
}

#[test]
fn an_inner_list_with_more_to_show_scrolls_first() {
    let mut page = Page::new(
        icara::scrollable(column![
            container(icara::scrollable(column![row(), space().height(200)])).max_height(80),
            space().height(400),
        ])
        .height(100),
    );
    page.press(START);
    page.drag(START - Vector::new(0.0, 30.0));
    page.drag(START - Vector::new(0.0, 50.0));
    page.lift(START - Vector::new(0.0, 50.0));
    assert_eq!(page.scrolled(), [0.0, 50.0]);
}

#[test]
fn a_list_that_fits_takes_no_press_but_its_controls_do() {
    let list = || icara::scrollable(column![button(), space().height(20)]);
    assert!(Page::new(list()).press(START), "the button takes its press");
    assert!(!Page::new(list()).press(Point::new(12.0, 45.0)));
}

#[test]
fn a_long_press_opens_the_menu_and_holds_the_list_still() {
    let mut page = Page::new(icara::scrollable(column![row(), space().height(400)]).height(100));
    page.press(START);
    page.hold(START);
    assert_eq!(page.messages, [Message::Menu]);
    page.drag(START - Vector::new(0.0, 40.0));
    page.lift(START - Vector::new(0.0, 40.0));
    assert_eq!(page.scrolled(), [0.0]);
    assert_eq!(page.messages, [Message::Menu]);
}

#[test]
fn a_row_moves_after_a_long_press_and_scrolls_before_it() {
    let steps = || {
        let rows = (0..8).map(|_| (row(), icara::RailMark::Active)).collect();
        icara::scrollable(icara::timeline(rows).on_reorder(
            |_, _| icara::DropLine {
                allowed: true,
                indent: 0.0,
            },
            |from, to| Message::Moved(from, to.rows_above),
        ))
        .height(100)
    };
    let at = Point::new(60.0, 12.0);
    let mut page = Page::new(steps());
    page.press(at);
    page.hold(at);
    page.messages.clear();
    page.drag(at + Vector::new(0.0, 60.0));
    page.lift(at + Vector::new(0.0, 60.0));
    assert!(
        matches!(page.messages[..], [Message::Moved(0, gap)] if gap > 1),
        "{:?}",
        page.messages
    );
    assert_eq!(page.scrolled(), [0.0]);

    let mut page = Page::new(steps());
    page.press(at);
    page.drag(at - Vector::new(0.0, 30.0));
    page.lift(at - Vector::new(0.0, 30.0));
    assert_eq!(page.scrolled(), [30.0]);
    assert_eq!(page.messages, []);
}

#[test]
fn the_second_finger_cannot_tap_after_the_first_has_started_scrolling() {
    let mut page = editing();
    let moved = START - Vector::new(0.0, 15.0);
    page.press(START);
    page.drag(moved);
    assert_eq!(page.scrolled(), [15.0]);
    let position = Point::new(30.0, 80.0);
    for id in [touch::Finger(2), touch::Finger(3)] {
        for event in [
            touch::Event::FingerPressed { id, position },
            touch::Event::FingerLifted { id, position },
        ] {
            page.send(Event::Touch(event), position);
        }
        assert!(page.messages.is_empty(), "{:?}", page.messages);
    }
    page.lift(moved);
    assert!(page.messages.is_empty(), "{:?}", page.messages);
    page.press(position);
    page.lift(position);
    assert_eq!(page.messages, [Message::Committed, Message::Blurred]);
}

#[test]
fn a_list_does_not_scroll_by_the_distance_between_two_fingers() {
    let mut page = editing();
    page.press(START);
    let id = touch::Finger(2);
    let position = START + Vector::new(0.0, 46.0);
    page.send(
        Event::Touch(touch::Event::FingerPressed { id, position }),
        position,
    );
    let moved = START + Vector::new(0.0, 1.0);
    page.drag(moved);
    page.lift(moved);
    page.send(
        Event::Touch(touch::Event::FingerLifted { id, position }),
        position,
    );
    assert_eq!(page.scrolled(), [0.0]);
    assert!(page.messages.is_empty());
    page.press(START);
    page.drag(START - Vector::new(0.0, 25.0));
    assert_eq!(page.scrolled(), [25.0]);
}

#[test]
fn cancelling_the_last_of_several_fingers_allows_a_fresh_tap() {
    let mut page = editing();
    page.press(START);
    let id = touch::Finger(2);
    let position = Point::new(30.0, 80.0);
    page.send(
        Event::Touch(touch::Event::FingerPressed { id, position }),
        position,
    );
    page.lift(START);
    page.press(position);
    page.lift(position);
    page.send(
        Event::Touch(touch::Event::FingerLost { id, position }),
        position,
    );
    assert!(page.messages.is_empty());
    page.press(position);
    page.lift(position);
    assert_eq!(page.messages, [Message::Committed, Message::Blurred]);
}
