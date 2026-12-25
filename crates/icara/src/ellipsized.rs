//! Text on one or a few lines that ends in an ellipsis where it doesn't fit.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::PoisonError;

use iced::advanced::graphics::text::{font_system, Version};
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

/// [`ellipsized`] in the serif font of headings.
pub fn ellipsized_heading<'a, Message: 'a>(
    content: impl Into<String>,
    size: f32,
    max_width: f32,
) -> Element<'a, Message> {
    Element::new(Ellipsized {
        content: content.into(),
        size,
        font: Some(crate::fonts::SERIF_SEMIBOLD),
        max_width,
        cut: Cut::End,
        lines: 1,
    })
}

/// `content` at `size`, wrapped onto at most `lines` lines, its end cut and replaced by an ellipsis past them.
pub fn ellipsized_lines<'a, Message: 'a>(
    content: impl Into<String>,
    size: f32,
    lines: u16,
) -> Element<'a, Message> {
    Element::new(Ellipsized {
        content: content.into(),
        size,
        lines,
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
        cut: Cut::Middle,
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
        cut: Cut::Middle,
        ..Ellipsized::default()
    })
}

/// `content` on one line at `size`, its last `kept` bytes whole and the text before them cut and
/// replaced by an ellipsis where it doesn't fit, its middle once even those bytes don't or for
/// `kept` 0.
pub fn ellipsized_before<'a, Message: 'a>(
    content: impl Into<String>,
    size: f32,
    kept: usize,
) -> Element<'a, Message> {
    let content = content.into();
    let kept = kept.min(content.len());
    let cut = if kept > 0 && content.is_char_boundary(content.len() - kept) {
        Cut::Before(kept)
    } else {
        Cut::Middle
    };
    Element::new(Ellipsized {
        content,
        size,
        cut,
        ..Ellipsized::default()
    })
}

/// `content` on one line at `size` in `font`, cut with an ellipsis past `max_width` and then shown whole in its tip.
#[must_use]
pub fn cut_line<'a, Message: 'a>(
    content: &str,
    size: f32,
    font: iced::Font,
    max_width: f32,
) -> Element<'a, Message> {
    let line = Element::new(Ellipsized {
        content: content.to_owned(),
        size,
        font: Some(font),
        max_width,
        ..Ellipsized::default()
    });
    if width_in(content, size, font) > max_width {
        crate::tooltip(line, content.to_owned())
    } else {
        line
    }
}

/// The app's sans font, which it draws text in unless told otherwise.
pub const TEXT_FONT: iced::Font = crate::fonts::SANS;
/// The most widths kept, enough for every value of a large sketch.
const WIDTHS: usize = 4096;

/// The widths [`text_width`] measured with the fonts of `fonts`, by the bits of their size.
#[derive(Default)]
struct Widths {
    fonts: Version,
    count: usize,
    by_size: HashMap<u32, HashMap<String, f32>>,
}

thread_local! {
    static MEASURED: RefCell<Widths> = RefCell::default();
}

/// Width of `content` on one line at `size` in the app's sans font.
#[must_use]
pub fn text_width(content: &str, size: f32) -> f32 {
    let fonts = font_system()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .version();
    MEASURED.with_borrow_mut(|widths| {
        if widths.fonts != fonts || widths.count == WIDTHS {
            *widths = Widths {
                fonts,
                ..Widths::default()
            };
        }
        let of_size = widths.by_size.entry(size.to_bits()).or_default();
        if let Some(width) = of_size.get(content) {
            return *width;
        }
        let width = width_in(content, size, TEXT_FONT);
        of_size.insert(content.to_owned(), width);
        widths.count += 1;
        width
    })
}

fn width_in(content: &str, size: f32, font: iced::Font) -> f32 {
    laid_out(content, size, font, Size::INFINITE, text::Wrapping::None).min_width()
}

/// Height of `content` at `size` in the app's sans font, on lines at most `width` wide.
#[must_use]
pub fn text_height(content: &str, size: f32, width: f32) -> f32 {
    laid_out(
        content,
        size,
        TEXT_FONT,
        Size::new(width, f32::INFINITY),
        text::Wrapping::default(),
    )
    .min_height()
}

fn laid_out(
    content: &str,
    size: f32,
    font: iced::Font,
    bounds: Size,
    wrapping: text::Wrapping,
) -> Paragraph {
    Paragraph::with_text(text::Text {
        content,
        bounds,
        size: Pixels(size),
        line_height: text::LineHeight::default(),
        font,
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::default(),
        wrapping,
    })
}

/// `content` cut to about `max_width` at `size` with an ellipsis after its start, for text drawn
/// on a canvas.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "labels are short"
)]
pub fn cut_to_width(content: &str, size: f32, max_width: f32) -> String {
    let width = text_width(content, size);
    if width <= max_width {
        return content.to_owned();
    }
    let ellipsis = text_width("\u{2026}", size);
    let chars = content.chars().count() as f32;
    let share = (max_width - ellipsis).max(0.0) / width;
    // Letters differ in width, so a tenth less than their share keeps wide ones inside.
    let start: String = content
        .chars()
        .take((chars * share * 0.9) as usize)
        .collect();
    format!("{}\u{2026}", start.trim_end())
}

struct Ellipsized {
    content: String,
    /// What stands before and after the content and is never cut.
    around: [String; 2],
    size: f32,
    /// The renderer's own font when `None`.
    font: Option<iced::Font>,
    max_width: f32,
    /// Width of the room it leaves free.
    beside: f32,
    cut: Cut,
    lines: u16,
}

impl Default for Ellipsized {
    fn default() -> Self {
        Self {
            content: String::new(),
            around: [String::new(), String::new()],
            size: crate::theme::TEXT_BODY,
            max_width: f32::INFINITY,
            beside: 0.0,
            cut: Cut::End,
            lines: 1,
            font: None,
        }
    }
}

/// Where an [`Ellipsized`] cuts its content.
#[derive(Clone, Copy)]
enum Cut {
    End,
    Middle,
    /// Before the last that many bytes, which stay whole.
    Before(usize),
}

/// The shown paragraph and what it was shaped for, so a layout shapes again only after a change.
#[derive(Default)]
struct State {
    shaped_for: Option<(String, f32, f32, u16)>,
    paragraph: Paragraph,
    /// The content as cut.
    shown: String,
}

impl Ellipsized {
    fn whole(&self) -> String {
        let [before, after] = &self.around;
        format!("{before}{}{after}", self.content)
    }

    fn paragraph(&self, renderer: &iced::Renderer, content: &str, max_width: f32) -> Paragraph {
        let (width, wrapping) = if self.lines > 1 {
            (max_width, text::Wrapping::WordOrGlyph)
        } else {
            (f32::INFINITY, text::Wrapping::None)
        };
        Paragraph::with_text(text::Text {
            content,
            bounds: Size::new(width, f32::INFINITY),
            size: Pixels(self.size),
            line_height: text::LineHeight::default(),
            font: self.font.unwrap_or_else(|| renderer.default_font()),
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::default(),
            wrapping,
        })
    }

    fn fits(&self, paragraph: &Paragraph, max_width: f32) -> bool {
        if self.lines > 1 {
            let line = f32::from(text::LineHeight::default().to_absolute(Pixels(self.size)));
            paragraph.min_height() < line * (f32::from(self.lines) + 0.5)
        } else {
            paragraph.min_width() <= max_width
        }
    }

    /// The most of the content that fits its lines of `max_width` with an ellipsis after its start,
    /// in its middle or before the bytes it keeps.
    fn fitted(&self, renderer: &iced::Renderer, max_width: f32) -> (Paragraph, String) {
        let [before, after] = &self.around;
        let text = self.whole();
        let whole = self.paragraph(renderer, &text, max_width);
        if self.fits(&whole, max_width) {
            return (whole, text);
        }
        let ends: Vec<usize> = self.content.char_indices().map(|(at, _)| at).collect();
        let at = |char: usize| ends.get(char).copied().unwrap_or(self.content.len());
        // The characters the cut may drop, and the end it keeps whole after them.
        let (droppable, kept) = match self.cut {
            Cut::Before(kept) => {
                let split = self.content.len() - kept;
                (
                    ends.iter().take_while(|at| **at < split).count(),
                    Some(&self.content[split..]),
                )
            }
            Cut::End | Cut::Middle => (ends.len(), None),
        };
        let cut = |chars: usize| {
            let (head, tail) = match self.cut {
                Cut::Middle => (chars.div_ceil(2), chars / 2),
                Cut::End | Cut::Before(_) => (chars, 0),
            };
            let start = self.content[..at(head)].trim_end();
            let end = kept.unwrap_or_else(|| self.content[at(ends.len() - tail)..].trim_start());
            let shown = format!("{before}{start}\u{2026}{end}{after}");
            (self.paragraph(renderer, &shown, max_width), shown)
        };
        if kept.is_some() && cut(0).0.min_width() > max_width {
            let middle = Self {
                content: self.content.clone(),
                around: self.around.clone(),
                cut: Cut::Middle,
                ..*self
            };
            return middle.fitted(renderer, max_width);
        }
        let (mut fits, mut wide) = (0, droppable);
        while wide - fits > 1 {
            let middle = usize::midpoint(fits, wide);
            if self.fits(&cut(middle).0, max_width) {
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
        let shaped_for = Some((self.whole(), self.size, max_width, self.lines));
        if state.shaped_for != shaped_for {
            (state.paragraph, state.shown) = self.fitted(renderer, max_width);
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
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        // The whole text too, which names also what the ellipsis stands for. A screen reader is
        // told only that one.
        let shown = &tree.state.downcast_ref::<State>().shown;
        let whole = self.whole();
        if *shown != whole {
            let quiet = &mut crate::focus::Unreachable { told: false };
            operation.custom(None, layout.bounds(), quiet);
            operation.text(None, layout.bounds(), shown);
            let quiet = &mut crate::focus::EndOfUnreachable { told: false };
            operation.custom(None, layout.bounds(), quiet);
        }
        operation.text(None, layout.bounds(), &whole);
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
