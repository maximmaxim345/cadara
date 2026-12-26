//! A tip drawn over everything beside what it explains.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{mouse, overlay, renderer};
use iced::{Element, Point, Rectangle, Size};

/// Space between the tip and its anchor.
const GAP: f32 = 4.0;

/// Where a tip opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Centered under its anchor, or above it where the window ends below.
    Below,
    /// Right of its anchor, or left of it, or like [`Self::Below`] where neither side has room.
    Beside,
}

/// Space between a tip beside its anchor and the anchor, past the frame of a menu around it.
const SIDE_GAP: f32 = 9.0;

/// `tip` at `place` of `anchor`. It takes no events.
pub struct TipOverlay<'a, 'b, Message> {
    pub place: Place,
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
        if self.place == Place::Beside {
            let right = self.anchor.x + self.anchor.width + SIDE_GAP;
            let left = self.anchor.x - SIDE_GAP - size.width;
            let x = if right + size.width <= bounds.width {
                Some(right)
            } else {
                (left >= 0.0).then_some(left)
            };
            if let Some(x) = x {
                let lowest = (bounds.height - size.height).max(0.0);
                return node.move_to(Point::new(x, self.anchor.y.clamp(0.0, lowest)));
            }
        }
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
