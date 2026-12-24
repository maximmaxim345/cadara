//! What the foot of a dialog draws.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{Headless, Renderer as _, Style};
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, Widget};
use iced::time::Instant;
use iced::widget::{column, container, space, stack, text};
use iced::{mouse, window, Color, Element, Event, Font, Length, Pixels, Rectangle, Size};
use iced_runtime::user_interface::{Cache, UserInterface};

const WINDOW: Size = Size::new(600.0, 400.0);
const FOOT: f32 = 32.0;

/// A list whose scrollbar draws nothing: iced gives the bar a layer of its own, here an empty one.
struct IdleBar;

impl Widget<(), iced::Theme, iced::Renderer> for IdleBar {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        renderer.with_layer(layout.bounds(), |_| {});
    }
}

/// The pixels of a panel with `foot` below a list, without a pointer on it, unless `backend` lacks a
/// graphics adapter. Only `wgpu` merges layers.
fn pixels(backend: &str, foot: Element<'_, ()>) -> Option<Vec<u8>> {
    let renderer = iced::Renderer::new(Font::DEFAULT, Pixels(16.0), Some(backend));
    let Some(mut renderer) = iced::futures::executor::block_on(renderer) else {
        eprintln!("Skipped: no headless {backend} renderer is available.");
        return None;
    };
    let page = stack![
        space().width(Length::Fill).height(Length::Fill),
        container(column![text("Title"), Element::new(IdleBar), foot])
            .style(icara::theme::panel_style),
    ];
    let mut ui = UserInterface::build(page, WINDOW, Cache::default(), &mut renderer);
    let cursor = mouse::Cursor::Unavailable;
    // A button draws as disabled until its first redraw event.
    let redraw = Event::Window(window::Event::RedrawRequested(Instant::now()));
    let _ = ui.update(
        &[redraw],
        cursor,
        &mut renderer,
        &mut clipboard::Null,
        &mut Vec::new(),
    );
    let style = Style {
        text_color: Color::BLACK,
    };
    ui.draw(&mut renderer, &iced::Theme::Light, &style, cursor);
    Some(renderer.screenshot(Size::new(600, 400), 1.0, Color::WHITE))
}

/// How many dark pixels the label in the left and in the right half of `foot` has.
fn ink(backend: &str, foot: Element<'_, ()>) -> Option<[usize; 2]> {
    let pixels = pixels(backend, foot)?;
    Some([0, 300].map(|from| {
        let rows = (400 - FOOT as usize + 6)..394;
        rows.flat_map(|y| (from + 20..from + 280).map(move |x| (y * 600 + x) * 4))
            .filter(|at| pixels[*at] < 120)
            .count()
    }))
}

#[test]
fn a_footer_draws_both_labels_without_a_pointer_on_it() {
    for backend in ["tiny-skia", "wgpu"] {
        let foot = icara::action_footer(("Cancel", Some(())), ("Insert", Some(())));
        let Some([cancel, insert]) = ink(backend, foot) else {
            continue;
        };
        assert!(cancel > 20, "{backend}: Cancel has {cancel} dark pixels");
        assert!(insert > 20, "{backend}: Insert has {insert} dark pixels");
    }
}
