//! A grid of tiles that fills its width.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// `tiles` in as many columns of at least `width` as fit, widened to fill the row.
#[must_use]
pub fn tile_grid<'a, Message: 'a>(
    tiles: Vec<Element<'a, Message>>,
    width: f32,
    spacing: f32,
) -> Element<'a, Message> {
    Element::new(TileGrid {
        tiles,
        width,
        spacing,
    })
}

struct TileGrid<'a, Message> {
    tiles: Vec<Element<'a, Message>>,
    width: f32,
    spacing: f32,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for TileGrid<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        self.tiles.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.tiles);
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
        let room = limits.max().width;
        let columns = ((room + self.spacing) / (self.width + self.spacing))
            .floor()
            .max(1.0);
        let cell = (self.spacing.mul_add(1.0 - columns, room) / columns).max(0.0);
        let limits = layout::Limits::new(Size::new(cell, 0.0), Size::new(cell, f32::INFINITY));
        let (mut column, mut y, mut row_height) = (0.0, 0.0, 0.0_f32);
        let nodes = self
            .tiles
            .iter_mut()
            .zip(&mut tree.children)
            .map(|(tile, tree)| {
                if column >= columns {
                    y += row_height + self.spacing;
                    column = 0.0;
                    row_height = 0.0;
                }
                let node = tile
                    .as_widget_mut()
                    .layout(tree, renderer, &limits)
                    .move_to(Point::new(column * (cell + self.spacing), y));
                row_height = row_height.max(node.size().height);
                column += 1.0;
                node
            })
            .collect();
        layout::Node::with_children(Size::new(room, y + row_height), nodes)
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
        for ((tile, tree), layout) in self.tiles.iter().zip(&tree.children).zip(layout.children()) {
            tile.as_widget()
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
        for ((tile, tree), layout) in self
            .tiles
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            tile.as_widget_mut()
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
        for ((tile, tree), layout) in self
            .tiles
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            tile.as_widget_mut().update(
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
        self.tiles
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((tile, tree), layout)| {
                tile.as_widget()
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
            &mut self.tiles,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
