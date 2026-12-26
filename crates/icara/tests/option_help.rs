use icara::pointer::Kind;
use icara::{drawings, ChoiceHelp, OptionHelp};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::time::{Duration, Instant};
use iced::{touch, window, Color, Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};
use std::sync::{Mutex, MutexGuard};

const HELP: &[OptionHelp] = &[
    OptionHelp::of_choices(
        "Type",
        &[
            ChoiceHelp::new("Bore", "A flat step on top.").frame(drawings::HOLE_COUNTERBORE),
            ChoiceHelp::new("Sink", "A cone on top."),
        ],
    ),
    OptionHelp::new("Threaded", "Marks the hole for a thread."),
    OptionHelp::new("Bottom", "How the hole ends."),
];
const NO_BOTTOM: &str = "A hole through everything has none";
const WHY: &str = "Pick an axis first";
const WINDOW: Size = Size::new(700.0, 400.0);
/// As wide as the rows, so a card lies on them.
const PHONE: Size = Size::new(320.0, 400.0);

/// The density and the pointer used last belong to the whole process.
static SERIAL: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct Texts(Vec<(String, Rectangle)>);

impl Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: Rectangle, text: &str) {
        self.0.push((text.to_owned(), bounds));
    }
}

/// The rows of a dialog with help and the frames it drew.
struct Dialog {
    element: Element<'static, &'static str>,
    tree: Tree,
    node: layout::Node,
    renderer: iced::Renderer,
    start: Instant,
    pressed: Vec<&'static str>,
    window: Size,
    _serial: MutexGuard<'static, ()>,
}

/// The rows, with the choice `second` after Plain.
fn rows(second: &'static str) -> Element<'static, &'static str> {
    let rows = iced::widget::column![
        icara::caption(
            "Type",
            iced::widget::row![
                icara::segment_button("Plain", true, Some("plain")),
                icara::segment_button(second, false, Some("bore")),
                icara::segment_button("Flip", false, None),
            ],
        ),
        icara::checkbox("Threaded", false, |_| "threaded"),
        icara::caption(
            "Bottom, for a hole with a distance",
            iced::widget::row![icara::segment_button("Flat", true, None)],
        ),
    ]
    .width(300.0);
    (icara::option_help(rows, HELP).greyed("Flip", WHY))
        .greyed("Bottom", NO_BOTTOM)
        .into()
}

impl Dialog {
    fn new(touched: bool) -> Self {
        Self::in_window(WINDOW, touched)
    }

    fn in_window(window: Size, touched: bool) -> Self {
        let serial = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        icara::density::set_forced(touched);
        icara::pointer::note_kind(if touched { Kind::Touch } else { Kind::Mouse });
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        let mut element = rows("Bore");
        let mut tree = Tree::new(&element);
        let limits = layout::Limits::new(Size::ZERO, window);
        let node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        let mut dialog = Self {
            element,
            tree,
            node,
            renderer,
            start: Instant::now(),
            pressed: Vec::new(),
            window,
            _serial: serial,
        };
        dialog.frame(0, mouse::Cursor::Unavailable);
        dialog
    }

    /// Shows the choice `name` in the place of Bore.
    fn swap_bore(&mut self, name: &'static str) {
        self.element = rows(name);
        self.tree.diff(&self.element);
        let limits = layout::Limits::new(Size::ZERO, self.window);
        self.node = (self.element.as_widget_mut()).layout(&mut self.tree, &self.renderer, &limits);
    }

    /// Moves the mouse to `at` and draws the frames of the next second there, from `after` on.
    fn stay(&mut self, at: Point, after: u64) {
        let cursor = mouse::Cursor::Available(at);
        let moved = mouse::Event::CursorMoved { position: at };
        self.event(&Event::Mouse(moved), cursor);
        self.frame(after, cursor);
        self.frame(after + 1000, cursor);
    }

    /// Presses and lets go of the left button at `at`.
    fn click(&mut self, at: Point) {
        for event in [
            mouse::Event::CursorMoved { position: at },
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ] {
            self.event(&Event::Mouse(event), mouse::Cursor::Available(at));
        }
    }

    /// The middle of the `?` of the row `name`.
    fn mark(&mut self, name: &str) -> Point {
        #[derive(Default)]
        struct Marks(Vec<Rectangle>);
        impl Operation for Marks {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }

            fn custom(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: Rectangle,
                state: &mut dyn std::any::Any,
            ) {
                if state.is::<icara::HelpMark>() {
                    self.0.push(bounds);
                }
            }
        }
        let mut marks = Marks::default();
        self.element.as_widget_mut().operate(
            &mut self.tree,
            Layout::new(&self.node),
            &self.renderer,
            &mut marks,
        );
        let row = self.place(name).center_y();
        let mark = marks
            .0
            .into_iter()
            .find(|m| (m.center_y() - row).abs() < 1.0);
        mark.expect("the row has a `?`").center()
    }

    /// Where the open card lies.
    fn card_place(&mut self) -> Rectangle {
        let all = Rectangle::with_size(self.window);
        let mut overlay = self
            .element
            .as_widget_mut()
            .overlay(
                &mut self.tree,
                Layout::new(&self.node),
                &self.renderer,
                &all,
                Vector::ZERO,
            )
            .expect("a card is open");
        let node = overlay.as_overlay_mut().layout(&self.renderer, self.window);
        node.bounds()
    }

    /// Sends `event` to the open card and, unless that takes it, to the rows, as iced does.
    fn event(&mut self, event: &Event, cursor: mouse::Cursor) {
        let mut messages = Vec::new();
        let mut taken = false;
        if let Some(mut overlay) = self.element.as_widget_mut().overlay(
            &mut self.tree,
            Layout::new(&self.node),
            &self.renderer,
            &Rectangle::with_size(self.window),
            Vector::ZERO,
        ) {
            let overlay = overlay.as_overlay_mut();
            let node = overlay.layout(&self.renderer, self.window);
            let mut shell = Shell::new(&mut messages);
            overlay.update(
                event,
                Layout::new(&node),
                cursor,
                &self.renderer,
                &mut clipboard::Null,
                &mut shell,
            );
            taken = shell.is_event_captured();
        }
        if taken {
            return;
        }
        self.element.as_widget_mut().update(
            &mut self.tree,
            event,
            Layout::new(&self.node),
            cursor,
            &self.renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(self.window),
        );
        self.pressed.extend(messages);
    }

    /// Draws a frame `after` milliseconds after the start.
    fn frame(&mut self, after: u64, cursor: mouse::Cursor) {
        let now = self.start + Duration::from_millis(after);
        self.event(&Event::Window(window::Event::RedrawRequested(now)), cursor);
    }

    /// The place of the text `name`.
    fn place(&mut self, name: &str) -> Rectangle {
        let mut texts = Texts::default();
        self.element.as_widget_mut().operate(
            &mut self.tree,
            Layout::new(&self.node),
            &self.renderer,
            &mut texts,
        );
        let found = texts.0.into_iter().find(|(text, _)| text == name);
        found.expect("the dialog shows it").1
    }

    fn rest(&mut self, name: &str, after: u64) {
        let at = self.place(name).center();
        self.frame(after, mouse::Cursor::Available(at));
    }

    /// The middle of the `?` of the row Type.
    fn type_mark(&mut self) -> Point {
        let label = self.place("Type");
        Point::new(
            label.x + icara::text_width("Type", icara::theme::TEXT_SMALL) + 12.0,
            label.center_y(),
        )
    }

    fn tap(&mut self, at: Point) {
        let id = touch::Finger(0);
        let cursor = mouse::Cursor::Available(at);
        for event in [
            touch::Event::FingerPressed { id, position: at },
            touch::Event::FingerLifted { id, position: at },
        ] {
            self.event(&Event::Touch(event), cursor);
        }
    }

    /// The lines of the open card.
    fn card(&mut self) -> Vec<String> {
        let mut texts = Texts::default();
        let overlay = self.element.as_widget_mut().overlay(
            &mut self.tree,
            Layout::new(&self.node),
            &self.renderer,
            &Rectangle::with_size(self.window),
            Vector::ZERO,
        );
        if let Some(mut overlay) = overlay {
            let node = overlay.as_overlay_mut().layout(&self.renderer, self.window);
            assert!(
                Rectangle::with_size(self.window).is_within(&node.bounds())
                    || node.bounds().is_within(&Rectangle::with_size(self.window)),
                "the card lies in the window"
            );
            overlay
                .as_overlay_mut()
                .operate(Layout::new(&node), &self.renderer, &mut texts);
        }
        texts.0.into_iter().map(|(text, _)| text).collect()
    }

    /// Counts the dark pixels inside the open card, laid out in one call and drawn in another
    /// as iced does.
    fn ink(&mut self) -> usize {
        use iced::advanced::Renderer as _;

        let theme = iced::Theme::Light;
        let style = iced::advanced::renderer::Style {
            text_color: Color::BLACK,
        };
        let all = Rectangle::with_size(self.window);
        let mut card = layout::Node::default();
        for drawn in [false, true] {
            let mut overlay = self
                .element
                .as_widget_mut()
                .overlay(
                    &mut self.tree,
                    Layout::new(&self.node),
                    &self.renderer,
                    &all,
                    Vector::ZERO,
                )
                .expect("a card is open");
            let overlay = overlay.as_overlay_mut();
            if drawn {
                self.renderer.with_layer(all, |renderer| {
                    let cursor = mouse::Cursor::Unavailable;
                    overlay.draw(renderer, &theme, &style, Layout::new(&card), cursor);
                });
            } else {
                card = overlay.layout(&self.renderer, self.window);
            }
        }
        let inside = card.bounds().shrink(4.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let size = Size::new(self.window.width as u32, self.window.height as u32);
        let pixels = self.renderer.screenshot(size, 1.0, Color::WHITE);
        let places = (0..size.height).flat_map(|y| (0..size.width).map(move |x| (x, y)));
        #[allow(clippy::cast_precision_loss)]
        let within = |(x, y): (u32, u32)| inside.contains(Point::new(x as f32, y as f32));
        places
            .zip(pixels.as_chunks::<4>().0)
            .filter(|(place, _)| within(*place))
            .filter(|(_, pixel)| pixel[..3].iter().all(|part| *part < 100))
            .count()
    }
}

#[test]
fn a_card_opens_once_the_pointer_rested_on_a_choice_or_a_label() {
    let mut dialog = Dialog::new(false);
    dialog.rest("Bore", 100);
    assert!(dialog.card().is_empty(), "not while the pointer passes");
    dialog.rest("Bore", 950);
    assert_eq!(dialog.card(), ["Bore", "A flat step on top."]);
    dialog.rest("Plain", 1000);
    assert!(dialog.card().is_empty(), "this one needs none");
    dialog.rest("Type", 1100);
    dialog.rest("Type", 1950);
    let all = [
        "Type",
        "Bore",
        "A flat step on top.",
        "Sink",
        "A cone on top.",
    ];
    assert_eq!(dialog.card(), all);
    dialog.rest("Threaded", 2000);
    let next = ["Threaded", "Marks the hole for a thread."];
    assert_eq!(dialog.card(), next, "an open card goes on at once");
}

#[test]
fn a_press_works_and_closes_the_card() {
    let mut dialog = Dialog::new(false);
    dialog.rest("Bore", 100);
    dialog.rest("Bore", 950);
    let over = mouse::Cursor::Available(dialog.place("Bore").center());
    dialog.event(
        &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        over,
    );
    dialog.event(
        &Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        over,
    );
    assert_eq!(dialog.pressed, ["bore"]);
    assert!(dialog.card().is_empty());
    dialog.rest("Bore", 3000);
    assert!(dialog.card().is_empty(), "until the pointer comes back");
}

#[test]
fn a_press_opens_no_card_of_the_option_it_put_under_the_mouse() {
    let mut dialog = Dialog::new(false);
    let at = dialog.place("Bore").center();
    dialog.stay(at, 100);
    dialog.event(
        &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        mouse::Cursor::Available(at),
    );
    dialog.swap_bore("Sink");
    dialog.stay(at, 2000);
    assert!(dialog.place("Sink").contains(at), "it lies there now");
    dialog.stay(at + Vector::new(2.0, 1.0), 4000);
    assert!(dialog.card().is_empty(), "the mouse has not left it");
    let away = dialog.place("Plain").center();
    dialog.stay(away, 6000);
    dialog.stay(at, 8000);
    assert_eq!(dialog.card(), ["Sink", "A cone on top."]);
}

#[test]
fn a_click_on_the_question_mark_keeps_the_card_until_the_next_click() {
    let mut dialog = Dialog::new(false);
    let mark = dialog.mark("Type");
    let card = [
        "Type",
        "Bore",
        "A flat step on top.",
        "Sink",
        "A cone on top.",
    ];
    dialog.click(mark);
    assert_eq!(dialog.card(), card, "at once");
    let threaded = dialog.place("Threaded").center();
    dialog.stay(threaded, 1000);
    dialog.stay(Point::new(650.0, 380.0), 3000);
    assert_eq!(dialog.card(), card, "wherever the mouse goes");
    dialog.click(mark);
    assert!(dialog.card().is_empty());
    dialog.stay(mark, 5000);
    assert!(dialog.card().is_empty(), "until the mouse comes back");
    dialog.click(mark);
    assert_eq!(dialog.card(), card);
    dialog.click(Point::new(650.0, 380.0));
    assert!(dialog.card().is_empty(), "a click elsewhere closes it");
    dialog.click(mark);
    let bore = dialog.place("Bore").center();
    dialog.click(bore);
    assert!(dialog.card().is_empty());
    assert_eq!(dialog.pressed, ["bore"], "and still picks what it hits");
}

#[test]
fn resting_on_the_question_mark_opens_the_card_like_the_label() {
    let mut dialog = Dialog::new(false);
    let mark = dialog.mark("Threaded");
    dialog.frame(100, mouse::Cursor::Available(mark));
    assert!(dialog.card().is_empty(), "not while the pointer passes");
    dialog.stay(mark, 200);
    let card = ["Threaded", "Marks the hole for a thread."];
    assert_eq!(dialog.card(), card);
    dialog.stay(Point::new(650.0, 380.0), 3000);
    assert!(dialog.card().is_empty(), "it closes when the mouse leaves");
}

#[test]
fn a_click_on_the_question_mark_of_a_check_box_leaves_its_check() {
    for touched in [false, true] {
        let mut dialog = Dialog::new(false);
        icara::density::set_forced(touched);
        let mark = dialog.mark("Threaded");
        dialog.click(mark);
        assert!(!dialog.card().is_empty());
        assert!(dialog.pressed.is_empty());
        let label = dialog.place("Threaded").center();
        dialog.click(label);
        assert_eq!(dialog.pressed, ["threaded"]);
    }
}

#[test]
fn a_click_on_the_card_a_click_opened_only_closes_it() {
    let mut dialog = Dialog::in_window(PHONE, false);
    let mark = dialog.mark("Type");
    let bounds = dialog.place("Bore");
    let bore = Point::new(bounds.center_x(), bounds.y + 1.0);
    dialog.click(mark);
    assert!(dialog.card_place().contains(bore), "the card covers it");
    dialog.click(bore);
    assert!(dialog.card().is_empty());
    assert!(dialog.pressed.is_empty(), "what lies under it stays");
}

#[test]
fn a_greyed_control_says_why_at_once() {
    let mut dialog = Dialog::new(false);
    dialog.rest("Flip", 100);
    assert_eq!(dialog.card(), [WHY]);
    assert!(dialog.ink() > 100, "its words are drawn");
}

#[test]
fn the_label_of_a_greyed_row_says_why_too() {
    let mut dialog = Dialog::new(false);
    let why = format!("{NO_BOTTOM}.");
    dialog.rest("Bottom, for a hole with a distance", 100);
    assert_eq!(dialog.card(), ["Bottom", &why, "How the hole ends."]);
}

#[test]
fn a_finger_opens_and_closes_the_card_of_a_row_at_its_question_mark() {
    let mut dialog = Dialog::new(true);
    let mark = dialog.type_mark();
    dialog.tap(mark);
    let all = [
        "Type",
        "Bore",
        "A flat step on top.",
        "Sink",
        "A cone on top.",
    ];
    assert_eq!(dialog.card(), all);
    dialog.tap(mark);
    assert!(dialog.card().is_empty());
    let bore = dialog.place("Bore");
    dialog.tap(Point::new(bore.center_x(), bore.y + 1.0));
    assert_eq!(dialog.pressed, ["bore"], "a tap on a choice still picks it");
    assert!(dialog.card().is_empty());
    let flip = dialog.place("Flip").center();
    dialog.tap(flip);
    assert_eq!(dialog.card(), [WHY]);
}

#[test]
fn a_tap_on_the_card_only_closes_it() {
    let mut dialog = Dialog::in_window(PHONE, true);
    let mark = dialog.type_mark();
    dialog.tap(mark);
    let bounds = dialog.place("Bore");
    let bore = Point::new(bounds.center_x(), bounds.y + 1.0);
    assert!(dialog.card_place().contains(bore), "the card covers it");
    dialog.tap(bore);
    assert!(dialog.card().is_empty());
    assert!(dialog.pressed.is_empty(), "what lies under it stays");
    dialog.tap(bore);
    assert_eq!(dialog.pressed, ["bore"]);
}
