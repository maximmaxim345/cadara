//! Clickable content cards of the browser-style pages.

use crate::tap_area::{tap_area, TapArea};
use crate::theme::{
    DISABLED_INK, DISABLED_OUTLINE, HOVER_FILL, INK, OUTLINE, PANEL, RADIUS_LG, TEXT_BODY,
    TEXT_DISPLAY, TEXT_TITLE,
};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::widget::{column, container, row, text};
use iced::{Background, Border, Element, Event, Length, Point, Rectangle, Shadow, Size, Vector};

/// Room between a card's outline and its content.
const PADDING: f32 = 14.0;
/// Least room between the content of a card and its footer.
const FOOTER_GAP: f32 = 6.0;

/// A clickable card with `aside` at its top right and `footer` at its bottom right, also when
/// it is made as tall as its neighbours, and no line for an empty `body`.
///
/// A mouse opens it on press like a button, a finger on a tap, so a finger
/// drag on it scrolls the page.
pub fn card<'a, Message: Clone + 'a>(
    title: impl Into<Element<'a, Message>>,
    body: impl text::IntoFragment<'a>,
    footer: impl Into<Element<'a, Message>>,
    aside: impl Into<Element<'a, Message>>,
    on_press: Option<Message>,
) -> TapArea<'a, Message> {
    let disabled = on_press.is_none();
    let ink = if disabled { DISABLED_INK } else { INK };
    let body = body.into_fragment();
    let area = tap_area(Element::new(Footed {
        parts: [
            row![
                column![title.into()]
                    .push((!body.is_empty()).then(|| text(body).size(TEXT_BODY).color(ink)))
                    .spacing(6)
                    .width(Length::Fill),
                aside.into(),
            ]
            .spacing(10)
            .into(),
            column![footer.into()]
                .width(Length::Fill)
                .align_x(iced::Alignment::End)
                .into(),
        ],
        ink,
    }))
    .style(move |hovered| container::Style {
        background: Some(Background::Color(if hovered && !disabled {
            HOVER_FILL
        } else {
            PANEL
        })),
        border: Border {
            color: if disabled { DISABLED_OUTLINE } else { OUTLINE },
            width: 1.5,
            radius: RADIUS_LG.into(),
        },
        shadow: Shadow::default(),
        ..container::Style::default()
    });
    match on_press {
        Some(message) => area
            .on_click(message)
            .interaction(iced::mouse::Interaction::Pointer),
        None => area,
    }
}

/// The content of a card over its footer, which stays at the bottom of the height it is given.
struct Footed<'a, Message> {
    parts: [Element<'a, Message>; 2],
    ink: iced::Color,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Footed<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        self.parts.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.parts);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let room = Size::new(2.0f32.mul_add(-PADDING, width).max(0.0), f32::INFINITY);
        let free = layout::Limits::new(Size::ZERO, room);
        let [content, footer] = &mut self.parts;
        let content = content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, &free)
            .move_to(Point::new(PADDING, PADDING));
        let footer = footer
            .as_widget_mut()
            .layout(&mut tree.children[1], renderer, &free);
        let below = footer.size().height + PADDING;
        let height =
            (PADDING + content.size().height + FOOTER_GAP + below).max(limits.min().height);
        let footer = footer.move_to(Point::new(PADDING, height - below));
        layout::Node::with_children(Size::new(width, height), vec![content, footer])
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let style = renderer::Style {
            text_color: self.ink,
        };
        for ((part, tree), layout) in self.parts.iter().zip(&tree.children).zip(layout.children()) {
            part.as_widget()
                .draw(tree, renderer, theme, &style, layout, cursor, viewport);
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((part, tree), layout) in self
            .parts
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            part.as_widget_mut()
                .operate(tree, layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for ((part, tree), layout) in self
            .parts
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            part.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.parts
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((part, tree), layout)| {
                part.as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        overlay::from_children(
            &mut self.parts,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// Semibold title text of a card, in the card's text color.
pub fn card_title<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label)
        .size(TEXT_TITLE)
        .font(crate::fonts::SANS_SEMIBOLD)
}

/// Large serif heading of a page section.
pub fn display_heading<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label).font(HEADING_FONT).size(TEXT_DISPLAY).color(INK)
}

/// A [`display_heading`] on one line, cut with an ellipsis past `max_width` and then shown whole in its tip.
#[must_use]
pub fn cut_heading<'a, Message: 'a>(label: &str, max_width: f32) -> Element<'a, Message> {
    crate::cut_line(label, TEXT_DISPLAY, HEADING_FONT, max_width)
}

const HEADING_FONT: iced::Font = crate::fonts::SERIF_SEMIBOLD;
