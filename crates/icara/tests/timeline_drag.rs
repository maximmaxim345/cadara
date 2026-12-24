//! A dragged row of a timeline draws where the pointer holds it, under the line of the gap it
//! would drop into.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::time::{Duration, Instant};
use iced::widget::{container, text};
use iced::{touch, window, Color, Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};

const ROW: f32 = 30.0;
/// Top of the second row, under the rail's origin dot.
const SECOND_ROW_TOP: f32 = 12.0 + ROW;
const WINDOW: Size<u32> = Size::new(300, 160);
const VIEWPORT: Rectangle = Rectangle {
    x: 0.0,
    y: 0.0,
    width: 300.0,
    height: 160.0,
};

/// A timeline of three steps reading "Step".
struct Steps {
    element: Element<'static, (usize, usize)>,
    tree: Tree,
    node: layout::Node,
    renderer: iced::Renderer,
    drops: Vec<(usize, usize)>,
}

impl Steps {
    /// Steps that may move anywhere when `allowed`.
    fn new(allowed: bool) -> Self {
        let step = || {
            let name = text("Step").color(Color::BLACK);
            let row = container(name).width(200).height(ROW);
            (row.into(), icara::RailMark::Active)
        };
        let mut element: Element<'_, _> = icara::timeline((0..3).map(|_| step()).collect())
            .on_reorder(
                move |_, _| icara::DropLine {
                    allowed,
                    indent: 0.0,
                },
                |from, to| (from, to.rows_above),
            )
            .into();
        let renderer: iced::Renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("tiny-skia renders headless");
        let mut tree = Tree::new(&element);
        let limits = layout::Limits::new(Size::ZERO, VIEWPORT.size());
        let node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        Self {
            element,
            tree,
            node,
            renderer,
            drops: vec![],
        }
    }

    /// Sends `event` with the pointer at `at` in the list.
    fn send(&mut self, event: Event, at: Point) {
        self.element.as_widget_mut().update(
            &mut self.tree,
            &event,
            Layout::new(&self.node),
            mouse::Cursor::Available(at),
            &self.renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut self.drops),
            &VIEWPORT,
        );
    }

    /// Presses the mouse at the first of `points` and moves it through the others.
    fn drag(&mut self, points: &[Point]) {
        let press = mouse::Event::ButtonPressed(mouse::Button::Left);
        self.send(Event::Mouse(press), points[0]);
        for at in &points[1..] {
            let moved = mouse::Event::CursorMoved { position: *at };
            self.send(Event::Mouse(moved), *at);
        }
    }

    /// Where the timeline draws something over the window while its list is scrolled by `down`.
    fn overlay(&mut self, down: f32) -> Option<Rectangle> {
        let mut overlay = self.element.as_widget_mut().overlay(
            &mut self.tree,
            Layout::new(&self.node),
            &self.renderer,
            &VIEWPORT,
            Vector::new(0.0, -down),
        )?;
        let node = overlay
            .as_overlay_mut()
            .layout(&self.renderer, VIEWPORT.size());
        Some(node.bounds())
    }

    /// Counts the pixels right of the rail between the heights `top` and `bottom` whose color
    /// is `wanted`, with the unscrolled list and the dragged row drawn.
    fn count(&mut self, top: f32, bottom: f32, wanted: impl Fn([u8; 3]) -> bool) -> usize {
        use iced::advanced::Renderer as _;

        let theme = iced::Theme::Light;
        let style = iced::advanced::renderer::Style {
            text_color: Color::BLACK,
        };
        let cursor = mouse::Cursor::Unavailable;
        self.element.as_widget().draw(
            &self.tree,
            &mut self.renderer,
            &theme,
            &style,
            Layout::new(&self.node),
            cursor,
            &VIEWPORT,
        );
        let mut overlay = self
            .element
            .as_widget_mut()
            .overlay(
                &mut self.tree,
                Layout::new(&self.node),
                &self.renderer,
                &VIEWPORT,
                Vector::ZERO,
            )
            .expect("the dragged row is drawn");
        let overlay = overlay.as_overlay_mut();
        let ghost = overlay.layout(&self.renderer, VIEWPORT.size());
        self.renderer.with_layer(VIEWPORT, |renderer| {
            overlay.draw(renderer, &theme, &style, Layout::new(&ghost), cursor);
        });
        let pixels = self.renderer.screenshot(WINDOW, 1.0, Color::WHITE);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (left, rows) = (
            icara::timeline::GUTTER as usize + 4,
            top as usize..bottom as usize,
        );
        pixels
            .as_chunks::<{ WINDOW.width as usize * 4 }>()
            .0
            .iter()
            .take(rows.end)
            .skip(rows.start)
            .flat_map(|row| row.as_chunks::<4>().0.iter().skip(left))
            .filter(|pixel| wanted([pixel[0], pixel[1], pixel[2]]))
            .count()
    }
}

/// A point in the second row, 10 px under its top.
fn in_second_row() -> Point {
    Point::new(100.0, SECOND_ROW_TOP + 10.0)
}

#[test]
fn a_dragged_row_follows_the_pointer() {
    let start = in_second_row();
    let mut steps = Steps::new(true);

    steps.drag(&[start, start + Vector::new(3.0, -25.0)]);

    let row = steps.overlay(0.0).expect("the dragged row is drawn");
    assert!(
        (row.y - (SECOND_ROW_TOP - 25.0)).abs() < 0.5,
        "the row keeps the place under the pointer it was picked up at: {row:?}"
    );
    assert!(
        (row.height - ROW).abs() < 0.5,
        "the dragged row keeps its height: {row:?}"
    );
}

#[test]
fn a_dragged_row_stays_at_the_pointer_while_the_list_scrolls_under_it() {
    let start = in_second_row();
    let mut steps = Steps::new(true);
    assert_eq!(steps.overlay(8.0), None);
    steps.drag(&[start, start - Vector::new(0.0, 25.0)]);
    let before = steps.overlay(8.0).expect("the dragged row is drawn");
    assert!(
        (before.y - (SECOND_ROW_TOP - 25.0 - 8.0)).abs() < 0.5,
        "a scrolled list draws the row at the pointer: {before:?}"
    );

    let after = steps.overlay(20.0).expect("the dragged row is drawn");

    assert_eq!(after, before, "the pointer did not move");
}

#[test]
fn a_row_drops_into_the_gap_the_scrolled_list_shows_at_the_pointer() {
    let start = in_second_row();
    let held = start - Vector::new(0.0, 20.0);
    for (down, gap) in [(0.0, 1), (2.0 * ROW, 3)] {
        let mut steps = Steps::new(true);
        steps.overlay(0.0);
        steps.drag(&[start, held]);

        steps.overlay(down);
        let release = mouse::Event::ButtonReleased(mouse::Button::Left);
        steps.send(Event::Mouse(release), held + Vector::new(0.0, down));

        assert_eq!(steps.drops, [(1, gap)], "scrolled by {down}");
    }
}

#[test]
fn a_finger_holds_a_dragged_row_by_its_middle() {
    let start = in_second_row();
    let held = start - Vector::new(0.0, 25.0);
    let id = touch::Finger(1);
    let mut steps = Steps::new(true);
    let press = touch::Event::FingerPressed {
        id,
        position: start,
    };
    steps.send(Event::Touch(press), start);
    let later = Instant::now() + Duration::from_secs(5);
    steps.send(Event::Window(window::Event::RedrawRequested(later)), start);

    let moved = touch::Event::FingerMoved { id, position: held };
    steps.send(Event::Touch(moved), held);

    let row = steps.overlay(0.0).expect("the dragged row is drawn");
    assert!(
        (row.center_y() - held.y).abs() < 0.5,
        "the finger at {held:?} holds the row at {row:?}"
    );
}

#[test]
fn a_row_pressed_without_moving_draws_nothing_over_the_window() {
    let start = in_second_row();
    let mut steps = Steps::new(true);

    steps.drag(&[start, start - Vector::new(0.0, 2.0)]);

    assert_eq!(steps.overlay(0.0), None);
}

#[test]
fn a_dragged_row_keeps_its_name_at_the_pointer_and_in_its_place() {
    let start = in_second_row();
    let mut steps = Steps::new(true);
    steps.drag(&[start, start + Vector::new(0.0, 60.0)]);
    let dark = |pixel: [u8; 3]| pixel.iter().all(|c| *c < 0x90);

    let below_the_list = 3.0f32.mul_add(ROW, 12.0);
    let held = steps.count(below_the_list, below_the_list + ROW, dark);
    let own = steps.count(SECOND_ROW_TOP, SECOND_ROW_TOP + ROW, dark);

    assert!(own > 20, "the row in the list reads its name: {own}");
    assert!(held > 20, "the row at the pointer reads its name: {held}");
}

#[test]
fn the_line_of_the_drop_shows_over_the_dragged_row_red_where_it_may_not_go() {
    let start = in_second_row();
    // The row covers the end of the list, its text lies above and below the line there.
    let end = 3.0f32.mul_add(ROW, 12.0);
    for (allowed, color) in [(true, icara::theme::ACCENT), (false, icara::theme::DANGER)] {
        let mut steps = Steps::new(allowed);
        steps.drag(&[start, start + Vector::new(0.0, 45.0)]);
        let row = steps.overlay(0.0).expect("the dragged row is drawn");
        assert!(row.y < end && end < row.y + row.height, "{row:?}");

        let [red, green, blue, _] = color.into_rgba8();
        let line = steps.count(end - 1.0, end + 1.0, |pixel| {
            pixel
                .iter()
                .zip([red, green, blue])
                .all(|(a, b)| a.abs_diff(b) <= 2)
        });

        assert!(
            line >= 2 * 190,
            "a line as wide as the row shows the gap, allowed {allowed}: {line} pixels"
        );
    }
}
