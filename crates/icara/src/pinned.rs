//! Controls pinned to points of the window, where the one nearest the pointer takes it.

use crate::density::TOUCH_TARGET;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// Centers each control on its point, off the edge too, where it is cut.
///
/// Where controls overlap, the one whose center lies nearest takes a press, also from beside it
/// under touch density.
#[must_use]
pub fn pinned<'a, Message: 'a>(
    controls: Vec<(Point, Element<'a, Message>)>,
) -> Element<'a, Message> {
    let (points, controls) = controls.into_iter().unzip();
    Element::new(Pinned { points, controls })
}

struct Pinned<'a, Message> {
    points: Vec<Point>,
    controls: Vec<Element<'a, Message>>,
}

/// The place of the control `cursor` reaches, with its center.
fn nearest(cursor: mouse::Cursor, layout: Layout<'_>) -> Option<(usize, Point)> {
    let at = cursor.position()?;
    let touch = if crate::density::touch() {
        TOUCH_TARGET / 2.0
    } else {
        0.0
    };
    layout
        .children()
        .map(|control| control.bounds())
        .enumerate()
        .map(|(i, bounds)| (i, bounds, bounds.center().distance(at)))
        .filter(|(_, bounds, distance)| {
            *distance <= touch.max(bounds.width.min(bounds.height) / 2.0)
        })
        .min_by(|(.., a), (.., b)| a.total_cmp(b))
        .map(|(i, bounds, _)| (i, bounds.center()))
}

/// The cursor control `i` sees, on its center while it is the nearest.
const fn seen(i: usize, nearest: Option<(usize, Point)>) -> mouse::Cursor {
    match nearest {
        Some((near, center)) if near == i => mouse::Cursor::Available(center),
        _ => mouse::Cursor::Unavailable,
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Pinned<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn children(&self) -> Vec<Tree> {
        self.controls.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.controls);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let nodes = (self.controls.iter_mut().zip(&mut tree.children))
            .zip(&self.points)
            .map(|((control, tree), point)| {
                let node = control
                    .as_widget_mut()
                    .layout(tree, renderer, &limits.loose());
                let size = node.size();
                node.move_to(Point::new(
                    point.x - size.width / 2.0,
                    point.y - size.height / 2.0,
                ))
            })
            .collect();
        layout::Node::with_children(limits.max(), nodes)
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
        let near = nearest(cursor, layout);
        for (i, ((control, tree), layout)) in (self.controls.iter().zip(&tree.children))
            .zip(layout.children())
            .enumerate()
        {
            control.as_widget().draw(
                tree,
                renderer,
                theme,
                style,
                layout,
                seen(i, near),
                viewport,
            );
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.traverse(&mut |operation| {
            for ((control, tree), layout) in
                (self.controls.iter_mut().zip(&mut tree.children)).zip(layout.children())
            {
                control
                    .as_widget_mut()
                    .operate(tree, layout, renderer, operation);
            }
        });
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
        let near = nearest(cursor, layout);
        for (i, ((control, tree), layout)) in (self.controls.iter_mut().zip(&mut tree.children))
            .zip(layout.children())
            .enumerate()
        {
            control.as_widget_mut().update(
                tree,
                event,
                layout,
                seen(i, near),
                renderer,
                clipboard,
                shell,
                viewport,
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
        let near = nearest(cursor, layout);
        let Some((i, _)) = near else {
            return mouse::Interaction::default();
        };
        layout.children().nth(i).map_or_default(|layout| {
            self.controls[i].as_widget().mouse_interaction(
                &tree.children[i],
                layout,
                seen(i, near),
                viewport,
                renderer,
            )
        })
    }

    fn overlay<'b>(
        &'b mut self,
        _tree: &'b mut Tree,
        _layout: Layout<'b>,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        _translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        None
    }
}
