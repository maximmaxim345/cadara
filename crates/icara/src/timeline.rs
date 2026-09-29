//! The design timeline: a vertical history rail beside a list of rows.

use crate::theme::OUTLINE;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::widget::canvas::{Frame, Path, Stroke};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// How the rail treats one row of the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailMark {
    /// A built step: the rail passes it with a tick toward its icon.
    Active,
    /// A step past the cursor: no rail, no tick.
    RolledBack,
    /// The cursor line: the rail bends into an arrow and ends here.
    Cursor,
    /// A step open in its dialog: the rail ends in a corner into its tick.
    Draft,
}

/// Horizontal position of the rail inside the widget.
const RAIL_X: f32 = 8.0;
/// Left gutter the rail occupies before the rows.
pub const GUTTER: f32 = 16.0;
/// Diameter of the origin dot at the rail start.
const DOT: f32 = 8.0;
/// Gap between the origin dot and the first row.
const DOT_GAP: f32 = 4.0;
const TICK: f32 = 6.0;
const ARROW: f32 = 10.0;
const RAIL_WIDTH: f32 = 1.5;

/// A history rail drawn as one piece beside `rows`: origin dot, a
/// continuous line, a tick per active row, and a bend into the cursor.
///
/// Pressing the [`RailMark::Cursor`] row and dragging reports the gap the
/// cursor is over, counted in rows above it that are not the cursor.
#[must_use]
pub fn timeline<'a, Message: Clone + 'a>(
    rows: Vec<(Element<'a, Message>, RailMark)>,
) -> Timeline<'a, Message> {
    let (children, marks) = rows.into_iter().unzip();
    Timeline {
        children,
        marks,
        on_cursor_drag: None,
        on_press_outside: None,
    }
}

pub struct Timeline<'a, Message> {
    children: Vec<Element<'a, Message>>,
    marks: Vec<RailMark>,
    on_cursor_drag: Option<Box<dyn Fn(usize) -> Message + 'a>>,
    on_press_outside: Option<Message>,
}

impl<'a, Message> Timeline<'a, Message> {
    /// Makes the cursor row draggable, reporting each new gap it snaps to.
    #[must_use]
    pub fn on_cursor_drag(mut self, on_drag: impl Fn(usize) -> Message + 'a) -> Self {
        self.on_cursor_drag = Some(Box::new(on_drag));
        self
    }

    /// Sends `message` on a press anywhere outside the timeline.
    #[must_use]
    pub fn on_press_outside(mut self, message: Message) -> Self {
        self.on_press_outside = Some(message);
        self
    }

    fn cursor_row(&self) -> Option<usize> {
        self.marks.iter().position(|m| *m == RailMark::Cursor)
    }

    /// Gap under `y`: rows other than the cursor whose center lies above it.
    fn gap_at(&self, layout: Layout<'_>, y: f32) -> usize {
        layout
            .children()
            .zip(&self.marks)
            .filter(|(row, mark)| **mark != RailMark::Cursor && row.bounds().center_y() < y)
            .count()
    }
}

#[derive(Debug, Default)]
struct State {
    /// Gap last reported while the cursor is dragged, `None` when idle.
    dragging: Option<usize>,
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for Timeline<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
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
        let row_limits = layout::Limits::new(Size::ZERO, Size::new(width - GUTTER, f32::INFINITY));
        let mut y = DOT + DOT_GAP;
        let mut nodes = Vec::with_capacity(self.children.len());
        for (child, state) in self.children.iter_mut().zip(&mut tree.children) {
            let node = child
                .as_widget_mut()
                .layout(state, renderer, &row_limits)
                .move_to(Point::new(GUTTER, y));
            y += node.size().height;
            nodes.push(node);
        }
        layout::Node::with_children(Size::new(width, y), nodes)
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
        use iced::advanced::graphics::geometry::Renderer as _;
        use iced::advanced::Renderer as _;

        for ((child, state), row) in self
            .children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
        {
            child
                .as_widget()
                .draw(state, renderer, theme, style, row, cursor, viewport);
        }
        let bounds = layout.bounds();
        let mut frame = Frame::new(renderer, bounds.size());
        let stroke = || Stroke::default().with_width(RAIL_WIDTH).with_color(OUTLINE);
        let dot_center = Point::new(RAIL_X, DOT / 2.0);
        frame.fill(&Path::circle(dot_center, DOT / 2.0), OUTLINE);
        let mut rail_end = dot_center.y;
        for (row, mark) in layout.children().zip(&self.marks) {
            let y = row.bounds().center_y() - bounds.y;
            match mark {
                RailMark::Active => {
                    frame.stroke(
                        &Path::line(Point::new(RAIL_X, y), Point::new(RAIL_X + TICK, y)),
                        stroke(),
                    );
                    rail_end = rail_end.max(y);
                }
                RailMark::Draft => {
                    frame.stroke(
                        &Path::line(Point::new(RAIL_X, y), Point::new(RAIL_X + TICK, y)),
                        stroke(),
                    );
                    rail_end = y;
                }
                RailMark::Cursor => {
                    let tip = Point::new(RAIL_X + ARROW, y);
                    frame.stroke(&Path::line(Point::new(RAIL_X, y), tip), stroke());
                    frame.stroke(
                        &Path::new(|p| {
                            p.move_to(Point::new(tip.x - 4.0, y - 4.0));
                            p.line_to(tip);
                            p.line_to(Point::new(tip.x - 4.0, y + 4.0));
                        }),
                        stroke(),
                    );
                    rail_end = y;
                }
                RailMark::RolledBack => {}
            }
            if matches!(mark, RailMark::Cursor | RailMark::Draft) {
                break;
            }
        }
        frame.stroke(
            &Path::line(dot_center, Point::new(RAIL_X, rail_end)),
            stroke(),
        );
        renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
            renderer.draw_geometry(frame.into_geometry());
        });
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((child, state), row) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child
                .as_widget_mut()
                .operate(state, row, renderer, operation);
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
        if let (Some(message), Event::Mouse(mouse::Event::ButtonPressed(_))) =
            (&self.on_press_outside, event)
        {
            if !cursor.is_over(layout.bounds()) {
                shell.publish(message.clone());
            }
        }
        let dragging = tree.state.downcast_ref::<State>().dragging;
        if dragging.is_some()
            && matches!(
                event,
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            )
        {
            tree.state.downcast_mut::<State>().dragging = None;
            return;
        }
        if dragging.is_none() {
            for ((child, state), row) in self
                .children
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
            {
                child.as_widget_mut().update(
                    state, event, row, cursor, renderer, clipboard, shell, viewport,
                );
            }
            if shell.is_event_captured() {
                return;
            }
        }
        let Some(on_drag) = &self.on_cursor_drag else {
            return;
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let over_cursor = self
                    .cursor_row()
                    .and_then(|i| layout.children().nth(i))
                    .is_some_and(|row| cursor.is_over(row.bounds()));
                if over_cursor {
                    let gap = self.cursor_row().unwrap_or_default();
                    tree.state.downcast_mut::<State>().dragging = Some(gap);
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if dragging.is_some() => {
                let Some(position) = cursor.land().position() else {
                    return;
                };
                let gap = self.gap_at(layout, position.y);
                if dragging != Some(gap) {
                    tree.state.downcast_mut::<State>().dragging = Some(gap);
                    shell.publish(on_drag(gap));
                }
            }
            _ => {}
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
        if tree.state.downcast_ref::<State>().dragging.is_some() {
            return mouse::Interaction::Grabbing;
        }
        let over_cursor = self.on_cursor_drag.is_some()
            && self
                .cursor_row()
                .and_then(|i| layout.children().nth(i))
                .is_some_and(|row| cursor.is_over(row.bounds()));
        if over_cursor {
            return mouse::Interaction::Grab;
        }
        self.children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, state), row)| {
                child
                    .as_widget()
                    .mouse_interaction(state, row, cursor, viewport, renderer)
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

impl<'a, Message: Clone + 'a> From<Timeline<'a, Message>> for Element<'a, Message> {
    fn from(timeline: Timeline<'a, Message>) -> Self {
        Self::new(timeline)
    }
}
