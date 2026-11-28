//! A column of panels that give up height in proportion to their content when it runs out of room.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// Stacks `children`, shrinking those from `main` on to fit, `main` below `main_share` of the column only once the rest are at `floor`.
#[must_use]
pub const fn share_column<Message>(
    children: Vec<Element<'_, Message>>,
    main: usize,
    main_share: f32,
    floor: f32,
    spacing: f32,
) -> ShareColumn<'_, Message> {
    ShareColumn {
        children,
        main,
        main_share,
        floor,
        spacing,
        max_height: f32::INFINITY,
    }
}

/// See [`share_column`].
pub struct ShareColumn<'a, Message> {
    children: Vec<Element<'a, Message>>,
    main: usize,
    main_share: f32,
    floor: f32,
    spacing: f32,
    max_height: f32,
}

impl<Message> ShareColumn<'_, Message> {
    /// Shares at most `height` also where the column may grow taller, as inside a scrollable.
    #[must_use]
    pub const fn max_height(mut self, height: f32) -> Self {
        self.max_height = height;
        self
    }

    /// The height each child of `natural` height gets in a column `column` high.
    fn heights(&self, natural: &[f32], column: f32) -> Vec<f32> {
        let main = self.main.min(natural.len());
        let gaps =
            self.spacing * f32::from(u16::try_from(natural.len().saturating_sub(1)).unwrap_or(0));
        let room = column - gaps - natural[..main].iter().sum::<f32>();
        if natural[main..].iter().sum::<f32>() <= room || main == natural.len() {
            return natural.to_vec();
        }
        let others = &natural[main + 1..];
        let minimum: Vec<f32> = others.iter().map(|n| n.min(self.floor)).collect();
        let floors = minimum.iter().sum::<f32>();
        let main_height = natural[main]
            .min((self.main_share * column).max(room - others.iter().sum::<f32>()))
            .min((room - floors).max(natural[main].min(self.floor)));
        let mut heights = natural[..main].to_vec();
        heights.push(main_height);
        heights.extend(crate::share_row::share(
            others,
            &minimum,
            (room - main_height).max(floors),
        ));
        heights
    }
}

/// Widget states the children are measured in, kept so their text is shaped once.
struct Measure(Tree);

impl<'a, Message: 'a> From<ShareColumn<'a, Message>> for Element<'a, Message> {
    fn from(column: ShareColumn<'a, Message>) -> Self {
        Element::new(column)
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for ShareColumn<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Measure>()
    }

    fn state(&self) -> tree::State {
        let mut measure = Tree::empty();
        measure.children = self.children();
        tree::State::new(Measure(measure))
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
        tree.state
            .downcast_mut::<Measure>()
            .0
            .diff_children(&self.children);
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
        let max = limits.max();
        let unbounded = layout::Limits::new(Size::ZERO, Size::new(max.width, f32::INFINITY));
        let natural: Vec<f32> = self
            .children
            .iter_mut()
            .zip(&mut tree.state.downcast_mut::<Measure>().0.children)
            .map(|(child, measure)| {
                child
                    .as_widget_mut()
                    .layout(measure, renderer, &unbounded)
                    .size()
                    .height
            })
            .collect();
        let column = max.height.min(self.max_height);
        let heights: Vec<f32> = if column.is_finite() {
            self.heights(&natural, column)
                .into_iter()
                .zip(&natural)
                .map(|(height, natural)| {
                    if height < natural - 0.5 {
                        height
                    } else {
                        f32::INFINITY
                    }
                })
                .collect()
        } else {
            vec![f32::INFINITY; natural.len()]
        };
        let mut y = 0.0;
        let mut width: f32 = 0.0;
        let nodes: Vec<layout::Node> = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(heights)
            .map(|((child, tree), height)| {
                let limits = layout::Limits::new(Size::ZERO, Size::new(max.width, height));
                let node = child
                    .as_widget_mut()
                    .layout(tree, renderer, &limits)
                    .move_to(Point::new(0.0, y));
                y += node.size().height + self.spacing;
                width = width.max(node.size().width);
                node
            })
            .collect();
        let height = (y - self.spacing).max(0.0);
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
        for ((child, tree), layout) in self
            .children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
        {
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
        for ((child, tree), layout) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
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
        for ((child, tree), layout) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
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
        self.children
            .iter()
            .zip(&tree.children)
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
