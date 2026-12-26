use icara::{drawings, Icon, Tool, ToolGroup, ToolHelp};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::time::{Duration, Instant};
use iced::{touch, window, Element, Event, Pixels, Point, Rectangle, Size, Vector};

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
        let group = ToolGroup::new("Create", vec![tool]);
        let end = iced::widget::space().into();
        Self::showing(icara::fitting_toolbar(vec![group], end, |_, _| ()))
    }

    fn showing(mut element: Element<'static, ()>) -> Self {
        icara::fonts::load();
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            icara::fonts::SANS,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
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

    /// Shows `tool` in place of the one so far, like the page after a message.
    fn show(&mut self, tool: Tool<()>) {
        let group = ToolGroup::new("Create", vec![tool]);
        let end = iced::widget::space().into();
        self.element = icara::fitting_toolbar(vec![group], end, |_, _| ());
        self.tree.diff(&self.element);
        let limits = layout::Limits::new(Size::ZERO, WINDOW);
        self.node = self
            .element
            .as_widget_mut()
            .layout(&mut self.tree, &self.renderer, &limits);
    }

    /// Moves the mouse off the tool.
    fn leave(&mut self, after: u64) {
        let position = Point::new(300.0, 200.0);
        let cursor = mouse::Cursor::Available(position);
        self.event(
            &Event::Mouse(mouse::Event::CursorMoved { position }),
            cursor,
        );
        self.frame(after, cursor);
    }

    fn rest(&mut self, after: u64) {
        self.frame(after, mouse::Cursor::Available(ON_THE_TOOL));
    }

    /// The lines of the open tip.
    fn tip(&mut self) -> Vec<String> {
        self.placed_tip().0
    }

    /// The lines of the open tip and where it lies.
    fn placed_tip(&mut self) -> (Vec<String>, Rectangle) {
        let mut bounds = Rectangle::default();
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
            let mut tip = Layout::new(&node);
            while let Some(inner) = tip
                .children()
                .next()
                .filter(|_| tip.position() == Point::ORIGIN)
            {
                tip = inner;
            }
            bounds = tip.bounds();
            overlay
                .as_overlay_mut()
                .operate(Layout::new(&node), &self.renderer, &mut texts);
        }
        (texts.0, bounds)
    }
}

/// The lines of the tip and where it lies in the window, once the pointer rested on the entry at
/// `entry` of a menu `left` in the window.
fn menu_tip(left: f32, entry: usize) -> (Vec<String>, Rectangle) {
    let items = [
        icara::menu_item("Extrude", Some(())).help(Some(HELP)),
        icara::menu_item("Shell", None)
            .detail("Make a body first")
            .help(Some(HELP)),
        icara::menu_item("Fit", Some(())),
    ];
    let menu = icara::context_menu(Point::new(left, 0.0), &items, None, |_| (), ());
    let mut toolbar = Toolbar::showing(menu);
    #[allow(clippy::cast_precision_loss, reason = "a menu has three entries")]
    let at = Point::new(left + 30.0, 36.0f32.mul_add(entry as f32, 18.0));
    let over = mouse::Cursor::Available(at);
    toolbar.frame(100, over);
    assert!(toolbar.tip().is_empty(), "the entry shows its name itself");
    toolbar.frame(1000, over);
    toolbar.placed_tip()
}

#[test]
fn the_tip_of_a_menu_entry_opens_beside_the_menu() {
    let (lines, at) = menu_tip(0.0, 0);
    assert_eq!(lines, ["Extrude", HELP.text]);
    assert!(at.x >= icara::menu::MENU_WIDTH, "{at:?} covers the menu");
    let (lines, at) = menu_tip(WINDOW.width - icara::menu::MENU_WIDTH, 1);
    assert_eq!(lines, ["Make a body first", "Shell", HELP.text]);
    let menu = WINDOW.width - icara::menu::MENU_WIDTH;
    assert!(
        at.x >= 0.0 && at.x + at.width <= menu,
        "{at:?} covers the menu"
    );
}

#[test]
fn an_entry_without_help_has_no_tip() {
    assert!(menu_tip(0.0, 2).0.is_empty());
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
    toolbar.leave(1600);
    toolbar.rest(1700);
    assert_eq!(toolbar.tip(), ["Extrude (E)"]);
}

#[test]
fn a_press_that_greys_its_tool_opens_no_tip_either() {
    let mut toolbar = Toolbar::new(extrude(Some(())));
    toolbar.rest(100);
    let over = mouse::Cursor::Available(ON_THE_TOOL);
    toolbar.event(
        &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        over,
    );
    toolbar.show(extrude(None).tip(Some("Press Accept or Cancel first")));
    toolbar.event(
        &Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        over,
    );
    // A frame without a pointer is no pointer that left.
    toolbar.frame(150, mouse::Cursor::Unavailable);
    toolbar.rest(200);
    toolbar.rest(1500);
    assert!(toolbar.tip().is_empty());
    toolbar.leave(1600);
    toolbar.rest(1700);
    assert_eq!(toolbar.tip(), ["Press Accept or Cancel first"]);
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
