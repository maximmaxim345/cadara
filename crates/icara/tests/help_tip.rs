use icara::{drawings, Icon, Tool, ToolGroup, ToolHelp};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::time::{Duration, Instant};
use iced::{touch, window, Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};

const HELP: ToolHelp = ToolHelp {
    frames: &[drawings::EXTRUDE_1, drawings::EXTRUDE_2],
    text: "Pulls a flat shape into a solid.",
};
const WINDOW: Size = Size::new(400.0, 300.0);
const ON_THE_TOOL: Point = Point::new(20.0, 35.0);

#[derive(Default)]
struct Texts(Vec<String>);

impl Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, _bounds: Rectangle, text: &str) {
        self.0.push(text.to_owned());
    }
}

/// A toolbar of one tool and the frames it drew.
struct Toolbar {
    element: Element<'static, ()>,
    tree: Tree,
    node: layout::Node,
    renderer: iced::Renderer,
    start: Instant,
    /// How often the tool ran.
    pressed: usize,
}

impl Toolbar {
    fn new(tool: Tool<()>) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        let group = ToolGroup::new("Create", vec![tool]);
        let end = iced::widget::space().into();
        let mut element = icara::fitting_toolbar(vec![group], end, |_, _| ());
        let mut tree = Tree::new(&element);
        let limits = layout::Limits::new(Size::ZERO, WINDOW);
        let node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        let mut toolbar = Self {
            element,
            tree,
            node,
            renderer,
            start: Instant::now(),
            pressed: 0,
        };
        toolbar.frame(0, mouse::Cursor::Unavailable);
        toolbar
    }

    fn event(&mut self, event: &Event, cursor: mouse::Cursor) {
        let mut messages = Vec::new();
        self.element.as_widget_mut().update(
            &mut self.tree,
            event,
            Layout::new(&self.node),
            cursor,
            &self.renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(WINDOW),
        );
        self.pressed += messages.len();
    }

    /// Draws a frame `after` milliseconds after the start.
    fn frame(&mut self, after: u64, cursor: mouse::Cursor) {
        let now = self.start + Duration::from_millis(after);
        self.event(&Event::Window(window::Event::RedrawRequested(now)), cursor);
    }

    fn rest(&mut self, after: u64) {
        self.frame(after, mouse::Cursor::Available(ON_THE_TOOL));
    }

    /// The lines of the open tip.
    fn tip(&mut self) -> Vec<String> {
        let mut texts = Texts::default();
        let overlay = self.element.as_widget_mut().overlay(
            &mut self.tree,
            Layout::new(&self.node),
            &self.renderer,
            &Rectangle::with_size(WINDOW),
            Vector::ZERO,
        );
        if let Some(mut overlay) = overlay {
            let node = overlay.as_overlay_mut().layout(&self.renderer, WINDOW);
            overlay
                .as_overlay_mut()
                .operate(Layout::new(&node), &self.renderer, &mut texts);
        }
        texts.0
    }
}

fn extrude(on_press: Option<()>) -> Tool<()> {
    Tool::new(Icon::Extrude, "Extrude", false, on_press)
        .key("E")
        .help(Some(HELP))
}

#[test]
fn the_tip_names_the_tool_and_grows_once_the_pointer_rests() {
    let mut toolbar = Toolbar::new(extrude(Some(())));
    assert!(toolbar.tip().is_empty());
    toolbar.rest(100);
    assert_eq!(toolbar.tip(), ["Extrude (E)"]);
    toolbar.rest(800);
    assert_eq!(toolbar.tip(), ["Extrude (E)"]);
    toolbar.rest(950);
    assert_eq!(toolbar.tip(), ["Extrude (E)", HELP.text]);
    toolbar.frame(1000, mouse::Cursor::Available(Point::new(300.0, 200.0)));
    assert!(toolbar.tip().is_empty());
    toolbar.rest(1100);
    assert_eq!(toolbar.tip(), ["Extrude (E)"]);
}

#[test]
fn a_press_closes_the_tip_until_the_pointer_comes_back() {
    let mut toolbar = Toolbar::new(extrude(Some(())));
    toolbar.rest(100);
    let over = mouse::Cursor::Available(ON_THE_TOOL);
    toolbar.event(
        &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        over,
    );
    toolbar.rest(1500);
    assert!(toolbar.tip().is_empty());
    toolbar.frame(1600, mouse::Cursor::Unavailable);
    toolbar.rest(1700);
    assert_eq!(toolbar.tip(), ["Extrude (E)"]);
}

#[test]
fn a_disabled_tool_leads_with_its_reason() {
    let mut toolbar = Toolbar::new(extrude(None).tip(Some("Draw a sketch first")));
    toolbar.rest(100);
    assert_eq!(toolbar.tip(), ["Draw a sketch first"]);
    toolbar.rest(1000);
    assert_eq!(
        toolbar.tip(),
        ["Draw a sketch first", "Extrude (E)", HELP.text]
    );
}

/// Holds a finger on the tool for `held` milliseconds, returning the tip before it lifts.
fn hold(toolbar: &mut Toolbar, held: u64) -> Vec<String> {
    let over = mouse::Cursor::Available(ON_THE_TOOL);
    let (id, position) = (touch::Finger(1), ON_THE_TOOL);
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    toolbar.event(
        &Event::Touch(touch::Event::FingerPressed { id, position }),
        over,
    );
    toolbar.rest(0);
    toolbar.rest(held);
    let tip = toolbar.tip();
    toolbar.event(
        &Event::Touch(touch::Event::FingerLifted { id, position }),
        over,
    );
    tip
}

#[test]
fn a_long_press_opens_the_whole_tip_and_runs_nothing() {
    let mut toolbar = Toolbar::new(extrude(Some(())));
    assert!(hold(&mut toolbar, 300).is_empty());
    assert_eq!(toolbar.pressed, 1, "a tap runs the tool");
    toolbar.frame(400, mouse::Cursor::Unavailable);
    assert_eq!(hold(&mut toolbar, 600), ["Extrude (E)", HELP.text]);
    assert_eq!(toolbar.pressed, 1, "a long press runs nothing");
    assert!(toolbar.tip().is_empty(), "the lift closes the tip");
}

#[test]
fn a_long_press_on_a_disabled_tool_opens_the_whole_tip_also_after_a_tap() {
    let mut toolbar = Toolbar::new(extrude(None).tip(Some("Draw a sketch first")));
    hold(&mut toolbar, 300);
    assert_eq!(toolbar.tip(), ["Draw a sketch first"]);
    assert_eq!(
        hold(&mut toolbar, 600),
        ["Draw a sketch first", "Extrude (E)", HELP.text]
    );
}
