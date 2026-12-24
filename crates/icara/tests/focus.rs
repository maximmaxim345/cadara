//! The keyboard's ring without the app: where it goes, and what takes it away.

use icara::focus::{self, Area, Direction, Part, Role, Walk};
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
    /// A screen reader asks for it.
    read: bool,
}

thread_local! {
    /// What a page that is read told last.
    static TOLD: std::cell::RefCell<Vec<focus::Seen>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn tell(seen: Vec<focus::Seen>) -> &'static str {
    TOLD.set(seen);
    "told"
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
            read: false,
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
        let tell = self
            .read
            .then_some(tell as fn(Vec<focus::Seen>) -> &'static str);
        let page = focus::root((self.view)()).on_seen_maybe(tell);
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

    /// Moves the ring like F6 and returns its name.
    fn jump(&mut self, direction: Direction) -> Option<String> {
        self.run(focus::jump(direction).discard());
        self.ring()
    }

    fn ring(&mut self) -> Option<String> {
        self.operate(&mut Walk::default());
        focus::shown().map(|ring| ring.name)
    }

    /// What a screen reader is told.
    fn seen(&mut self) -> Vec<focus::Seen> {
        let mut walk = Walk::reading();
        self.operate(&mut walk);
        walk.seen().into_iter().map(|(_, seen)| seen).collect()
    }

    /// Asks for the control `name` as a screen reader does.
    fn ask(&mut self, name: &str, press: bool) {
        let seen = self.seen();
        let control = seen.iter().find(|s| s.role.is_some() && s.name == name);
        let id = control
            .unwrap_or_else(|| panic!("no {name} in {seen:?}"))
            .id;
        self.run(focus::ask(id, press).discard());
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
fn a_menu_over_a_dialog_keeps_enter_and_digits_from_the_page() {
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

/// A dialog whose button opens a menu, driven by the messages the menu sends.
struct WithMenu {
    page: Page<Box<dyn Fn() -> Element<'static, &'static str>>>,
    state: std::rc::Rc<std::cell::Cell<Menu>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Closed,
    Open,
    /// With the submenu of `Length` beside it.
    Submenu,
    /// Closed by an entry that asks before it deletes.
    Question,
}

impl WithMenu {
    fn new() -> Self {
        let state = std::rc::Rc::new(std::cell::Cell::new(Menu::Closed));
        let shown = std::rc::Rc::clone(&state);
        let view = move || {
            let under = dialog(column![pill("One"), pill("open"), pill("Three")]);
            let over: Option<Element<'static, &'static str>> = match shown.get() {
                Menu::Closed => None,
                Menu::Question => Some(icara::dialog::modal(column![pill("cancel")])),
                menu => Some(icara::context_menu(
                    Point::new(100.0, 0.0),
                    &[
                        icara::menu_item("Greyed", None),
                        icara::menu_item("Edit", Some("edit")),
                        icara::menu_separator(),
                        icara::menu_item("Length", None).submenu(vec![
                            icara::menu_item("Inches", Some("inches")),
                            icara::menu_item("Millimeters", Some("millimeters")),
                        ]),
                        icara::menu_item("Delete", Some("delete")),
                    ],
                    (menu == Menu::Submenu).then_some(3),
                    |index| {
                        if index.is_some() {
                            "submenu"
                        } else {
                            "no submenu"
                        }
                    },
                    "close",
                )),
            };
            // A stack is as large as its first layer, and leaves a menu no more room than that.
            let window = space().width(iced::Fill).height(iced::Fill);
            stack![window, under].push(over).into()
        };
        Self {
            page: Page::new(Box::new(view)),
            state,
        }
    }

    /// Presses `key` and does what its message says.
    fn key(&mut self, key: Named) -> Vec<&'static str> {
        self.send(press(key, false), None)
    }

    /// Hands the page `event` with the pointer `at` a place and does what its message says.
    fn send(&mut self, event: Event, at: Option<Point>) -> Vec<&'static str> {
        let (messages, _) = self.page.send(event, at);
        for message in &messages {
            self.state.set(match *message {
                "open" | "no submenu" => Menu::Open,
                "submenu" => Menu::Submenu,
                "delete" => Menu::Question,
                _ => Menu::Closed,
            });
        }
        messages
    }

    /// Opens the menu with the ring on its button.
    fn opened_by_key() -> Self {
        let mut page = Self::new();
        page.page.step(Direction::Forward);
        page.page.step(Direction::Forward);
        assert_eq!(page.key(Named::Enter), ["open"]);
        page
    }
}

#[test]
fn a_menu_opened_by_a_key_takes_the_ring_and_gives_it_back() {
    let mut page = WithMenu::opened_by_key();
    assert_eq!(page.page.ring().as_deref(), Some("Edit"));
    let mut names = Vec::new();
    for key in [Named::ArrowDown, Named::ArrowDown, Named::ArrowDown] {
        page.key(key);
        names.push(page.page.ring().expect("a ring"));
    }
    assert_eq!(names, ["Length", "Delete", "Edit"]);
    page.key(Named::ArrowUp);
    assert_eq!(page.page.ring().as_deref(), Some("Delete"));
    page.key(Named::Home);
    assert_eq!(page.key(Named::Space), ["edit"]);
    assert_eq!(page.page.ring().as_deref(), Some("open"));
}

#[test]
fn a_key_right_after_the_one_opening_a_menu_goes_to_its_first_entry() {
    let mut page = WithMenu::opened_by_key();
    assert_eq!(page.key(Named::Enter), ["edit"]);
}

#[test]
fn a_menu_opened_without_a_ring_gets_one_with_up_or_down() {
    for (key, entry) in [(Named::ArrowDown, "Edit"), (Named::ArrowUp, "Delete")] {
        let mut page = WithMenu::new();
        page.state.set(Menu::Open);
        assert_eq!(page.page.ring(), None);
        page.key(Named::ArrowRight);
        assert_eq!(page.page.ring(), None);
        page.key(key);
        assert_eq!(page.page.ring().as_deref(), Some(entry));
        page.state.set(Menu::Closed);
        assert_eq!(page.page.ring(), None, "it has no control to go back to");
    }
}

#[test]
fn right_opens_a_submenu_and_left_closes_it() {
    let mut page = WithMenu::opened_by_key();
    assert!(page.key(Named::ArrowRight).is_empty(), "Edit has none");
    page.key(Named::ArrowDown);
    assert_eq!(page.key(Named::ArrowRight), ["submenu"]);
    assert_eq!(page.page.ring().as_deref(), Some("Inches"));
    page.key(Named::ArrowDown);
    assert_eq!(page.page.ring().as_deref(), Some("Millimeters"));
    assert_eq!(page.key(Named::ArrowLeft), ["no submenu"]);
    assert_eq!(page.page.ring().as_deref(), Some("Length"));
    assert_eq!(page.key(Named::Enter), ["submenu"]);
    page.key(Named::ArrowDown);
    assert_eq!(page.key(Named::Enter), ["millimeters"]);
    assert_eq!(page.page.ring().as_deref(), Some("open"));
}

#[test]
fn left_leaves_a_submenu_the_pointer_opened_for_its_entry() {
    let mut page = WithMenu::new();
    page.state.set(Menu::Submenu);
    page.key(Named::ArrowDown);
    assert_eq!(page.page.ring().as_deref(), Some("Inches"));
    page.key(Named::ArrowLeft);
    assert_eq!(page.page.ring().as_deref(), Some("Length"));
}

#[test]
fn an_open_menu_keeps_left_and_right_from_the_page_and_takes_home_and_end() {
    for ring in [false, true] {
        let mut page = WithMenu::new();
        page.state.set(Menu::Open);
        if ring {
            page.key(Named::ArrowDown);
        }
        for key in [Named::ArrowLeft, Named::ArrowRight] {
            let (messages, status) = page.page.send(press(key, false), None);
            assert!(messages.is_empty());
            assert_eq!(status, event::Status::Captured, "{key:?}, ring {ring}");
        }
        for (key, entry) in [(Named::End, "Delete"), (Named::Home, "Edit")] {
            let mut page = WithMenu::new();
            page.state.set(Menu::Open);
            let (_, status) = page.page.send(press(key, false), None);
            assert_eq!(status, event::Status::Captured);
            assert_eq!(page.page.ring().as_deref(), Some(entry));
        }
    }
}

/// The place of the entry `name` of the open menu.
fn entry(page: &mut WithMenu, name: &str) -> Point {
    let mut walk = Walk::default();
    page.page.operate(&mut walk);
    let entries = walk.controls();
    let entry = entries.iter().find(|entry| entry.0 == name);
    entry.expect("the entry is open").2.center()
}

#[test]
fn a_menu_opened_by_a_key_ignores_the_pointer_until_it_moves() {
    let moved = |at| Event::Mouse(iced::mouse::Event::CursorMoved { position: at });
    let redraw = || {
        let now = iced::time::Instant::now();
        Event::Window(iced::window::Event::RedrawRequested(now))
    };
    let mut page = WithMenu::opened_by_key();
    let at = entry(&mut page, "Length");
    for event in [redraw(), press(Named::Shift, false), redraw()] {
        assert!(page.send(event, Some(at)).is_empty(), "the pointer rests");
    }
    assert_eq!(page.page.ring().as_deref(), Some("Edit"));
    let at = at + iced::Vector::new(1.0, 0.0);
    assert_eq!(page.send(moved(at), Some(at)), ["submenu"]);

    let mut page = WithMenu::opened_by_key();
    let at = entry(&mut page, "Delete");
    page.send(redraw(), Some(at));
    let press = Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    page.send(press, Some(at));
    let lift = Event::Mouse(iced::mouse::Event::ButtonReleased(
        iced::mouse::Button::Left,
    ));
    assert!(
        page.send(lift, Some(at)).contains(&"delete"),
        "a press counts"
    );

    let mut page = WithMenu::new();
    page.state.set(Menu::Open);
    let at = entry(&mut page, "Length");
    assert_eq!(
        page.send(redraw(), Some(at)),
        ["submenu"],
        "opened by a press"
    );
}

#[test]
fn tab_closes_a_menu_and_goes_on_from_its_button() {
    let mut page = WithMenu::opened_by_key();
    assert_eq!(page.key(Named::Tab), ["close"]);
    assert_eq!(page.page.step(Direction::Forward).as_deref(), Some("Three"));
}

#[test]
fn a_question_a_menu_asks_starts_without_a_ring_and_gives_it_back_to_the_button() {
    let mut page = WithMenu::opened_by_key();
    page.key(Named::ArrowUp);
    assert_eq!(page.key(Named::Enter), ["delete"]);
    assert_eq!(page.page.ring(), None);
    assert_eq!(
        page.page.step(Direction::Forward).as_deref(),
        Some("cancel")
    );
    page.key(Named::Enter);
    assert_eq!(page.page.ring().as_deref(), Some("open"));
}

#[test]
fn a_press_forgets_the_button_a_menu_was_opened_from() {
    let mut page = WithMenu::opened_by_key();
    assert!(page.page.ring().is_some());
    let press = Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    page.page.send(press, Some(Point::new(5.0, 290.0)));
    page.state.set(Menu::Closed);
    assert_eq!(page.page.ring(), None);
}

/// Counts how often the page is walked.
struct Counted(std::rc::Rc<std::cell::Cell<usize>>);

impl iced::advanced::Widget<&'static str, iced::Theme, iced::Renderer> for Counted {
    fn size(&self) -> Size<iced::Length> {
        Size::new(iced::Length::Shrink, iced::Length::Shrink)
    }

    fn layout(
        &mut self,
        _tree: &mut iced::advanced::widget::Tree,
        _renderer: &iced::Renderer,
        _limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::Node::new(Size::ZERO)
    }

    fn draw(
        &self,
        _tree: &iced::advanced::widget::Tree,
        _renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &iced::advanced::renderer::Style,
        _layout: iced::advanced::Layout<'_>,
        _cursor: iced::mouse::Cursor,
        _viewport: &Rectangle,
    ) {
    }

    fn operate(
        &mut self,
        _tree: &mut iced::advanced::widget::Tree,
        _layout: iced::advanced::Layout<'_>,
        _renderer: &iced::Renderer,
        _operation: &mut dyn Operation,
    ) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn a_frame_without_a_ring_walks_the_page_only_once_after_its_control_went_away() {
    use std::{cell::Cell, rc::Rc};
    let (gone, walks) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
    let view = {
        let (gone, walks) = (Rc::clone(&gone), Rc::clone(&walks));
        move || {
            let two = (!gone.get()).then(|| pill("Two"));
            let counted = Element::new(Counted(Rc::clone(&walks)));
            dialog(
                column![pill("One")]
                    .push(two)
                    .push(pill("Three"))
                    .push(counted),
            )
        }
    };
    let mut page = Page::new(view);
    page.step(Direction::Forward);
    page.step(Direction::Forward);
    assert_eq!(page.ring().as_deref(), Some("Two"));
    gone.set(true);
    let mut frame = || {
        let before = walks.get();
        let now = iced::time::Instant::now();
        page.send(
            Event::Window(iced::window::Event::RedrawRequested(now)),
            None,
        );
        walks.get() - before
    };
    assert!(frame() > 0, "the control may only have moved");
    assert_eq!(focus::shown(), None);
    assert_eq!((frame(), frame()), (0, 0));
    assert_eq!(
        page.step(Direction::Forward).as_deref(),
        Some("Three"),
        "Tab still goes on from its place"
    );
}

/// Which pages of [`parts`] to draw.
#[derive(Clone, Copy, PartialEq)]
enum Beside {
    Nothing,
    Dialog,
    Modal,
}

type Shared<T> = std::rc::Rc<std::cell::Cell<T>>;

/// A page with its tabs drawn first, a toolbar with a greyed tool and a grid of buttons over the
/// view, beside what the cell holds.
fn parts() -> (
    Page<impl Fn() -> Element<'static, &'static str>>,
    Shared<Beside>,
) {
    let beside: Shared<Beside> = std::rc::Rc::new(std::cell::Cell::new(Beside::Nothing));
    let shown = std::rc::Rc::clone(&beside);
    let page = Page::new(move || {
        let greyed = icara::pill_button("Greyed", None::<&'static str>).explains();
        let toolbar = row![pill("Undo"), Element::from(greyed), pill("Extrude")];
        let grid = column![
            row![pill("A"), pill("B"), pill("C")],
            row![pill("D"), pill("E"), pill("F")]
        ];
        stack![column![
            focus::part(row![pill("Tab")], Part::Tabs, 0),
            focus::part(toolbar, Part::Toolbar, 0),
            focus::part(grid, Part::View, 0),
        ]]
        .push((shown.get() == Beside::Dialog).then(|| dialog(row![pill("Flip"), pill("Accept")])))
        .push(
            (shown.get() == Beside::Modal)
                .then(|| icara::dialog::modal(row![pill("Cancel"), pill("Delete")])),
        )
        .into()
    });
    (page, beside)
}

#[test]
fn tab_goes_from_part_to_part_and_arrows_move_inside_one() {
    let (mut page, _) = parts();
    let mut names = Vec::new();
    for _ in 0..4 {
        names.push(page.step(Direction::Forward).expect("a ring"));
    }
    assert_eq!(names, ["Undo", "A", "Tab", "Undo"]);
    let mut at = |key| {
        page.key(key);
        page.ring().expect("a ring")
    };
    assert_eq!(at(Named::ArrowRight), "Greyed", "its tip says why");
    assert_eq!(at(Named::ArrowRight), "Extrude");
    assert_eq!(at(Named::ArrowRight), "Extrude", "the end stays the end");
    assert_eq!(at(Named::ArrowDown), "Extrude", "there is no row below");
    assert_eq!(at(Named::Home), "Undo");
    assert_eq!(at(Named::End), "Extrude");
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("A"));
    let mut at = |key| {
        page.key(key);
        page.ring().expect("a ring")
    };
    assert_eq!(at(Named::ArrowRight), "B");
    assert_eq!(at(Named::ArrowDown), "E");
    assert_eq!(at(Named::ArrowRight), "F");
    assert_eq!(at(Named::ArrowUp), "C");
    assert_eq!(at(Named::ArrowRight), "D");
    assert_eq!(page.step(Direction::Back).as_deref(), Some("Extrude"));
}

#[test]
fn a_greyed_tool_with_the_ring_does_nothing() {
    let (mut page, _) = parts();
    page.step(Direction::Forward);
    page.key(Named::ArrowRight);
    let (messages, status) = page.send(press(Named::Space, false), None);
    assert!(messages.is_empty());
    assert_eq!(status, event::Status::Captured);
}

#[test]
fn a_dialog_opening_or_closing_takes_the_ring_from_the_page_and_f6_leads_back() {
    let (mut page, beside) = parts();
    page.step(Direction::Forward);
    page.key(Named::End);
    beside.set(Beside::Dialog);
    assert_eq!(page.ring(), None);
    assert_eq!(page.jump(Direction::Forward).as_deref(), Some("Extrude"));
    assert_eq!(page.jump(Direction::Back).as_deref(), Some("Flip"));
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Accept"));
    let mut names = Vec::new();
    for _ in 0..5 {
        names.push(page.jump(Direction::Forward).expect("a ring"));
    }
    assert_eq!(names, ["Extrude", "A", "Tab", "Accept", "Extrude"]);
    beside.set(Beside::Nothing);
    assert_eq!(page.ring(), None);
    assert_eq!(page.jump(Direction::Forward).as_deref(), Some("Extrude"));
}

#[test]
fn esc_and_a_press_take_the_ring_from_the_page_and_f6_finds_the_part_again() {
    let (mut page, _) = parts();
    page.step(Direction::Forward);
    page.step(Direction::Forward);
    page.key(Named::ArrowRight);
    page.key(Named::Escape);
    assert_eq!(page.ring(), None);
    assert_eq!(page.jump(Direction::Forward).as_deref(), Some("B"));
    let click = Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    page.send(click, Some(Point::new(390.0, 290.0)));
    assert_eq!(page.ring(), None);
    assert_eq!(page.jump(Direction::Back).as_deref(), Some("B"));
}

#[test]
fn a_modal_dialog_keeps_tab_and_f6_and_gives_the_ring_back() {
    let (mut page, beside) = parts();
    page.step(Direction::Forward);
    page.step(Direction::Forward);
    beside.set(Beside::Modal);
    assert_eq!(page.ring(), None);
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Cancel"));
    assert_eq!(page.jump(Direction::Forward).as_deref(), Some("Cancel"));
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Delete"));
    beside.set(Beside::Nothing);
    assert_eq!(page.ring().as_deref(), Some("A"));
}

#[test]
fn the_ring_moves_with_its_control_when_the_row_shifts() {
    let first: Shared<usize> = std::rc::Rc::default();
    let shown = std::rc::Rc::clone(&first);
    let mut page = Page::new(move || {
        let names = ["One", "Two", "Three", "Four"];
        let tabs = names.into_iter().skip(shown.get()).take(3).map(pill);
        focus::part(row(tabs), Part::Tabs, 0)
    });
    page.step(Direction::Forward);
    page.key(Named::End);
    first.set(1);
    assert_eq!(page.ring().as_deref(), Some("Three"));
    page.key(Named::ArrowRight);
    assert_eq!(page.ring().as_deref(), Some("Four"));
    first.set(0);
    assert_eq!(page.ring(), None, "never on another one");
}

#[test]
fn a_row_that_scrolls_sideways_shows_the_control_with_the_ring() {
    let names = [
        "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight",
    ];
    let mut page = Page::new(move || {
        let tools =
            row(names.map(|name| Element::from(icara::pill_button(name, Some(name)).width(90))));
        focus::part(icara::side_scroll::side_scroll(tools), Part::Toolbar, 0)
    });
    page.step(Direction::Forward);
    page.key(Named::End);
    let press = |button| Event::Mouse(button);
    let at = Some(Point::new(360.0, 12.0));
    page.send(
        press(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
        at,
    );
    let (messages, _) = page.send(
        press(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Left,
        )),
        at,
    );
    assert_eq!(messages, ["Eight"], "the last tool lies at the right edge");
}

/// Two panels: one with a title button and a scrolled list of rows, the row in the cell selected
/// and with `picks` only picked by a press, and one with a button.
fn lists(
    picks: bool,
) -> (
    Page<impl Fn() -> Element<'static, &'static str>>,
    Shared<Option<usize>>,
) {
    let selected: Shared<Option<usize>> = std::rc::Rc::default();
    let chosen = std::rc::Rc::clone(&selected);
    let page = Page::new(move || {
        let rows = (0..12).map(|index| {
            let name = ["One", "Two", "Three", "Four"][index % 4];
            let eye = icara::eye_toggle(false, Some("eye"));
            icara::tree_row(icara::RowIcon::Icon(icara::Icon::Part), name.to_owned())
                .trailing(eye)
                .selected(chosen.get() == Some(index))
                .picks(picks)
                .on_press("select")
                .on_double_click("open")
                .on_right_press(|at| {
                    if at.y < WINDOW.height {
                        "menu"
                    } else {
                        "menu outside"
                    }
                })
                .on_key(|key| {
                    (*key == iced::keyboard::Key::Named(Named::Delete)).then_some("delete")
                })
                .into()
        });
        let list = iced::widget::scrollable(iced::widget::column(rows)).height(150);
        column![
            focus::part(column![pill("Title"), list], Part::Panel(0), 0),
            focus::part(pill("Add"), Part::Panel(1), 0),
        ]
        .into()
    });
    (page, selected)
}

/// The messages of the next frame, which a control sends for having got the ring.
fn next_frame(page: &mut Page<impl Fn() -> Element<'static, &'static str>>) -> Vec<&'static str> {
    let now = iced::time::Instant::now();
    page.send(
        Event::Window(iced::window::Event::RedrawRequested(now)),
        None,
    )
    .0
}

#[test]
fn a_list_starts_on_its_selected_row_and_arrows_select() {
    let (mut page, selected) = lists(false);
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("One"));
    assert!(next_frame(&mut page).is_empty(), "Tab only passes it");
    page.key(Named::ArrowDown);
    assert_eq!(page.ring().as_deref(), Some("Two"));
    assert_eq!(next_frame(&mut page), ["select"]);
    assert!(next_frame(&mut page).is_empty(), "once");
    page.key(Named::ArrowUp);
    page.key(Named::ArrowUp);
    assert_eq!(page.ring().as_deref(), Some("Title"));
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Add"));
    selected.set(Some(6));
    assert_eq!(page.step(Direction::Forward).as_deref(), Some("Three"));
}

#[test]
fn keys_open_a_row_and_its_menu_at_the_row() {
    let (mut page, _) = lists(false);
    page.step(Direction::Forward);
    page.key(Named::End);
    next_frame(&mut page);
    assert_eq!(page.key(Named::Enter), ["open"]);
    assert_eq!(page.key(Named::Space), ["menu"], "the list is scrolled");
    assert_eq!(page.key(Named::ContextMenu), ["menu"]);
    assert_eq!(page.key(Named::Delete), ["delete"]);
    let held = page.send(press(Named::Space, true), None);
    assert!(held.0.is_empty());
}

#[test]
fn a_row_keeps_the_keys_of_rows_from_the_page_unless_the_page_selected_it() {
    let hide = Event::Keyboard(iced::keyboard::Event::KeyPressed {
        key: iced::keyboard::Key::Character("h".into()),
        modified_key: iced::keyboard::Key::Character("h".into()),
        physical_key: iced::keyboard::key::Physical::Unidentified(
            iced::keyboard::key::NativeCode::Unidentified,
        ),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::empty(),
        text: Some("h".into()),
        repeat: false,
    });
    for (leaves, status) in [
        (false, event::Status::Captured),
        (true, event::Status::Ignored),
    ] {
        let mut page = Page::new(move || {
            let icon = icara::RowIcon::Icon(icara::Icon::Part);
            let row = icara::tree_row(icon, "One".to_owned()).on_press("select");
            let row = if leaves { row.leaves_keys() } else { row };
            focus::part(row, Part::Panel(0), 0)
        });
        page.step(Direction::Forward);
        next_frame(&mut page);
        // The first of them selects a row that Tab only passed.
        let mut selects = if leaves { vec!["select"] } else { Vec::new() };
        for key in [Named::F2, Named::Delete, Named::Backspace] {
            let sent = page.send(press(key, false), None);
            assert_eq!(sent, (std::mem::take(&mut selects), status));
        }
        assert_eq!(page.send(hide.clone(), None), (Vec::new(), status));
        let other = page.send(press(Named::F6, false), None).1;
        assert_eq!(other, event::Status::Ignored);
    }
}

#[test]
fn a_row_that_picks_is_picked_by_a_key_and_not_by_the_ring() {
    let (mut page, _) = lists(true);
    page.step(Direction::Forward);
    page.key(Named::ArrowDown);
    assert!(next_frame(&mut page).is_empty());
    assert_eq!(page.key(Named::Space), ["select"]);
    assert_eq!(page.key(Named::Enter), ["select"]);
}

#[test]
fn what_lies_out_of_reach_keeps_no_ring() {
    let covered: Shared<bool> = std::rc::Rc::default();
    let cover = std::rc::Rc::clone(&covered);
    let mut page = Page::new(move || {
        let under = row![
            focus::part(pill("Under"), Part::Toolbar, 0),
            dialog(pill("Beside")),
        ];
        let under = if cover.get() {
            focus::unreachable(under)
        } else {
            under.into()
        };
        row![under, focus::part(pill("Drawer"), Part::View, 0)].into()
    });
    assert_eq!(page.jump(Direction::Forward).as_deref(), Some("Under"));
    covered.set(true);
    assert_eq!(page.ring(), None);
    for _ in 0..2 {
        assert_eq!(page.step(Direction::Forward).as_deref(), Some("Drawer"));
    }
}

#[test]
fn a_list_in_a_dialog_is_one_stop() {
    let mut page = Page::new(|| {
        let row = |name: &str| {
            let icon = icara::RowIcon::Icon(icara::Icon::Part);
            let row = icara::tree_row(icon, name.to_owned()).trailing(pill("Eye"));
            Element::from(row.on_press("select"))
        };
        let list = column![row("One"), text("Heading"), row("Two")].spacing(4);
        dialog(column![pill("Stop"), list, pill("Close")])
    });
    let mut names = Vec::new();
    for _ in 0..3 {
        names.push(page.step(Direction::Forward).expect("a ring"));
    }
    assert_eq!(names, ["Stop", "One", "Close"]);
    page.step(Direction::Back);
    page.key(Named::ArrowDown);
    assert_eq!(page.ring().as_deref(), Some("Two"));
}

#[test]
fn a_checked_box_is_no_place_to_start_at() {
    let mut page = Page::new(|| {
        let checked = icara::checkbox("Checked", true, |_| "Checked");
        focus::area(row![pill("One"), checked], Area::Part(Part::Toolbar), 1)
    });
    assert_eq!(page.jump(Direction::Forward).as_deref(), Some("One"));
}

/// A page of two buttons, the first named and greyed as the cells say.
fn asked() -> (
    Page<impl Fn() -> Element<'static, &'static str>>,
    Shared<&'static str>,
    Shared<bool>,
) {
    let name = std::rc::Rc::new(std::cell::Cell::new("One"));
    let greyed: Shared<bool> = std::rc::Rc::default();
    let (named, grey) = (std::rc::Rc::clone(&name), std::rc::Rc::clone(&greyed));
    let page = Page::new(move || {
        let name = named.get();
        let first = icara::pill_button(name, (!grey.get()).then_some(name)).explains();
        focus::part(row![first, pill("Two")], Part::Toolbar, 0)
    });
    (page, name, greyed)
}

#[test]
fn a_press_that_waits_goes_to_no_other_control() {
    let (mut page, name, greyed) = asked();
    page.ask("One", true);
    assert_eq!(next_frame(&mut page), ["One"]);

    page.ask("One", true);
    name.set("Other");
    assert!(next_frame(&mut page).is_empty(), "another control");

    page.ask("Other", true);
    greyed.set(true);
    page.seen();
    greyed.set(false);
    assert!(next_frame(&mut page).is_empty(), "greyed since");
}

#[test]
fn a_press_waits_through_the_next_request() {
    let (mut page, ..) = asked();
    page.ask("One", true);
    page.ask("Two", false);
    assert_eq!(next_frame(&mut page), ["One"]);
    assert_eq!(page.ring().as_deref(), Some("Two"));
}

#[test]
fn a_greyed_control_takes_the_ring_but_no_press() {
    let (mut page, _, greyed) = asked();
    greyed.set(true);
    page.ask("One", true);
    assert_eq!(page.ring(), None);
    page.ask("One", false);
    assert_eq!(page.ring().as_deref(), Some("One"));
    assert!(next_frame(&mut page).is_empty());
}

#[test]
fn a_greyed_control_says_why_and_another_keeps_its_tip() {
    let greyed: Shared<bool> = std::rc::Rc::default();
    let grey = std::rc::Rc::clone(&greyed);
    let mut page = Page::new(move || {
        let button = icara::pill_button("One", (!grey.get()).then_some("One"));
        focus::part(
            icara::tooltip(button, "Pick a face first"),
            Part::Toolbar,
            0,
        )
    });
    assert_eq!(page.seen()[0].value, "");
    greyed.set(true);
    assert_eq!(page.seen()[0].value, "Pick a face first");
}

#[test]
fn what_is_scrolled_out_has_no_place_on_screen() {
    let (mut page, _) = lists(false);
    let rows = |page: &mut Page<_>| {
        let mut seen = page.seen();
        seen.retain(|seen| seen.role == Some(Role::Row));
        assert_eq!(seen.len(), 12);
        seen
    };
    let top = rows(&mut page);
    let first = top[0].bounds.expect("it shows");
    let bottom = first.y + 150.0;
    assert_eq!(top[11].bounds, None);
    for row in top.iter().filter_map(|row| row.bounds) {
        assert!(row.y >= first.y && row.y + row.height <= bottom, "{row:?}");
    }
    page.step(Direction::Forward);
    page.key(Named::End);
    let end = rows(&mut page);
    assert_eq!(end[0].bounds, None);
    assert!(end[11].bounds.is_some());
}

#[test]
fn a_field_called_like_its_text_is_told_with_it() {
    let text: Shared<&'static str> = std::rc::Rc::default();
    let typed = std::rc::Rc::clone(&text);
    let mut page = Page::new(move || {
        let input = iced::widget::text_input("Name", typed.get());
        focus::part(icara::name_field(input, typed.get()), Part::Title, 0)
    });
    assert_eq!(page.seen()[0].value, "", "only the hint shows");
    text.set("Name");
    assert_eq!(page.seen()[0].value, "Name");
}

#[test]
fn an_alert_waits_for_the_end_of_a_drag() {
    let failed: Shared<bool> = std::rc::Rc::default();
    let fails = std::rc::Rc::clone(&failed);
    let mut page = Page::new(move || {
        let alert = fails.get().then(|| focus::alert(text("Too thin")));
        focus::part(column![pill("One")].push(alert), Part::View, 0)
    });
    page.read = true;
    let told = || TOLD.with_borrow(|told| told.iter().any(|s| s.name == "Too thin" && s.alert));
    let button = iced::mouse::Button::Left;
    let at = Some(Point::new(390.0, 290.0));
    page.send(Event::Mouse(iced::mouse::Event::ButtonPressed(button)), at);
    failed.set(true);
    next_frame(&mut page);
    assert!(!told(), "the drag goes on");
    page.send(Event::Mouse(iced::mouse::Event::ButtonReleased(button)), at);
    next_frame(&mut page);
    assert!(told());
}
