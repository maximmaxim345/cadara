//! A row whose cells give up width in proportion to their size when it runs out of room.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// One cell of a [`share_row`].
pub struct Cell<'a, Message> {
    pub content: Element<'a, Message>,
    /// Laid out only to measure how narrow the cell may get, `None` for a cell that never narrows.
    pub minimum: Option<Element<'a, Message>>,
}

/// Lays out `cells` at their natural widths when they fit, else narrows each by its share.
///
/// A cell narrows below its minimum only once every cell is at its
/// minimum. `end` sits at the right end of the full width, bottom aligned.
#[must_use]
pub fn share_row<'a, Message: 'a>(
    cells: Vec<Cell<'a, Message>>,
    end: Option<Element<'a, Message>>,
    spacing: f32,
) -> Element<'a, Message> {
    let has_end = end.is_some();
    let (children, minimums) = cells
        .into_iter()
        .map(|cell| (cell.content, cell.minimum))
        .chain(end.map(|end| (end, None)))
        .unzip();
    Element::new(ShareRow {
        children,
        minimums,
        has_end,
        spacing,
    })
}

struct ShareRow<'a, Message> {
    children: Vec<Element<'a, Message>>,
    minimums: Vec<Option<Element<'a, Message>>>,
    has_end: bool,
    spacing: f32,
}

/// The trees the cells are measured in, kept so their text stays shaped between layouts.
#[derive(Default)]
struct Scratch {
    natural: Vec<Option<Tree>>,
    minimum: Vec<Option<Tree>>,
}

/// The scratch tree of `element`, updated to it.
pub(crate) fn scratch_tree<'t, Message>(
    scratch: &'t mut Option<Tree>,
    element: &Element<'_, Message>,
) -> &'t mut Tree {
    match scratch {
        Some(tree) => {
            tree.diff(element);
            tree
        }
        None => scratch.insert(Tree::new(element)),
    }
}

fn measure<Message>(
    scratch: &mut Option<Tree>,
    element: &mut Element<'_, Message>,
    renderer: &iced::Renderer,
    limits: &layout::Limits,
) -> f32 {
    let tree = scratch_tree(scratch, element);
    element
        .as_widget_mut()
        .layout(tree, renderer, limits)
        .size()
        .width
}

/// The widths of cells with `natural` and `minimum` widths sharing `room`.
pub(crate) fn share(natural: &[f32], minimum: &[f32], room: f32) -> Vec<f32> {
    let mut widths = natural.to_vec();
    let mut missing = natural.iter().sum::<f32>() - room;
    let mut flexible: Vec<usize> = (0..natural.len())
        .filter(|&i| minimum[i] < natural[i])
        .collect();
    while missing > 0.5 && !flexible.is_empty() {
        let total: f32 = flexible.iter().map(|&i| widths[i]).sum();
        let mut clamped = false;
        flexible.retain(|&i| {
            let width = widths[i] - missing * widths[i] / total;
            if width < minimum[i] {
                clamped = true;
                false
            } else {
                true
            }
        });
        if clamped {
            for i in 0..widths.len() {
                if !flexible.contains(&i) && widths[i] > minimum[i] {
                    missing -= widths[i] - minimum[i];
                    widths[i] = minimum[i];
                }
            }
        } else {
            for &i in &flexible {
                widths[i] -= missing * widths[i] / total;
            }
            missing = 0.0;
        }
    }
    let shrinkable: f32 = (0..widths.len())
        .filter(|&i| minimum[i] < natural[i])
        .map(|i| widths[i])
        .sum();
    if missing > 0.5 && shrinkable > 0.0 {
        let keep = (1.0 - missing / shrinkable).max(0.0);
        for i in (0..widths.len()).filter(|&i| minimum[i] < natural[i]) {
            widths[i] *= keep;
        }
    }
    widths
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for ShareRow<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Scratch>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Scratch::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(
            if self.has_end {
                Length::Fill
            } else {
                Length::Shrink
            },
            Length::Shrink,
        )
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let max = limits.max();
        let unbounded = layout::Limits::new(Size::ZERO, Size::new(f32::INFINITY, max.height));
        let cells = self.children.len() - usize::from(self.has_end);
        // Measures in scratch trees, since text shaped against unbounded width keeps its offsets.
        let scratch = tree.state.downcast_mut::<Scratch>();
        scratch.natural.resize_with(cells, || None);
        scratch.minimum.resize_with(cells, || None);
        let mut end = self.has_end.then(|| {
            let last = self.children.len() - 1;
            self.children[last].as_widget_mut().layout(
                &mut tree.children[last],
                renderer,
                &unbounded,
            )
        });
        let natural: Vec<f32> = self.children[..cells]
            .iter_mut()
            .zip(&mut scratch.natural)
            .map(|(child, scratch)| measure(scratch, child, renderer, &unbounded))
            .collect();
        let minimum: Vec<f32> = self.minimums[..cells]
            .iter_mut()
            .zip(&mut scratch.minimum)
            .zip(&natural)
            .map(|((minimum, scratch), natural)| {
                minimum
                    .as_mut()
                    .map_or(*natural, |minimum| {
                        measure(scratch, minimum, renderer, &unbounded)
                    })
                    .min(*natural)
            })
            .collect();
        let end_width = end
            .as_ref()
            .map_or(0.0, |end| end.size().width + self.spacing);
        let gaps =
            self.spacing * f32::from(u16::try_from(cells.saturating_sub(1)).unwrap_or(u16::MAX));
        let widths = share(&natural, &minimum, max.width - end_width - gaps);
        let mut x = 0.0;
        let mut nodes: Vec<layout::Node> = self.children[..cells]
            .iter_mut()
            .zip(&mut tree.children)
            .zip(widths)
            .map(|((child, tree), width)| {
                let limits = layout::Limits::new(Size::ZERO, Size::new(width, max.height));
                let node = child
                    .as_widget_mut()
                    .layout(tree, renderer, &limits)
                    .move_to(Point::new(x, 0.0));
                x += node.size().width + self.spacing;
                node
            })
            .collect();
        let height = nodes
            .iter()
            .chain(&end)
            .map(|node| node.size().height)
            .fold(0.0, f32::max);
        let width = if self.has_end {
            max.width
        } else {
            (x - self.spacing).max(0.0)
        };
        if let Some(end) = end.take() {
            let size = end.size();
            nodes.push(end.move_to(Point::new(width - size.width, height - size.height)));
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
