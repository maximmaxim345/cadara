//! A column of panels that give up height in proportion to their content when it runs out of room, the last that can fold folding first.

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
        folded: Vec::new(),
        children,
        main,
        main_share,
        floor,
        spacing,
        max_height: f32::INFINITY,
        viewport: None,
    }
}

/// See [`share_column`].
pub struct ShareColumn<'a, Message> {
    /// The panels in order, then the folded forms.
    children: Vec<Element<'a, Message>>,
    /// The panel each folded form stands in for.
    folded: Vec<usize>,
    main: usize,
    main_share: f32,
    floor: f32,
    spacing: f32,
    max_height: f32,
    /// Available height before an enclosing list gives its content unbounded height.
    pub(crate) viewport: Option<std::rc::Rc<std::cell::Cell<f32>>>,
}

impl<'a, Message> ShareColumn<'a, Message> {
    /// Shares at most `height` also where the column may grow taller, as inside a scrollable.
    #[must_use]
    pub const fn max_height(mut self, height: f32) -> Self {
        self.max_height = height;
        self
    }

    /// Shows `folded` in place of the child `index` while the children don't fit at their own
    /// heights. Of several such children the last folds first.
    #[must_use]
    pub fn folding(mut self, index: usize, folded: Element<'a, Message>) -> Self {
        self.children.push(folded);
        self.folded.push(index);
        self
    }

    fn gaps(&self, count: usize) -> f32 {
        self.spacing * f32::from(u16::try_from(count.saturating_sub(1)).unwrap_or(0))
    }

    /// The child shown in each place of the column, with nothing folded.
    fn open(&self) -> Vec<usize> {
        (0..self.children.len() - self.folded.len()).collect()
    }

    /// The child shown in each place of a column `column` high, the children being `natural` high.
    fn shown(&self, natural: &[f32], column: f32) -> Vec<usize> {
        let mut shown = self.open();
        let mut folds: Vec<(usize, usize)> = self
            .folded
            .iter()
            .enumerate()
            .map(|(form, place)| (*place, shown.len() + form))
            .collect();
        folds.sort_unstable();
        while column.is_finite()
            && shown.iter().map(|child| natural[*child]).sum::<f32>() + self.gaps(shown.len())
                > column
        {
            let Some((place, form)) = folds.pop() else {
                break;
            };
            shown[place] = form;
        }
        shown
    }

    /// The height each child of `natural` height gets in a column `column` high.
    fn heights(&self, natural: &[f32], column: f32) -> Vec<f32> {
        let main = self.main.min(natural.len());
        let room = column - self.gaps(natural.len()) - natural[..main].iter().sum::<f32>();
        if natural[main..].iter().sum::<f32>() <= room || main == natural.len() {
            return natural.to_vec();
        }
        let others = &natural[main + 1..];
        let minimum: Vec<f32> = others.iter().map(|n| n.min(self.floor)).collect();
        let floors = minimum.iter().sum::<f32>();
        // An endless floor holds only the others at their own heights.
        let main_floor = if self.floor.is_finite() {
            natural[main].min(self.floor)
        } else {
            0.0
        };
        let main_height = natural[main]
            .min(
                (self.main_share * column)
                    .max(room - others.iter().sum::<f32>())
                    .max(main_floor),
            )
            .min((room - floors).max(main_floor));
        let mut heights = natural[..main].to_vec();
        heights.push(main_height);
        heights.extend(crate::share::share(
            others,
            &minimum,
            (room - main_height).max(floors),
        ));
        heights
    }
}

/// Widget states the children are measured in, and the children the last layout shows.
struct Measure {
    tree: Tree,
    shown: Vec<usize>,
}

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
        tree::State::new(Measure {
            tree: measure,
            shown: self.open(),
        })
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
        tree.state
            .downcast_mut::<Measure>()
            .tree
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
        let measure = tree.state.downcast_mut::<Measure>();
        let natural: Vec<f32> = self
            .children
            .iter_mut()
            .zip(&mut measure.tree.children)
            .map(|(child, measure)| {
                child
                    .as_widget_mut()
                    .layout(measure, renderer, &unbounded)
                    .size()
                    .height
            })
            .collect();
        let mut column = max.height.min(self.max_height);
        if let Some(viewport) = &self.viewport {
            // Keep the first child pinned only with room for a whole input and its padding.
            if viewport.get() >= natural[0] + crate::density::TOUCH_TARGET + 16.0 {
                column = column.min(viewport.get());
            }
        }
        let shown = self.shown(&natural, column);
        let natural: Vec<f32> = shown.iter().map(|child| natural[*child]).collect();
        let heights = if column.is_finite() {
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
        let mut nodes = vec![layout::Node::new(Size::ZERO); self.children.len()];
        let mut y = 0.0;
        let mut width: f32 = 0.0;
        for (&index, height) in shown.iter().zip(heights) {
            let limits = layout::Limits::new(Size::ZERO, Size::new(max.width, height));
            let node = self.children[index]
                .as_widget_mut()
                .layout(&mut tree.children[index], renderer, &limits)
                .move_to(Point::new(0.0, y));
            y += node.size().height + self.spacing;
            width = width.max(node.size().width);
            nodes[index] = node;
        }
        measure.shown = shown;
        let mut height = (y - self.spacing).max(0.0);
        // Each panel kept at its own height can pass its share by up to 0.5 px, which would show a scrollable's bar.
        #[allow(clippy::cast_precision_loss, reason = "a column holds a few panels")]
        let slack = 0.5 * natural.len() as f32;
        if height > column && height < column + slack {
            height = column;
        }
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
        let shown = &tree.state.downcast_ref::<Measure>().shown;
        for (_, ((child, tree), layout)) in self
            .children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .enumerate()
            .filter(|(index, _)| shown.contains(index))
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
        let shown = &tree.state.downcast_ref::<Measure>().shown;
        for (_, ((child, tree), layout)) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .enumerate()
            .filter(|(index, _)| shown.contains(index))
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
        let shown = &tree.state.downcast_ref::<Measure>().shown;
        for (_, ((child, tree), layout)) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .enumerate()
            .filter(|(index, _)| shown.contains(index))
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
        let shown = &tree.state.downcast_ref::<Measure>().shown;
        self.children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .enumerate()
            .filter(|(index, _)| shown.contains(index))
            .map(|(_, ((child, tree), layout))| {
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
        let shown = &tree.state.downcast_ref::<Measure>().shown;
        let overlays: Vec<_> = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .enumerate()
            .filter(|(index, _)| shown.contains(index))
            .filter_map(|(_, ((child, tree), layout))| {
                child
                    .as_widget_mut()
                    .overlay(tree, layout, renderer, viewport, translation)
            })
            .collect();
        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}
