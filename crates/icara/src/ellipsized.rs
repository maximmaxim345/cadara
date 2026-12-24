//! One line of text that ends in an ellipsis where it doesn't fit.

use iced::advanced::layout::{self, Layout};
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::advanced::widget::{tree, Operation, Tree};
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
        ..Ellipsized::default()
    })
}

/// `content` on one line at `size`, its middle cut and replaced by an ellipsis where it doesn't fit, so both ends stay readable.
pub fn ellipsized_middle<'a, Message: 'a>(
    content: impl Into<String>,
    size: f32,
) -> Element<'a, Message> {
    Element::new(Ellipsized {
        content: content.into(),
        size,
        middle: true,
        ..Ellipsized::default()
    })
}

/// A sentence of `before`, `name` and `after` on one line, only the middle of `name` cut to fit.
///
/// It leaves a width of `beside` free in a row for what comes after it.
#[must_use]
pub fn ellipsized_name<'a, Message: 'a>(
    [before, name, after]: [String; 3],
    size: f32,
    beside: f32,
) -> Element<'a, Message> {
    Element::new(Ellipsized {
        content: name,
        around: [before, after],
        size,
        beside,
        middle: true,
        ..Ellipsized::default()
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
    /// What stands before and after the content and is never cut.
    around: [String; 2],
    size: f32,
    max_width: f32,
    /// Width of the room it leaves free.
    beside: f32,
    middle: bool,
}

impl Default for Ellipsized {
    fn default() -> Self {
        Self {
            content: String::new(),
            around: [String::new(), String::new()],
            size: crate::theme::TEXT_BODY,
            max_width: f32::INFINITY,
            beside: 0.0,
            middle: false,
        }
    }
}

/// The shown paragraph and what it was shaped for, so a layout shapes again only after a change.
#[derive(Default)]
struct State {
    shaped_for: Option<(String, f32, f32)>,
    paragraph: Paragraph,
}

impl Ellipsized {
    fn whole(&self) -> String {
        let [before, after] = &self.around;
        format!("{before}{}{after}", self.content)
    }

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

    /// The most of the content that fits `max_width` with an ellipsis after its start, or in its middle.
    fn fitted(&self, renderer: &iced::Renderer, max_width: f32) -> Paragraph {
        let [before, after] = &self.around;
        let whole = self.paragraph(renderer, &self.whole());
        if whole.min_width() <= max_width {
            return whole;
        }
        let ends: Vec<usize> = self.content.char_indices().map(|(at, _)| at).collect();
        let at = |char: usize| ends.get(char).copied().unwrap_or(self.content.len());
        let cut = |chars: usize| {
            let (head, tail) = if self.middle {
                (chars.div_ceil(2), chars / 2)
            } else {
                (chars, 0)
            };
            let start = self.content[..at(head)].trim_end();
            let end = self.content[at(ends.len() - tail)..].trim_start();
            self.paragraph(renderer, &format!("{before}{start}\u{2026}{end}{after}"))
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
        let max_width = self.max_width.min(limits.max().width - self.beside);
        let state = tree.state.downcast_mut::<State>();
        let shaped_for = Some((self.whole(), self.size, max_width));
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

    fn operate(
        &mut self,
        _tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.text(None, layout.bounds(), &self.whole());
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
