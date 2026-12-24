//! A tip drawn over everything beside what it explains.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{mouse, overlay, renderer};
use iced::{Element, Point, Rectangle, Size};

/// Space between the tip and its anchor.
const GAP: f32 = 4.0;

/// `tip` centered under `anchor`, or above it where the window ends below. It takes no events.
pub struct TipOverlay<'a, 'b, Message> {
    pub tip: &'b mut Element<'a, Message>,
    pub tree: &'b mut Tree,
    pub anchor: Rectangle,
}

impl<Message> overlay::Overlay<Message, iced::Theme, iced::Renderer>
    for TipOverlay<'_, '_, Message>
{
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let node = self.tip.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, bounds),
        );
        let size = node.size();
        let centered = self.anchor.center_x() - size.width / 2.0;
        let x = centered.clamp(0.0, (bounds.width - size.width).max(0.0));
        let below = self.anchor.y + self.anchor.height + GAP;
        let y = if below + size.height > bounds.height {
            (self.anchor.y - GAP - size.height).max(0.0)
        } else {
            below
        };
        node.move_to(Point::new(x, y))
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.tip
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.tip.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &Rectangle::with_size(Size::INFINITE),
        );
    }
}
