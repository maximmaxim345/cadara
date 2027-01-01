use icara::{Icon, Tool, ToolGroup};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::time::{Duration, Instant};
use iced::widget::{button, space};
use iced::{touch, window, Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};

const WINDOW: Size = Size::new(400.0, 300.0);
const FINGER: touch::Finger = touch::Finger(1);

/// Buttons in a window that draws a frame only when a widget asks for one.
struct Page {
    element: Element<'static, &'static str>,
    tree: Tree,
    node: layout::Node,
    renderer: iced::Renderer,
    now: Instant,
    /// When a widget asked to draw the next frame.
    next_frame: Option<Instant>,
    finger: Point,
    sent: Vec<&'static str>,
    /// Whether the last event asked for a new layout.
    relaid: bool,
}

impl Page {
    fn new(content: impl Into<Element<'static, &'static str>>) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        let mut element = icara::touch_hover(content);
        let mut tree = Tree::new(&element);
        let limits = layout::Limits::new(Size::ZERO, WINDOW);
        let node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        let mut page = Self {
            element,
            tree,
            node,
            renderer,
            now: Instant::now(),
            next_frame: None,
            finger: Point::new(300.0, 250.0),
            sent: Vec::new(),
            relaid: false,
        };
        page.draw();
        page
    }

    fn toolbar(tool: Tool<&'static str>) -> Self {
        let group = ToolGroup::new("Create", vec![tool]);
        Self::new(icara::fitting_toolbar(
            vec![group],
            space().into(),
            |_, _| "variants",
        ))
    }

    fn event(&mut self, event: &Event) {
        let mut shell = Shell::new(&mut self.sent);
        self.element.as_widget_mut().update(
            &mut self.tree,
            event,
            Layout::new(&self.node),
            mouse::Cursor::Available(self.finger),
            &self.renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(WINDOW),
        );
        self.relaid = shell.is_layout_invalid();
        let asked = match shell.redraw_request() {
            window::RedrawRequest::NextFrame => Some(self.now),
            window::RedrawRequest::At(at) => Some(at),
            window::RedrawRequest::Wait => None,
        };
        self.next_frame = match (self.next_frame, asked) {
            (Some(next), Some(asked)) => Some(next.min(asked)),
            (next, asked) => next.or(asked),
        };
    }

    fn draw(&mut self) {
        self.event(&Event::Window(window::Event::RedrawRequested(self.now)));
    }

    fn press(&mut self, position: Point) {
        self.finger = position;
        self.now = Instant::now();
        self.event(&Event::Touch(touch::Event::FingerPressed {
            id: FINGER,
            position,
        }));
    }

    fn drag(&mut self, position: Point) {
        self.finger = position;
        self.event(&Event::Touch(touch::Event::FingerMoved {
            id: FINGER,
            position,
        }));
    }

    fn lift(&mut self) {
        self.event(&Event::Touch(touch::Event::FingerLifted {
            id: FINGER,
            position: self.finger,
        }));
    }

    /// Lets `ms` milliseconds pass, drawing the frames asked for by then.
    fn wait(&mut self, ms: u64) {
        let end = self.now + Duration::from_millis(ms);
        while let Some(at) = self.next_frame.take_if(|at| *at <= end) {
            self.now = self.now.max(at) + Duration::from_millis(1);
            self.draw();
        }
        self.now = end;
    }

    fn shows_a_tip(&mut self) -> bool {
        self.element
            .as_widget_mut()
            .overlay(
                &mut self.tree,
                Layout::new(&self.node),
                &self.renderer,
                &Rectangle::with_size(WINDOW),
                Vector::ZERO,
            )
            .is_some()
    }
}

/// On the only tool of [`Page::toolbar`].
const ON_THE_TOOL: Point = Point::new(20.0, 35.0);

fn extrude() -> Tool<&'static str> {
    Tool::new(Icon::Extrude, "Extrude", false, Some("extrude")).key("E")
}

#[track_caller]
fn a_long_press_only_shows_the_tip(page: &mut Page, at: Point) {
    page.press(at);
    page.wait(400);
    assert!(!page.shows_a_tip(), "the tip waits for the long press");
    page.wait(200);
    assert!(page.shows_a_tip(), "the long press opens the tip");
    page.wait(5000);
    assert!(page.shows_a_tip(), "the tip stays until the finger lifts");
    page.lift();
    page.wait(100);
    assert!(!page.shows_a_tip(), "the lift closes the tip");
    assert!(page.sent.is_empty(), "the lift runs {:?}", page.sent);
}

#[track_caller]
fn a_tap_runs(page: &mut Page, at: Point, message: &'static str) {
    page.press(at);
    page.wait(100);
    assert!(!page.shows_a_tip(), "a tap shows no tip");
    page.lift();
    page.wait(1000);
    assert!(!page.shows_a_tip(), "a tap leaves no tip");
    assert_eq!(page.sent, [message]);
    page.sent.clear();
}

#[test]
fn a_long_press_on_a_tool_shows_its_tip_and_runs_nothing() {
    let mut page = Page::toolbar(extrude());
    a_tap_runs(&mut page, ON_THE_TOOL, "extrude");
    a_long_press_only_shows_the_tip(&mut page, ON_THE_TOOL);
    a_tap_runs(&mut page, ON_THE_TOOL, "extrude");
}

#[test]
fn a_long_press_on_a_plain_button_shows_its_tip_and_runs_nothing() {
    let at = Point::new(10.0, 10.0);
    let mut page = Page::new(icara::tooltip(button("Fit").on_press("fit"), "Fit (F)"));
    a_tap_runs(&mut page, at, "fit");
    a_long_press_only_shows_the_tip(&mut page, at);
    a_tap_runs(&mut page, at, "fit");
}

#[test]
fn a_long_press_on_a_tool_without_a_tip_runs_it() {
    let mut page = Page::toolbar(Tool::new(Icon::Check, "Check", false, Some("check")));
    page.press(ON_THE_TOOL);
    page.wait(800);
    assert!(!page.shows_a_tip());
    page.lift();
    assert_eq!(page.sent, ["check"]);
}

#[test]
fn a_finger_that_drags_from_a_tool_shows_no_tip_and_runs_nothing() {
    let mut page = Page::toolbar(extrude());
    page.press(ON_THE_TOOL);
    page.wait(100);
    page.drag(ON_THE_TOOL + Vector::new(14.0, 0.0));
    page.wait(1000);
    assert!(!page.shows_a_tip());
    page.lift();
    page.wait(100);
    assert!(page.sent.is_empty());
}

#[test]
fn a_long_press_on_a_greyed_tool_shows_its_reason_which_stays_after_the_lift() {
    let greyed = Tool::new(Icon::Extrude, "Extrude", false, None).tip(Some("Draw a sketch first"));
    let mut page = Page::toolbar(greyed);
    page.press(ON_THE_TOOL);
    page.wait(400);
    assert!(!page.shows_a_tip());
    page.wait(200);
    assert!(page.shows_a_tip());
    page.lift();
    page.wait(1000);
    assert!(page.shows_a_tip());
    page.wait(3000);
    assert!(!page.shows_a_tip());
    assert!(page.sent.is_empty());
}

#[test]
fn a_tip_the_mouse_closed_asks_for_no_layout_until_it_opens_again() {
    let mut page = Page::new(icara::tooltip(button("Fit").on_press("fit"), "Fit (F)"));
    let send = |page: &mut Page, event| page.event(&Event::Mouse(event));
    let rest = |page: &mut Page, shown: bool| {
        // The window looks for the tip before and after each of its redraws.
        for frame in 0..3 {
            assert_eq!(page.shows_a_tip(), shown, "frame {frame}");
            page.draw();
            assert!(!page.relaid, "frame {frame}");
        }
    };
    let over = Point::new(10.0, 10.0);
    page.finger = over;
    send(&mut page, mouse::Event::CursorMoved { position: over });
    rest(&mut page, true);
    send(&mut page, mouse::Event::ButtonPressed(mouse::Button::Left));
    send(&mut page, mouse::Event::ButtonReleased(mouse::Button::Left));
    rest(&mut page, false);

    let away = Point::new(300.0, 250.0);
    for (at, shown) in [(away, false), (over, true)] {
        page.finger = at;
        send(&mut page, mouse::Event::CursorMoved { position: at });
        assert!(page.relaid, "the tip opens or goes");
        rest(&mut page, shown);
    }
}
