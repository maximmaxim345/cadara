//! The design timeline: a vertical history rail beside a list of rows.

use crate::pointer::{Kind, Phase, Pointer, Press};
use crate::theme::{ACCENT, DANGER, OUTLINE, PANEL};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::{Outcome, Scrollable};
use iced::advanced::widget::{tree, Id, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::time::Instant;
use iced::widget::canvas::{Frame, Path, Stroke};
use iced::{window, Element, Event, Length, Point, Rectangle, Size, Vector};
use std::hash::{DefaultHasher, Hash, Hasher};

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
/// Vertical travel that turns a press on a row into a reorder drag.
const DRAG_START: f32 = 4.0;
/// Pixels inside the visible edge where a drag scrolls the list.
const EDGE_ZONE: f32 = 28.0;
/// Pixels a drag scrolls per frame at the edge or past it.
const EDGE_SPEED: f32 = 12.0;

/// A history rail drawn as one piece beside `rows`: origin dot, a
/// continuous line, a tick per active row, and a bend into the cursor.
///
/// Pressing the [`RailMark::Cursor`] row or its arrow and dragging reports the gap the
/// cursor is over, counted in rows above it that are not the cursor. Rows
/// and gaps of a reorder drag are counted the same way. A finger moves the
/// cursor or a row after a long press, a plain finger drag scrolls.
#[must_use]
pub fn timeline<'a, Message: Clone + 'a>(
    rows: Vec<(Element<'a, Message>, RailMark)>,
) -> Timeline<'a, Message> {
    let (children, marks) = rows.into_iter().unzip();
    Timeline {
        children,
        marks,
        on_cursor_drag: None,
        on_cursor_drop: None,
        on_press_outside: None,
        on_reorder: None,
        on_pick_up: None,
        on_edge_scroll: None,
        names: 0,
    }
}

/// Where a dragged row would drop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    /// Rows above the gap other than the cursor.
    pub rows_above: usize,
    /// The drag is still over the row above the gap, not past it.
    pub over_above: bool,
}

/// How the insertion line of a drop draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropLine {
    /// Red when not.
    pub allowed: bool,
    /// How far right of the rows' left edge it starts, at the row above the gap when indented.
    pub indent: f32,
}

type Reorder<'a, Message> = (
    Box<dyn Fn(usize, Gap) -> DropLine + 'a>,
    Box<dyn Fn(usize, Gap) -> Message + 'a>,
);

pub struct Timeline<'a, Message> {
    children: Vec<Element<'a, Message>>,
    marks: Vec<RailMark>,
    on_cursor_drag: Option<Box<dyn Fn(usize) -> Message + 'a>>,
    on_cursor_drop: Option<Message>,
    on_press_outside: Option<Box<dyn Fn(Point) -> Message + 'a>>,
    on_reorder: Option<Reorder<'a, Message>>,
    on_pick_up: Option<Message>,
    on_edge_scroll: Option<Box<dyn Fn(f32) -> Message + 'a>>,
    /// A hash of what [`Timeline::rows_named`] got.
    names: u64,
}

impl<'a, Message> Timeline<'a, Message> {
    /// Makes the cursor row draggable, reporting each new gap it snaps to.
    #[must_use]
    pub fn on_cursor_drag(mut self, on_drag: impl Fn(usize) -> Message + 'a) -> Self {
        self.on_cursor_drag = Some(Box::new(on_drag));
        self
    }

    /// Sends `message` when a drag of the cursor row lets go.
    #[must_use]
    pub fn on_cursor_drop(mut self, message: Message) -> Self {
        self.on_cursor_drop = Some(message);
        self
    }

    /// Sends `on_press(at)` on a press anywhere outside the timeline, `at` in window coordinates.
    #[must_use]
    pub fn on_press_outside(mut self, on_press: impl Fn(Point) -> Message + 'a) -> Self {
        self.on_press_outside = Some(Box::new(on_press));
        self
    }

    /// Makes rows draggable. A drop of row `from` into gap `to` sends
    /// `on_drop(from, to)`, and `line(from, to)` is its insertion line.
    #[must_use]
    pub fn on_reorder(
        mut self,
        line: impl Fn(usize, Gap) -> DropLine + 'a,
        on_drop: impl Fn(usize, Gap) -> Message + 'a,
    ) -> Self {
        self.on_reorder = Some((Box::new(line), Box::new(on_drop)));
        self
    }

    /// Sends `message` when a finger's long press picks a row up to move it,
    /// so the menu the long press opened can close.
    #[must_use]
    pub fn on_pick_up(mut self, message: Message) -> Self {
        self.on_pick_up = Some(message);
        self
    }

    /// Sends `on_scroll(dy)` once a frame while a mouse drag of the cursor or
    /// a row holds near the top or bottom of the visible part and more of the
    /// timeline lies beyond it, `dy` in pixels down.
    #[must_use]
    pub fn on_edge_scroll(mut self, on_scroll: impl Fn(f32) -> Message + 'a) -> Self {
        self.on_edge_scroll = Some(Box::new(on_scroll));
        self
    }

    /// Names the rows by `names`, so a drag ends when they change places under it.
    #[must_use]
    pub fn rows_named(mut self, names: &impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        names.hash(&mut hasher);
        self.names = hasher.finish();
        self
    }

    /// Scrolls while a mouse drag holds near an edge of `viewport`, and
    /// follows the cursor's gap as the rows move under it.
    fn edge_scroll(
        &self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let (Some(on_scroll), Some(position)) = (&self.on_edge_scroll, cursor.land().position())
        else {
            return;
        };
        let state = tree.state.downcast_mut::<State>();
        if state.dragging.is_none() && state.moving.is_none() {
            return;
        }
        let top = viewport.y + EDGE_ZONE - position.y;
        let bottom = position.y - (viewport.y + viewport.height - EDGE_ZONE);
        let dy = if top > 0.0 {
            -EDGE_SPEED * (top / EDGE_ZONE).min(1.0)
        } else if bottom > 0.0 {
            EDGE_SPEED * (bottom / EDGE_ZONE).min(1.0)
        } else {
            return;
        };
        let bounds = layout.bounds();
        let beyond = if dy < 0.0 {
            viewport.y - bounds.y
        } else {
            bounds.y + bounds.height - (viewport.y + viewport.height)
        };
        if let Event::Window(iced::window::Event::RedrawRequested(_)) = event {
            let gap = self.gap_at(layout, position.y);
            if state.dragging.is_some_and(|dragging| dragging != gap) {
                state.dragging = Some(gap);
                if let Some(on_drag) = &self.on_cursor_drag {
                    shell.publish(on_drag(gap));
                }
            }
        }
        // Less than half a pixel is rounding of a list at its end.
        if beyond < 0.5 {
            return;
        }
        // iced repeats a frame up to three times while it brings messages.
        if let Some(frame) = frame_of(event).filter(|frame| state.scrolled != Some(*frame)) {
            state.scrolled = Some(frame);
            shell.publish(on_scroll(dy));
        }
        shell.request_redraw();
    }

    /// The row under `y` other than the cursor, counted like gaps.
    fn row_at(&self, layout: Layout<'_>, cursor: mouse::Cursor) -> Option<usize> {
        let mut index = 0;
        for (row, mark) in layout.children().zip(&self.marks) {
            if *mark == RailMark::Cursor {
                continue;
            }
            if cursor.is_over(row.bounds()) {
                return Some(index);
            }
            index += 1;
        }
        None
    }

    /// The gap `moving` would drop into, with the list scrolled by `translation`.
    fn drop_gap(&self, layout: Layout<'_>, moving: Moving, translation: Vector) -> Gap {
        self.drop_at(layout, moving.y - translation.y)
    }

    /// The row `from` held by its middle at the height `y` in the window.
    fn held_by_middle(&self, layout: Layout<'_>, from: usize, y: f32) -> Moving {
        let row = self.row_bounds(layout, from);
        let grab = row.map_or(0.0, |row| row.height / 2.0);
        Moving { from, y, grab }
    }

    /// Bounds of the row `index`, counted like gaps.
    fn row_bounds(&self, layout: Layout<'_>, index: usize) -> Option<Rectangle> {
        self.row_child(index)
            .and_then(|child| layout.children().nth(child))
            .map(|row| row.bounds())
    }

    /// Index among the children of the row `index`, counted like gaps.
    fn row_child(&self, index: usize) -> Option<usize> {
        self.marks
            .iter()
            .enumerate()
            .filter(|(_, mark)| **mark != RailMark::Cursor)
            .nth(index)
            .map(|(child, _)| child)
    }

    /// The bounds of the rows other than the cursor.
    fn step_bounds(&self, layout: Layout<'_>) -> Vec<Rectangle> {
        layout
            .children()
            .zip(&self.marks)
            .filter(|(_, mark)| **mark != RailMark::Cursor)
            .map(|(row, _)| row.bounds())
            .collect()
    }

    /// Height of the insertion line of the gap below `gap` rows, against the row above it when `above`.
    fn gap_y(&self, layout: Layout<'_>, gap: usize, above: bool) -> f32 {
        let rows = self.step_bounds(layout);
        match (gap.checked_sub(1).and_then(|i| rows.get(i)), rows.get(gap)) {
            (_, Some(below)) if !above => below.y,
            (Some(above), _) => above.y + above.height,
            (None, Some(below)) => below.y,
            (None, None) => layout.bounds().y,
        }
    }

    /// Tracks a reorder drag. Returns whether the event belongs to it.
    fn reorder(
        &self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, Message>,
        on_control: bool,
    ) -> bool {
        use iced::keyboard::{key::Named, Key};

        let Some((_, on_drop)) = &self.on_reorder else {
            return false;
        };
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.pressed = self
                    .row_at(layout, cursor)
                    .filter(|_| !on_control)
                    .zip(cursor.position());
                false
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let Some(position) = cursor.land().position() else {
                    return false;
                };
                let (from, grab) = match (state.moving, state.pressed) {
                    (Some(moving), _) => (moving.from, moving.grab),
                    (None, Some((row, start))) if (position.y - start.y).abs() > DRAG_START => {
                        state.pressed = None;
                        let top = self.row_bounds(layout, row).map_or(start.y, |r| r.y);
                        (row, start.y - top)
                    }
                    _ => return false,
                };
                state.moving = Some(Moving {
                    from,
                    y: position.y + state.translation.y,
                    grab,
                });
                shell.request_redraw();
                true
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.pressed = None;
                let Some(moving) = state.moving.take() else {
                    return false;
                };
                let gap = self.drop_gap(layout, moving, state.translation);
                shell.publish(on_drop(moving.from, gap));
                shell.capture_event();
                true
            }
            Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }) if state.moving.is_some() => {
                state.moving = None;
                if let Some(drag) = &mut state.touch {
                    drag.target = TouchTarget::PutBack;
                }
                shell.capture_event();
                shell.request_redraw();
                true
            }
            _ => false,
        }
    }

    /// What a finger pressed at `cursor` would move after a long press.
    fn touch_target(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        on_control: bool,
    ) -> Option<TouchTarget> {
        let over_cursor = self.on_cursor_drag.is_some() && self.over_cursor_row(layout, cursor);
        if over_cursor {
            Some(TouchTarget::Cursor)
        } else {
            self.row_at(layout, cursor)
                .filter(|_| self.on_reorder.is_some() && !on_control)
                .map(TouchTarget::Row)
        }
    }

    /// Tracks a finger moving the cursor or a row, which starts with a long
    /// press so a plain finger drag scrolls the list. Returns whether the
    /// event belongs to it.
    fn touch_drag(
        &self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, Message>,
        on_control: bool,
    ) -> bool
    where
        Message: Clone,
    {
        use iced::{touch, window};

        let state = tree.state.downcast_mut::<State>();
        let belongs = match *event {
            Event::Touch(touch::Event::FingerPressed { id, position }) => {
                let target = self.touch_target(layout, cursor, on_control);
                state.touch = target.map(|target| TouchDrag {
                    press: Press {
                        finger: id,
                        start: position,
                        at: iced::time::Instant::now(),
                        held: false,
                    },
                    target,
                    moving: false,
                });
                false
            }
            Event::Touch(touch::Event::FingerMoved { id, position }) => {
                let Some(drag) = state.touch.as_mut().filter(|d| d.press.finger == id) else {
                    return false;
                };
                if !drag.press.held {
                    if !drag.press.in_place(position) {
                        state.touch = None;
                    }
                    return false;
                }
                if !drag.moving && drag.press.in_place(position) {
                    shell.capture_event();
                    return true;
                }
                if !drag.moving {
                    drag.moving = true;
                    if let (TouchTarget::Row(_), Some(message)) = (drag.target, &self.on_pick_up) {
                        shell.publish(message.clone());
                    }
                }
                let target = drag.target;
                if let Some(position) = cursor.land().position() {
                    match target {
                        TouchTarget::Cursor => {
                            let gap = self.gap_at(layout, position.y);
                            if state.dragging != Some(gap) {
                                state.dragging = Some(gap);
                                if let Some(on_drag) = &self.on_cursor_drag {
                                    shell.publish(on_drag(gap));
                                }
                            }
                        }
                        TouchTarget::Row(from) => {
                            let y = position.y + state.translation.y;
                            state.moving = Some(self.held_by_middle(layout, from, y));
                        }
                        TouchTarget::PutBack => {}
                    }
                }
                shell.request_redraw();
                shell.capture_event();
                true
            }
            Event::Touch(
                touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
            ) => {
                let Some(drag) = state.touch.take_if(|d| d.press.finger == id) else {
                    return false;
                };
                let lifted = matches!(event, Event::Touch(touch::Event::FingerLifted { .. }));
                state.dragging = None;
                if let (TouchTarget::Cursor, true, Some(message)) =
                    (drag.target, drag.moving, &self.on_cursor_drop)
                {
                    shell.publish(message.clone());
                }
                let moved = state.moving.take();
                if let (true, Some(moved), Some((_, on_drop))) = (lifted, moved, &self.on_reorder) {
                    let gap = self.drop_gap(layout, moved, state.translation);
                    shell.publish(on_drop(moved.from, gap));
                }
                if drag.moving {
                    shell.capture_event();
                    shell.request_redraw();
                }
                drag.moving
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                if let Some(drag) = state
                    .touch
                    .as_mut()
                    .filter(|d| !d.press.held && now >= d.press.long_press_at())
                {
                    drag.press.held = true;
                }
                false
            }
            _ => false,
        };
        if let Some(drag) = state.touch.filter(|d| !d.press.held) {
            shell.request_redraw_at(drag.press.long_press_at());
        }
        belongs
    }

    /// Whether the cursor is over a control inside a row, such as an eye or a text field.
    fn over_control(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
    ) -> bool {
        self.children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .filter(|(_, row)| cursor.is_over(row.bounds()))
            .any(|((child, state), row)| {
                child
                    .as_widget()
                    .mouse_interaction(state, row, cursor, viewport, renderer)
                    != mouse::Interaction::None
            })
    }

    /// Whether `cursor` is on the cursor row, its arrow on the rail included.
    fn over_cursor_row(&self, layout: Layout<'_>, cursor: mouse::Cursor) -> bool {
        let left = layout.bounds().x;
        self.cursor_row()
            .and_then(|i| layout.children().nth(i))
            .is_some_and(|row| {
                let row = row.bounds();
                cursor.is_over(Rectangle {
                    x: left,
                    width: row.x + row.width - left,
                    ..row
                })
            })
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

    /// The gap under `y` and whether `y` is still over the row above it.
    fn drop_at(&self, layout: Layout<'_>, y: f32) -> Gap {
        let rows_above = self.gap_at(layout, y);
        let above = rows_above
            .checked_sub(1)
            .and_then(|i| self.step_bounds(layout).get(i).copied());
        Gap {
            rows_above,
            over_above: above.is_some_and(|row| y < row.y + row.height),
        }
    }
}

#[derive(Debug, Default)]
struct State {
    /// Gap last reported while the cursor is dragged, `None` when idle.
    dragging: Option<usize>,
    /// Row pressed and where, until it moves far enough to drag.
    pressed: Option<(usize, Point)>,
    /// Row being moved.
    moving: Option<Moving>,
    /// The state the moved row draws with at the pointer, apart from its own so both keep
    /// their text and icons.
    ghost: Option<Tree>,
    /// Row count and names of the last view, whose change cancels every drag.
    rows: (usize, u64),
    /// A finger press that a long press turns into a cursor or row drag.
    touch: Option<TouchDrag>,
    /// A press inside has not let go, so it may drag a row or scroll the list.
    held: bool,
    /// The scroll translation from layout to window coordinates, which only `overlay` receives.
    translation: Vector,
    /// The frame that last scrolled a drag at the edge.
    scrolled: Option<Instant>,
}

/// The time of the frame `event` draws, `None` for any other event.
const fn frame_of(event: &Event) -> Option<Instant> {
    match event {
        Event::Window(window::Event::RedrawRequested(at)) => Some(*at),
        _ => None,
    }
}

/// A row being moved, counted like gaps, and where the pointer holds it.
#[derive(Debug, Clone, Copy)]
struct Moving {
    from: usize,
    /// Height of the pointer in the window, which a scroll of the list leaves alone.
    y: f32,
    /// Height of the pointer above the top of the row when it was picked up.
    grab: f32,
}

/// A finger press on the cursor or a row, moving it once held.
#[derive(Debug, Clone, Copy)]
struct TouchDrag {
    press: Press,
    target: TouchTarget,
    /// The held finger travelled, so the cursor or row follows it.
    moving: bool,
}

#[derive(Debug, Clone, Copy)]
enum TouchTarget {
    Cursor,
    /// A row other than the cursor, counted like gaps.
    Row(usize),
    /// Nothing more until the finger lifts, after Esc.
    PutBack,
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
        let state = tree.state.downcast_mut::<State>();
        let rows = (self.children.len(), self.names);
        if state.rows != rows {
            *state = State {
                rows,
                held: state.held,
                ..State::default()
            };
        }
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
        operation.custom(None, layout.bounds(), tree.state.downcast_mut::<State>());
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
        let pointer = Pointer::from_event(event, cursor);
        if let Some(p) = pointer.filter(|p| p.phase != Phase::Move) {
            tree.state.downcast_mut::<State>().held =
                p.phase == Phase::Press && cursor.is_over(layout.bounds());
        }
        if let Some(on_press) = &self.on_press_outside {
            if let Some(p) =
                pointer.filter(|p| p.phase == Phase::Press && !cursor.is_over(layout.bounds()))
            {
                let at = match p.kind {
                    Kind::Mouse => p.position + tree.state.downcast_ref::<State>().translation,
                    Kind::Touch => p.position,
                };
                shell.publish(on_press(at));
            }
        }
        self.edge_scroll(tree, event, layout, cursor, shell, viewport);
        let dragging = tree.state.downcast_ref::<State>().dragging;
        let on_control = pointer.is_some_and(|p| p.is_primary_press())
            && self.over_control(tree, layout, cursor, renderer, viewport);
        if self.reorder(tree, event, layout, cursor, shell, on_control)
            || self.touch_drag(tree, event, layout, cursor, shell, on_control)
        {
            return;
        }
        if dragging.is_some()
            && matches!(
                event,
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            )
        {
            tree.state.downcast_mut::<State>().dragging = None;
            if let Some(message) = &self.on_cursor_drop {
                shell.publish(message.clone());
            }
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
                if self.over_cursor_row(layout, cursor) {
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
        let state = tree.state.downcast_ref::<State>();
        if state.dragging.is_some() || state.moving.is_some() {
            return mouse::Interaction::Grabbing;
        }
        let over_cursor = self.on_cursor_drag.is_some() && self.over_cursor_row(layout, cursor);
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
        let state = tree.state.downcast_mut::<State>();
        state.translation = translation;
        let moving = state.moving.zip(self.on_reorder.as_ref());
        if let Some((moving, (line, _))) = moving {
            let child = self.row_child(moving.from)?;
            let row = layout.children().nth(child)?.bounds();
            let gap = self.drop_gap(layout, moving, translation);
            let drop = line(moving.from, gap);
            let y = self.gap_y(layout, gap.rows_above, drop.indent > 0.0) + translation.y;
            let line = (viewport.y..=viewport.y + viewport.height)
                .contains(&y)
                .then_some(Rectangle {
                    x: row.x + translation.x + drop.indent,
                    y: y - LINE / 2.0,
                    width: row.width - drop.indent,
                    height: LINE,
                });
            let color = if drop.allowed { ACCENT } else { DANGER };
            let element = &mut self.children[child];
            let ghost = &mut tree.state.downcast_mut::<State>().ghost;
            let ghost = ghost.get_or_insert_with(Tree::empty);
            ghost.diff(&*element);
            return Some(overlay::Element::new(Box::new(Ghost {
                row: element,
                tree: ghost,
                at: Point::new(row.x + translation.x, moving.y - moving.grab),
                width: row.width,
                line: line.map(|line| (line, color)),
            })));
        }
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

/// The row being moved, drawn faded where the pointer holds it, under the line of the gap it
/// would drop into.
struct Ghost<'a, 'b, Message> {
    row: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    at: Point,
    width: f32,
    line: Option<(Rectangle, iced::Color)>,
}

/// Opacity of the row being moved.
const GHOST_OPACITY: f32 = 0.7;
/// Width of the insertion line.
const LINE: f32 = 2.0;

impl<Message> overlay::Overlay<Message, iced::Theme, iced::Renderer> for Ghost<'_, '_, Message> {
    fn layout(&mut self, renderer: &iced::Renderer, _bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, Size::new(self.width, f32::INFINITY));
        let row = self
            .row
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        layout::Node::with_children(row.size(), vec![row]).move_to(self.at)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
    ) {
        use iced::advanced::Renderer as _;

        let bounds = layout.bounds();
        let card = |renderer: &mut iced::Renderer, alpha: f32| {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: iced::Border::default().rounded(crate::theme::RADIUS_MD),
                    ..renderer::Quad::default()
                },
                iced::Color { a: alpha, ..PANEL },
            );
        };
        card(renderer, 1.0);
        if let Some(row) = layout.children().next() {
            self.row.as_widget().draw(
                self.tree,
                renderer,
                theme,
                style,
                row,
                mouse::Cursor::Unavailable,
                &bounds,
            );
        }
        // Text draws over the quads of its layer, so what lies over the row takes the next one.
        let above = self.line.map_or(bounds, |(line, _)| bounds.union(&line));
        renderer.with_layer(above, |renderer| {
            card(renderer, 1.0 - GHOST_OPACITY);
            if let Some((line, color)) = self.line {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: line,
                        ..renderer::Quad::default()
                    },
                    color,
                );
            }
        });
    }
}

/// Scrolls the scrollable `list` only as far as it takes to show all of the container `row` in
/// it, and not at all while a press holds the timeline inside.
pub fn show_row<Message: Send + 'static>(list: Id, row: Id) -> iced::Task<Message> {
    iced::advanced::widget::operate(ShowRow {
        list,
        row,
        shown: None,
        distance: None,
        held: false,
    })
    .discard()
}

/// See [`show_row`].
struct ShowRow {
    list: Id,
    row: Id,
    /// The part of its content the list shows.
    shown: Option<Rectangle>,
    /// How far the list has to scroll down.
    distance: Option<f32>,
    held: bool,
}

impl Operation for ShowRow {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&self.list) {
            self.shown = Some(bounds + translation);
        }
    }

    fn container(&mut self, id: Option<&Id>, row: Rectangle) {
        if let Some(shown) = self.shown.filter(|_| id == Some(&self.row)) {
            let past_end = row.y + row.height - (shown.y + shown.height);
            self.distance = Some((row.y - shown.y).min(past_end.max(0.0)));
        }
    }

    fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn std::any::Any) {
        self.held |= state.downcast_ref::<State>().is_some_and(|s| s.held);
    }

    fn finish(&self) -> Outcome<()> {
        match self.distance {
            Some(y) if y != 0.0 && !self.held => {
                use iced::advanced::widget::operation::scrollable::{scroll_by, AbsoluteOffset};
                Outcome::Chain(Box::new(scroll_by(
                    self.list.clone(),
                    AbsoluteOffset { x: 0.0, y },
                )))
            }
            _ => Outcome::None,
        }
    }
}
