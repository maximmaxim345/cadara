//! The keyboard's ring without the app: where it goes, and what takes it away.

use icara::focus::{self, Area, Direction, Walk};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::operation::Outcome;
use iced::advanced::widget::Operation;
use iced::keyboard::key::{Named, NativeCode, Physical};
use iced::keyboard::{self, Key, Location, Modifiers};
use iced::widget::{column, row, scrollable, space, stack, text};
use iced::{event, Element, Event, Font, Pixels, Point, Rectangle, Size, Task};
use iced_runtime::user_interface::{Cache, UserInterface};
use iced_runtime::Action;

const WINDOW: Size = Size::new(400.0, 300.0);

/// A page and what of it lasts from one view to the next.
struct Page<F> {
    view: F,
    cache: Option<Cache>,
    renderer: iced::Renderer,
}

impl<F: Fn() -> Element<'static, &'static str>> Page<F> {
    fn new(view: F) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        Self {
            view,
            cache: Some(Cache::default()),
            renderer,
        }
    }

    fn with<R>(
        &mut self,
        run: impl FnOnce(
            &mut UserInterface<'static, &'static str, iced::Theme, iced::Renderer>,
            &mut iced::Renderer,
        ) -> R,
    ) -> R {
        let cache = self.cache.take().expect("the cache is back");
        let page = focus::root((self.view)());
        let mut ui = UserInterface::build(page, WINDOW, cache, &mut self.renderer);
        let result = run(&mut ui, &mut self.renderer);
        self.cache = Some(ui.into_cache());
        result
    }

    fn send(&mut self, event: Event, at: Option<Point>) -> (Vec<&'static str>, event::Status) {
        let cursor = at.map_or(iced::mouse::Cursor::Unavailable, |at| {
            iced::mouse::Cursor::Available(at)
        });
        self.with(|ui, renderer| {
            let mut messages = Vec::new();
            let (_, status) = ui.update(
                &[event],
                cursor,
                renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            (messages, status[0])
        })
    }

    fn key(&mut self, key: Named) -> Vec<&'static str> {
        self.send(press(key, false), None).0
    }

    /// Moves the ring like Tab and returns its name.
    fn step(&mut self, direction: Direction) -> Option<String> {
        self.run(focus::step(direction, None, false).discard());
        self.ring()
    }

    fn ring(&mut self) -> Option<String> {
        self.operate(&mut Walk::default());
        focus::shown().map(|ring| ring.name)
    }

    fn operate(&mut self, operation: &mut dyn Operation) {
        self.with(|ui, renderer| ui.operate(renderer, operation));
    }

    fn run(&mut self, task: Task<()>) {
        use iced::futures::StreamExt;
        let Some(mut actions) = iced_runtime::task::into_stream(task) else {
            return;
        };
        while let Some(action) = iced::futures::executor::block_on(actions.next()) {
            if let Action::Widget(mut operation) = action {
                loop {
                    self.operate(operation.as_mut());
                    match operation.finish() {
                        Outcome::Chain(next) => operation = next,
                        _ => break,
                    }
                }
            }
        }
    }
}

fn press(key: Named, repeat: bool) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(key),
        modified_key: Key::Named(key),
        physical_key: Physical::Unidentified(NativeCode::Unidentified),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat,
    })
}

fn typed(text: &str) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Character(text.into()),
        modified_key: Key::Character(text.into()),
        physical_key: Physical::Unidentified(NativeCode::Unidentified),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: Some(text.into()),
        repeat: false,
    })
}

fn release(key: Named) -> Event {
    Event::Keyboard(keyboard::Event::KeyReleased {
        key: Key::Named(key),
        modified_key: Key::Named(key),
        physical_key: Physical::Unidentified(NativeCode::Unidentified),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
    })
}

fn pill(name: &'static str) -> Element<'static, &'static str> {
    icara::pill_button(name, Some(name)).into()
}

fn dialog(content: impl Into<Element<'static, &'static str>>) -> Element<'static, &'static str> {
    focus::area(content, Area::Dialog, 1)
}

#[test]
fn the_ring_goes_through_an_area_and_around_its_end_both_ways() {
    let mut page = Page::new(|| dialog(column![pill("One"), pill("Two"), pill("Three")]));
    let mut names = Vec::new();
    for _ in 0..4 {
        names.push(page.step(Direction::Forward).expect("a ring"));
    }
    assert_eq!(names, ["One", "Two", "Three", "One"]);
    assert_eq!(page.step(Direction::Back).as_deref(), Some("Three"));
    assert_eq!(page.key(Named::Space), ["Three"]);
    assert_eq!(page.key(Named::Enter), ["Three"]);
}

#[test]
fn a_stop_under_a_modal_dialog_is_never_reached() {
    let mut page = Page::new(|| {
        stack![
            dialog(column![pill("Under"), pill("Below")]),
            icara::dialog::modal(column![pill("Cancel"), pill("Delete")]),
        ]
        .into()
    });
    let mut names = Vec::new();
    for _ in 0..3 {
        names.push(page.step(Direction::Forward).expect("a ring"));
    }
    assert_eq!(names, ["Cancel", "Delete", "Cancel"]);
}

#[test]
fn a_greyed_button_is_passed_over() {
    let mut page = Page::new(|| {
        dialog(column![
            pill("One"),
            Element::from(icara::pill_button("Greyed", None::<&'static str>)),
            pill("Two")
        ])
    });
    page.step(Direction::Forward);
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Two"));
}

#[test]
fn a_stop_out_of_sight_is_scrolled_into_view() {
    let mut page = Page::new(|| {
        dialog(scrollable(column![pill("Top"), space().height(900), pill("Bottom")]).height(200))
    });
    page.step(Direction::Forward);
    page.step(Direction::Forward);

    let mut seen = Seen::default();
    page.operate(&mut seen);
    let (view, moved) = seen.scrolled.expect("the page scrolls");
    let bottom = seen.bottom.expect("Bottom is drawn");
    let y = bottom.y - moved;
    assert!(
        y >= view.y && y + bottom.height <= view.y + view.height,
        "Bottom at {y} in {view:?}"
    );
}

/// Where the scrolled content lies and the last text in it.
#[derive(Default)]
struct Seen {
    scrolled: Option<(Rectangle, f32)>,
    bottom: Option<Rectangle>,
}

impl Operation for Seen {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&iced::widget::Id>,
        bounds: Rectangle,
        _content: Rectangle,
        translation: iced::Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        self.scrolled = Some((bounds, translation.y));
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: Rectangle, _text: &str) {
        self.bottom = Some(bounds);
    }
}

#[test]
fn the_ring_follows_its_name_and_goes_on_from_its_place_once_it_is_gone() {
    use std::cell::Cell;
    use std::rc::Rc;
    let gone = Rc::new(Cell::new(false));
    let shown = Rc::clone(&gone);
    let mut page = Page::new(move || {
        dialog(
            column![pill("One")]
                .push((!shown.get()).then(|| pill("Two")))
                .push(pill("Three")),
        )
    });
    page.step(Direction::Forward);
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Two"));

    gone.set(true);
    assert_eq!(page.ring(), None, "never onto Three");
    assert_eq!(page.key(Named::Space), [""; 0]);
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Three"));
}

#[test]
fn a_press_takes_the_ring_away_and_a_key_goes_to_the_page_again() {
    let mut page = Page::new(|| dialog(column![pill("One"), pill("Two")]));
    page.step(Direction::Forward);
    let at = Point::new(390.0, 290.0);
    page.send(
        Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
        Some(at),
    );
    assert_eq!(page.ring(), None);
    let (messages, status) = page.send(press(Named::Space, false), None);
    assert!(messages.is_empty());
    assert_eq!(status, event::Status::Ignored, "Space is the page's again");
}

#[test]
fn a_held_key_presses_once_until_it_is_released() {
    use std::cell::Cell;
    use std::rc::Rc;
    let open = Rc::new(Cell::new(true));
    let shown = Rc::clone(&open);
    let mut page = Page::new(move || {
        if shown.get() {
            dialog(pill("One"))
        } else {
            pill("Page")
        }
    });
    let repeat = |page: &mut Page<_>, key| page.send(press(key, true), None);
    page.step(Direction::Forward);
    assert_eq!(page.key(Named::Space), ["One"]);
    let (messages, status) = repeat(&mut page, Named::Space);
    assert!(messages.is_empty());
    assert_eq!(status, event::Status::Captured, "and goes nowhere else");

    open.set(false);
    let (_, status) = repeat(&mut page, Named::Space);
    assert_eq!(status, event::Status::Captured, "also without its control");
    assert_eq!(repeat(&mut page, Named::Enter).1, event::Status::Ignored);
    page.send(release(Named::Space), None);
    assert_eq!(repeat(&mut page, Named::Space).1, event::Status::Ignored);
}

#[test]
fn enter_is_left_to_the_page_in_a_dialog_it_accepts() {
    let mut page = Page::new(|| {
        icara::Dialog::new("Step", column![pill("One")])
            .actions(("Cancel", Some("Cancel")), ("Accept", Some("Accept")))
            .floating(200.0)
    });
    let mut left = Vec::new();
    for _ in 0..3 {
        let ring = page.step(Direction::Forward).expect("a ring");
        assert_eq!(page.key(Named::Space), [ring.as_str()]);
        let (messages, status) = page.send(press(Named::Enter, false), None);
        let taken = status == event::Status::Captured;
        assert_eq!(taken, messages == [ring.as_str()], "{ring}: {messages:?}");
        left.push((ring, taken));
    }
    let left: Vec<_> = left.iter().map(|(n, taken)| (n.as_str(), *taken)).collect();
    assert_eq!(left, [("One", false), ("Accept", true), ("Cancel", true)]);
}

#[test]
fn a_closed_dialog_forgets_the_place_of_its_ring() {
    use std::cell::Cell;
    use std::rc::Rc;
    let open = Rc::new(Cell::new(true));
    let shown = Rc::clone(&open);
    let mut page = Page::new(move || {
        if shown.get() {
            icara::dialog::modal(column![pill("Cancel"), pill("Delete")])
        } else {
            pill("Page")
        }
    });
    page.step(Direction::Forward);
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Delete"));
    open.set(false);
    assert_eq!(page.ring(), None);
    open.set(true);
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Cancel"));
}

#[test]
fn a_menu_over_a_dialog_keeps_the_ring_out_of_it() {
    let mut page = Page::new(|| {
        stack![
            dialog(pill("Under")),
            icara::context_menu(
                Point::new(10.0, 10.0),
                &[icara::menu_item("Entry", Some("Entry"))],
                None,
                |_| "hover",
                "dismiss",
            ),
        ]
        .into()
    });
    assert_eq!(page.step(Direction::Forward), None);
    for key in [press(Named::Enter, false), typed("5")] {
        let (messages, status) = page.send(key, None);
        assert!(messages.is_empty());
        assert_eq!(status, event::Status::Captured, "the page never hears it");
    }
}

#[test]
fn enter_goes_to_the_page_under_a_menu_without_a_dialog_and_under_a_question() {
    let menu = || {
        icara::context_menu(
            Point::new(10.0, 10.0),
            &[icara::menu_item("Entry", Some("Entry"))],
            None,
            |_| "hover",
            "dismiss",
        )
    };
    let mut page = Page::new(|| stack![pill("Row"), menu()].into());
    let (_, status) = page.send(press(Named::Enter, false), None);
    assert_eq!(status, event::Status::Ignored, "a menu over the page");

    let mut page =
        Page::new(|| stack![dialog(pill("Under")), icara::dialog::modal(pill("Delete"))].into());
    let (_, status) = page.send(press(Named::Enter, false), None);
    assert_eq!(status, event::Status::Ignored, "the page answers with it");
    let (_, status) = page.send(typed("5"), None);
    assert_eq!(status, event::Status::Captured);
}

#[test]
fn deleting_with_the_ring_on_a_number_never_reaches_the_page() {
    let mut page =
        Page::new(|| dialog(focus::stop(text("5"), "Offset", focus::Role::Number).enabled(true)));
    let (_, status) = page.send(press(Named::Backspace, false), None);
    assert_eq!(status, event::Status::Ignored, "without a ring it does");
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Offset"));
    for key in [Named::Backspace, Named::Delete] {
        let (_, status) = page.send(press(key, false), None);
        assert_eq!(status, event::Status::Captured);
        assert_eq!(page.ring().as_deref(), Some("Offset"));
    }
}

#[test]
fn a_row_of_choices_is_one_stop_entered_at_the_chosen_one() {
    let mut page = Page::new(|| {
        let choice = |name, chosen| icara::segment_button(name, chosen, Some(name));
        dialog(column![
            pill("Before"),
            row![
                choice("Add", false),
                choice("Subtract", true),
                choice("New body", false),
            ],
            pill("After"),
        ])
    });
    page.step(Direction::Forward);
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Subtract"));
    assert!(page.key(Named::ArrowRight).is_empty(), "nothing is chosen");
    assert_eq!(page.ring().as_deref(), Some("New body"));
    page.key(Named::ArrowRight);
    assert_eq!(page.ring().as_deref(), Some("New body"), "the row ends");
    page.key(Named::Home);
    assert_eq!(page.ring().as_deref(), Some("Add"));
    assert_eq!(page.key(Named::Space), ["Add"]);
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("After"));
}
