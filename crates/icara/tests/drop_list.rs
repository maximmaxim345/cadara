//! The list a field drops stays within the window and scrolls to its last entry, also where neither
//! side of the field has room for all of it.

use iced::advanced::clipboard;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::operation::{Outcome, Scrollable};
use iced::advanced::widget::{Id, Operation};
use iced::widget::{column, space};
use iced::{mouse, touch, Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};
use iced_runtime::user_interface::{Cache, UserInterface};
use iced_runtime::Action;

const LIST: Id = Id::new("list");
const COUNT: usize = 20;
/// A phone held sideways.
const WINDOW: Size = Size::new(400.0, 390.0);

/// The list on screen, with all it holds.
#[derive(Default)]
struct Found(Option<(Rectangle, Rectangle, Vector)>);

impl Operation for Found {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        scrolled: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&LIST) {
            self.0 = Some((bounds, content, scrolled));
        }
    }
}

/// A window with an open list of sizes whose field starts at `y`.
struct Window {
    y: f32,
    cache: Cache,
    renderer: iced::Renderer,
}

impl Window {
    fn new(y: f32) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        Self {
            y,
            cache: Cache::default(),
            renderer,
        }
    }

    fn with<T>(
        &mut self,
        act: impl FnOnce(
            &mut UserInterface<'_, usize, iced::Theme, iced::Renderer>,
            &mut iced::Renderer,
        ) -> T,
    ) -> T {
        let choices = (0..COUNT).map(|i| icara::Choice {
            label: format!("M{i}"),
            detail: String::new(),
            on_pick: i,
        });
        let field = icara::choice_field("Size", choices.collect(), None, true, COUNT, LIST);
        let page: Element<'_, usize> = column![space().height(self.y), field].into();
        let cache = std::mem::take(&mut self.cache);
        let mut ui = UserInterface::build(page, WINDOW, cache, &mut self.renderer);
        let result = act(&mut ui, &mut self.renderer);
        self.cache = ui.into_cache();
        result
    }

    fn list(&mut self) -> (Rectangle, Rectangle, Vector) {
        let mut found = Found::default();
        self.with(|ui, renderer| ui.operate(renderer, &mut found));
        found.0.expect("the list is open")
    }

    fn show(&mut self, index: usize) {
        use iced::futures::StreamExt;
        let task = icara::show_choice::<usize>(LIST, index);
        let mut actions = iced_runtime::task::into_stream(task).expect("it scrolls");
        while let Some(action) = iced::futures::executor::block_on(actions.next()) {
            if let Action::Widget(mut operation) = action {
                self.with(|ui, renderer| ui.operate(renderer, operation.as_mut()));
                assert!(!matches!(operation.finish(), Outcome::Chain(_)));
            }
        }
    }

    fn send(&mut self, events: &[Event], at: Point) -> Vec<usize> {
        let mut messages = Vec::new();
        self.with(|ui, renderer| {
            let cursor = mouse::Cursor::Available(at);
            let _ = ui.update(
                events,
                cursor,
                renderer,
                &mut clipboard::Null,
                &mut messages,
            );
        });
        messages
    }

    fn click(&mut self, at: Point) -> Vec<usize> {
        use mouse::{Button, Event as Mouse};
        let mut messages = self.send(&[Event::Mouse(Mouse::ButtonPressed(Button::Left))], at);
        messages.extend(self.send(&[Event::Mouse(Mouse::ButtonReleased(Button::Left))], at));
        messages
    }

    /// Drags a finger from `from` up by `by`.
    fn drag_up(&mut self, from: Point, by: f32) {
        let id = touch::Finger(0);
        self.send(
            &[Event::Touch(touch::Event::FingerPressed {
                id,
                position: from,
            })],
            from,
        );
        for step in 1..=10_u8 {
            let position = from - Vector::new(0.0, by * f32::from(step) / 10.0);
            self.send(
                &[Event::Touch(touch::Event::FingerMoved { id, position })],
                position,
            );
        }
        let position = from - Vector::new(0.0, by);
        self.send(
            &[Event::Touch(touch::Event::FingerLifted { id, position })],
            position,
        );
    }
}

/// The height of the field, its gaps and some of a row.
const FIELD: f32 = 40.0;

#[test]
fn a_list_lies_within_the_window_and_scrolls_to_its_last_entry() {
    for y in [0.0, 60.0, 120.0, 150.0, 170.0, 190.0, 220.0, 300.0, 360.0] {
        let mut window = Window::new(y);
        let (list, content, _) = window.list();
        assert!(
            list.is_within(&Rectangle::with_size(WINDOW)),
            "the list of a field at {y}: {list:?}"
        );
        // Beside the field, on the side with more room.
        let above = list.y + list.height <= y;
        assert!(above || list.y > y, "the field at {y}: {list:?}");
        let room = y.max(WINDOW.height - y - FIELD);
        let most = content.height.min(7.5 * content.height / COUNT as f32);
        assert!(
            list.height > most.min(room - FIELD / 2.0) - 0.5,
            "the field at {y} has {room} px: {list:?}"
        );

        for _ in 0..8 {
            window.drag_up(list.center(), list.height / 2.5);
        }
        let last = Point::new(list.center_x(), list.y + list.height - 6.0);
        assert_eq!(window.click(last), [COUNT - 1], "the field at {y}");
    }
}

#[test]
fn a_cut_list_shows_the_entry_it_is_scrolled_to() {
    for y in [150.0, 170.0, 190.0] {
        for index in [0, 7, 12, COUNT - 1] {
            let mut window = Window::new(y);
            window.show(index);
            let (list, content, scrolled) = window.list();
            let row = content.height / COUNT as f32;
            let middle = content.y + (index as f32 + 0.5) * row - scrolled.y;
            let inside = list.y + row / 2.0 - 0.5..=list.y + list.height - row / 2.0 + 0.5;
            assert!(inside.contains(&middle), "{index} at {middle} in {list:?}");
        }
    }
}
