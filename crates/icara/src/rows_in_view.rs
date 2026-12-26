//! Rows of a long list, built only where they show.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};
use std::ops::Range;

/// Rows built before the first event says which ones show.
const AT_FIRST: usize = 16;
/// Rows built past each end of those that show, so scrolling a little builds none.
const BESIDE: usize = 4;

/// `count` rows as high as a [`crate::TreeRow`], from the top down, where `row` builds the one at
/// an index. A scrollable around it moves over all of them.
pub fn rows_in_view<'a, Message: 'a>(
    count: usize,
    row: impl Fn(usize) -> Element<'a, Message> + 'a,
) -> Element<'a, Message> {
    Element::new(RowsInView {
        count,
        row: Box::new(row),
        rows: Vec::new(),
        built: 0..0,
    })
}

struct RowsInView<'a, Message> {
    count: usize,
    row: Box<dyn Fn(usize) -> Element<'a, Message> + 'a>,
    /// The rows of `built`, as the last layout made them.
    rows: Vec<Element<'a, Message>>,
    built: Range<usize>,
}

struct State {
    /// The rows the next layout builds.
    wanted: Range<usize>,
    /// The rows the children of the tree belong to.
    built: Range<usize>,
}

/// What an earlier layout made for the rows of `built`.
struct Kept<T> {
    built: Range<usize>,
    items: Vec<Option<T>>,
}

impl<T> Kept<T> {
    fn new(built: Range<usize>, items: &mut Vec<T>) -> Self {
        let items = items.drain(..).map(Some).collect();
        Self { built, items }
    }

    fn take(&mut self, index: usize) -> Option<T> {
        self.items
            .get_mut(index.checked_sub(self.built.start)?)?
            .take()
    }
}

fn row_height() -> f32 {
    crate::density::height(crate::tree_row::ROW_HEIGHT)
}

#[allow(
    clippy::cast_precision_loss,
    reason = "a list is far shorter than 2^23"
)]
fn top(index: usize) -> f32 {
    index as f32 * row_height()
}

impl<'a, Message> RowsInView<'a, Message> {
    /// The rows of the list at `bounds` that `viewport` shows.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the cast ends at 0 and at the largest index"
    )]
    fn shown(&self, bounds: Rectangle, viewport: &Rectangle) -> Range<usize> {
        let first = (viewport.y - bounds.y) / row_height();
        let last = (viewport.y + viewport.height - bounds.y) / row_height();
        first.floor() as usize..(last.ceil() as usize).min(self.count)
    }

    /// The rows with their states and layouts, none where `tree` belongs to other rows.
    fn each<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
    ) -> impl Iterator<Item = ((&'b mut Element<'a, Message>, &'b mut Tree), Layout<'b>)> {
        let same = tree.state.downcast_ref::<State>().built == self.built;
        self.rows
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .take_while(move |_| same)
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for RowsInView<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            wanted: 0..AT_FIRST,
            built: 0..0,
        })
    }

    // The layout brings the states of the rows in line with those it builds.
    fn diff(&self, _tree: &mut Tree) {}

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let wanted = state.wanted.start.min(self.count)..state.wanted.end.min(self.count);
        let before = std::mem::replace(&mut state.built, wanted.clone());
        let mut trees = Kept::new(before, &mut tree.children);
        // A panel lays its content out twice, to measure and to show it.
        let mut rows = Kept::new(self.built.clone(), &mut self.rows);
        self.rows = (wanted.clone())
            .map(|index| rows.take(index).unwrap_or_else(|| (self.row)(index)))
            .collect();
        self.built = wanted.clone();
        let width = limits.max().width;
        let limits = layout::Limits::new(Size::ZERO, Size::new(width, row_height()));
        let mut nodes = Vec::with_capacity(self.rows.len());
        for (index, row) in wanted.zip(&mut self.rows) {
            let mut state = trees.take(index).unwrap_or_else(|| Tree::new(&*row));
            state.diff(&*row);
            let node = row.as_widget_mut().layout(&mut state, renderer, &limits);
            nodes.push(node.move_to(Point::new(0.0, top(index))));
            tree.children.push(state);
        }
        layout::Node::with_children(Size::new(width, top(self.count)), nodes)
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
        if tree.state.downcast_ref::<State>().built != self.built {
            return;
        }
        for ((row, tree), layout) in self.rows.iter().zip(&tree.children).zip(layout.children()) {
            if layout.bounds().intersects(viewport) {
                row.as_widget()
                    .draw(tree, renderer, theme, style, layout, cursor, viewport);
            }
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((row, tree), layout) in self.each(tree, layout) {
            row.as_widget_mut()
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
        for ((row, tree), layout) in self.each(tree, layout) {
            row.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
        let shown = self.shown(layout.bounds(), viewport);
        let state = tree.state.downcast_mut::<State>();
        if !shown.is_empty() && (shown.start < state.wanted.start || state.wanted.end < shown.end) {
            state.wanted = shown.start.saturating_sub(BESIDE)..shown.end + BESIDE;
            shell.invalidate_layout();
            shell.request_redraw();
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
        if tree.state.downcast_ref::<State>().built != self.built {
            return mouse::Interaction::None;
        }
        self.rows
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((row, tree), layout)| {
                row.as_widget()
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
        if tree.state.downcast_ref::<State>().built != self.built {
            return None;
        }
        overlay::from_children(
            &mut self.rows,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
