//! One line of text that ends in an ellipsis where it doesn't fit.

use iced::advanced::layout::{self, Layout};
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::advanced::widget::{tree, Tree};
use iced::advanced::{mouse, renderer, Widget};
use iced::{Element, Length, Pixels, Rectangle, Size};

type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;

/// `content` on one line at `size`, its end cut and replaced by an ellipsis past `max_width`.
pub fn ellipsized<'a, Message: 'a>(
    content: impl Into<String>,
    size: f32,
    max_width: f32,
) -> Element<'a, Message> {
    Element::new(Ellipsized {
        content: content.into(),
        size,
        max_width,
    })
}

/// Width of `content` on one line at `size` in the app's sans font.
#[must_use]
pub fn text_width(content: &str, size: f32) -> f32 {
    Paragraph::with_text(text::Text {
        content,
        bounds: Size::INFINITE,
        size: Pixels(size),
        line_height: text::LineHeight::default(),
        font: iced::Font {
            family: crate::theme::SANS,
            ..iced::Font::DEFAULT
        },
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::default(),
        wrapping: text::Wrapping::None,
    })
    .min_width()
}

struct Ellipsized {
    content: String,
    size: f32,
    max_width: f32,
}

/// The shown paragraph and what it was shaped for, so a layout shapes again only after a change.
#[derive(Default)]
struct State {
    shaped_for: Option<(String, f32, f32)>,
    paragraph: Paragraph,
}

impl Ellipsized {
    fn paragraph(&self, renderer: &iced::Renderer, content: &str) -> Paragraph {
        Paragraph::with_text(text::Text {
            content,
            bounds: Size::INFINITE,
            size: Pixels(self.size),
            line_height: text::LineHeight::default(),
            font: renderer.default_font(),
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::default(),
            wrapping: text::Wrapping::None,
        })
    }

    /// The longest start of the content that fits `max_width` with an ellipsis after it.
    fn fitted(&self, renderer: &iced::Renderer, max_width: f32) -> Paragraph {
        let whole = self.paragraph(renderer, &self.content);
        if whole.min_width() <= max_width {
            return whole;
        }
        let ends: Vec<usize> = self.content.char_indices().map(|(at, _)| at).collect();
        let cut = |chars: usize| {
            let start = self.content[..ends[chars]].trim_end();
            self.paragraph(renderer, &format!("{start}\u{2026}"))
        };
        let (mut fits, mut wide) = (0, ends.len());
        while wide - fits > 1 {
            let middle = usize::midpoint(fits, wide);
            if cut(middle).min_width() <= max_width {
                fits = middle;
            } else {
                wide = middle;
            }
        }
        cut(fits)
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Ellipsized {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let max_width = self.max_width.min(limits.max().width);
        let state = tree.state.downcast_mut::<State>();
        let shaped_for = Some((self.content.clone(), self.size, max_width));
        if state.shaped_for != shaped_for {
            state.paragraph = self.fitted(renderer, max_width);
            state.shaped_for = shaped_for;
        }
        layout::Node::new(limits.resolve(
            Length::Shrink,
            Length::Shrink,
            state.paragraph.min_bounds(),
        ))
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        renderer.fill_paragraph(
            &tree.state.downcast_ref::<State>().paragraph,
            layout.bounds().position(),
            style.text_color,
            *viewport,
        );
    }
}
