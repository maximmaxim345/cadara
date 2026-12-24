//! The two halves of a dialog's foot, the right one first for the keyboard.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// `right` and `left` beside each other with `line` between them, `height` high.
///
/// The keyboard reaches controls in the order they are nested in, so `right` comes before `left`. Not
/// a stack, as iced 0.14 can lose a label drawn alone in an upper layer, by merging that layer into an
/// empty one with other bounds (`Stack::merge` in `iced_graphics`). A stack does once iced fixed that.
pub fn action_row<'a, Message: 'a>(
    left: impl Into<Element<'a, Message>>,
    line: impl Into<Element<'a, Message>>,
    right: impl Into<Element<'a, Message>>,
    height: f32,
) -> Element<'a, Message> {
    Element::new(ActionRow {
        children: [right.into(), line.into(), left.into()],
        height,
    })
}

struct ActionRow<'a, Message> {
    /// From right to left.
    children: [Element<'a, Message>; 3],
    height: f32,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for ActionRow<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = Size::new(limits.max().width, self.height);
        let half = ((size.width - 1.0) / 2.0).max(0.0);
        let places = [(half + 1.0, half), (half, 1.0), (0.0, half)];
        let nodes = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(places)
            .map(|((child, tree), (x, width))| {
                let limits = layout::Limits::new(Size::ZERO, Size::new(width, self.height));
                let node = child.as_widget_mut().layout(tree, renderer, &limits);
                node.move_to(Point::new(x, 0.0))
            })
            .collect();
        layout::Node::with_children(size, nodes)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let children = self.children.iter().zip(&tree.children);
        for ((child, tree), layout) in children.zip(layout.children()) {
            child
                .as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let children = self.children.iter_mut().zip(&mut tree.children);
        for ((child, tree), layout) in children.zip(layout.children()) {
            child
                .as_widget_mut()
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
        let children = self.children.iter_mut().zip(&mut tree.children);
        for ((child, tree), layout) in children.zip(layout.children()) {
            child.as_widget_mut().update(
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
        let children = self.children.iter().zip(&tree.children);
        children
            .zip(layout.children())
            .map(|((child, tree), layout)| {
                child
                    .as_widget()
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
            &mut self.children,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
