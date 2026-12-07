//! A row of cards that all take the height of the tallest.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

const SPACING: f32 = 18.0;

/// A row of up to `columns` cards of one width and the height of the tallest,
/// leaving the place of missing cards empty so grids keep their column widths.
#[must_use]
pub fn card_row<'a, Message: 'a>(
    cards: Vec<Element<'a, Message>>,
    columns: usize,
) -> Element<'a, Message> {
    Element::new(CardRow {
        cards,
        columns: columns.max(1),
    })
}

struct CardRow<'a, Message> {
    cards: Vec<Element<'a, Message>>,
    columns: usize,
}

/// The trees the cards are measured in, so their real trees are laid out once per layout.
#[derive(Default)]
struct Scratch(Vec<Option<Tree>>);

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for CardRow<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Scratch>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Scratch::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.cards.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.cards);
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
        let columns = f32::from(u16::try_from(self.columns).unwrap_or(u16::MAX));
        let cell = (SPACING.mul_add(1.0 - columns, width) / columns).max(0.0);
        let free = layout::Limits::new(Size::ZERO, Size::new(cell, f32::INFINITY));
        let scratch = &mut tree.state.downcast_mut::<Scratch>().0;
        scratch.resize_with(self.cards.len(), || None);
        let height = self
            .cards
            .iter_mut()
            .zip(scratch)
            .map(|(card, scratch)| {
                let tree = crate::share_row::scratch_tree(scratch, card);
                card.as_widget_mut()
                    .layout(tree, renderer, &free)
                    .size()
                    .height
            })
            .fold(0.0, f32::max);
        let even = layout::Limits::new(Size::new(cell, height), Size::new(cell, height));
        let nodes = self
            .cards
            .iter_mut()
            .zip(&mut tree.children)
            .enumerate()
            .map(|(i, (card, tree))| {
                let x = f32::from(u16::try_from(i).unwrap_or(u16::MAX)) * (cell + SPACING);
                card.as_widget_mut()
                    .layout(tree, renderer, &even)
                    .move_to(Point::new(x, 0.0))
            })
            .collect();
        layout::Node::with_children(Size::new(width, height), nodes)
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
        for ((card, tree), layout) in self.cards.iter().zip(&tree.children).zip(layout.children()) {
            card.as_widget()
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
        for ((card, tree), layout) in self
            .cards
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            card.as_widget_mut()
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
        for ((card, tree), layout) in self
            .cards
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            card.as_widget_mut().update(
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
        self.cards
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((card, tree), layout)| {
                card.as_widget()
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
            &mut self.cards,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
