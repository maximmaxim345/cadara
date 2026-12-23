use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::scrollable;
use iced::{Element, Event, Font, Pixels, Point, Rectangle, Size};
use std::cell::RefCell;
use std::rc::Rc;

const ROW: f32 = icara::tree_row::ROW_HEIGHT;
const ROOM: Size = Size::new(200.0, ROW * 10.0);

/// A list 10 rows high, laid out anew when an event asks for it, as a window does.
struct List<'a> {
    element: Element<'a, usize>,
    tree: Tree,
    node: layout::Node,
    renderer: iced::Renderer,
}

impl<'a> List<'a> {
    fn new(element: Element<'a, usize>) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        let mut list = Self {
            tree: Tree::new(&element),
            element,
            node: layout::Node::default(),
            renderer,
        };
        list.layout();
        list
    }

    fn layout(&mut self) {
        let limits = layout::Limits::new(Size::ZERO, ROOM);
        self.node = (self.element.as_widget_mut()).layout(&mut self.tree, &self.renderer, &limits);
    }

    fn send(&mut self, event: &Event, at: Point) -> Vec<usize> {
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        self.element.as_widget_mut().update(
            &mut self.tree,
            event,
            Layout::new(&self.node),
            mouse::Cursor::Available(at),
            &self.renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(ROOM),
        );
        if shell.is_layout_invalid() {
            self.layout();
        }
        messages
    }

    fn redraw(&mut self) {
        let now = iced::time::Instant::now();
        let event = Event::Window(iced::window::Event::RedrawRequested(now));
        self.send(&event, Point::ORIGIN);
    }

    fn click(&mut self, at: Point) -> Vec<usize> {
        use mouse::{Button, Event as Mouse};
        let mut messages = self.send(&Event::Mouse(Mouse::ButtonPressed(Button::Left)), at);
        messages.extend(self.send(&Event::Mouse(Mouse::ButtonReleased(Button::Left)), at));
        messages
    }
}

/// 1000 rows sending their index, and which rows were built since the last look.
fn rows<'a>() -> (Element<'a, usize>, Rc<RefCell<Vec<usize>>>) {
    let built = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&built);
    let rows = icara::rows_in_view(1000, move |index| {
        seen.borrow_mut().push(index);
        icara::tree_row(
            icara::RowIcon::Icon(icara::Icon::Part),
            format!("Bolt {index}"),
        )
        .on_press(index)
        .into()
    });
    (scrollable(rows).into(), built)
}

#[test]
fn a_long_list_builds_the_rows_that_show_and_scrolls_over_all() {
    let (rows, built) = rows();
    let mut list = List::new(rows);
    list.redraw();
    let at_first = built.take();
    assert!(at_first.len() < 30, "{at_first:?}");
    assert_eq!(list.click(Point::new(50.0, ROW * 2.5)), [2]);

    let delta = mouse::ScrollDelta::Pixels {
        x: 0.0,
        y: -500.0 * ROW,
    };
    let wheel = Event::Mouse(mouse::Event::WheelScrolled { delta });
    list.send(&wheel, Point::new(50.0, 50.0));
    list.redraw();
    let shown = built.take();
    assert!(shown.len() < 30, "{shown:?}");
    assert!((500..510).all(|index| shown.contains(&index)), "{shown:?}");
    assert_eq!(list.click(Point::new(50.0, ROW * 2.5)), [502]);

    list.send(&wheel, Point::new(50.0, 50.0));
    list.redraw();
    assert_eq!(list.click(Point::new(50.0, ROW * 9.5)), [999], "the end");
}
