//! The line of the History timeline: one mark per change, a break where work paused, the
//! selected point in blue, dates under it, zoomed and scrolled sideways. With every branch shown
//! each has a row of its own, all on one scale.

use super::words;
use icara::theme::{
    ACCENT, DIMMED_INK, DISABLED_OUTLINE, INK, OUTLINE, PANEL, SEPARATOR, TEXT_CAPTION, TEXT_SMALL,
};
use iced::time::{Duration, Instant};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{mouse, touch, window, Color, Point, Rectangle, Renderer, Size, Theme, Vector};
use workspace_kit::local_time::Local;

/// Height of the line with its tip row above and dates below.
pub const HEIGHT: f32 = 64.0;
/// Height of the line without dates.
pub const LOW_HEIGHT: f32 = 44.0;
/// Room left and right of the first and last mark.
const PAD: f32 = 20.0;
/// Where the line runs, from the top.
pub(super) const LINE_Y: f32 = 34.0;
/// Where names and tips start, below a gap that sets them off from the description.
const NAMES_Y: f32 = 6.0;
const DOT: f32 = 9.0;
/// The line up to the selected mark, [`SEPARATOR`] after it.
const SHOWN_LINE: Color = DISABLED_OUTLINE;
/// A mark after the selected one: paler than one of a used part before it, and dark enough beside
/// the line to be found by a finger.
const LATER: Color = Color::from_rgb(0.52, 0.52, 0.51);
/// Height of the row of each branch.
pub const ROW: f32 = 30.0;
/// Radius of the curve a branch leaves its parent's row or a merge joins one with.
const BEND: f32 = 9.0;
/// Room under the last row while the dates stand apart below rows that scroll.
const UNDER: f32 = ROW / 2.0;
/// Height of the dates below rows that scroll.
pub const DATES: f32 = HEIGHT - LINE_Y - UNDER;
/// Room above the rows for the change labels, fixed in place when the rows scroll.
const NAMES: f32 = LINE_Y - ROW / 2.0;
/// How far the dates run below the last row.
const DATES_BELOW: f32 = 13.0;
const SELECTED_DOT: f32 = 12.0;
/// Below this spacing marks draw as narrow lines.
const CROWDED: f32 = 12.0;
/// The widest spacing of marks while the timeline is not zoomed.
const FIT_MAX: f32 = 240.0;
/// Room a pause adds between two marks, less where many pauses would crowd the marks.
const PAUSE: f32 = 28.0;
/// Most of the line all pauses take together.
const PAUSES_MOST: f32 = 0.3;
/// Least length of the line's ends at a pause.
const LEAST_END: f32 = 20.0;
/// Least spacing of marks that carry the names of their changes.
const NAMED: f32 = 96.0;
/// Least spacing of marks that all carry their clock.
const CLOCKED: f32 = 64.0;
/// Least room between two labels.
const LABEL_GAP: f32 = 12.0;
/// Most zoom past fitting every mark.
const MAX_ZOOM: f32 = 64.0;
/// How often a drag held past an end of the line moves on.
const PAST_END: Duration = Duration::from_millis(60);
/// How far past an end a drag moves on by twice the marks, less where the window ends sooner.
const PAST_END_FASTER: f32 = 40.0;

/// How a mark draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A change of the document's own data, solid black.
    Own,
    /// A change of a part or assembly the document used, hollow grey.
    Used,
    /// A merge that changed the document, black, or what it used, grey.
    Merge { used: bool },
    /// The branch starts here.
    Fork,
    /// `Present` after the newest mark.
    Present,
}

/// One point of the timeline.
#[derive(Debug, Clone)]
pub struct Dot {
    pub kind: Kind,
    /// What the change did, shown at the mark where there is room.
    pub name: String,
    /// The same without the numbers it set, for less room.
    pub short: String,
    /// Pauses in the work up to this mark, each drawn as a break in the line.
    pub pauses: u16,
    /// When it was made, `None` at a separate `Present`.
    pub at: Option<Local>,
    /// Starts a new day.
    pub new_day: bool,
    /// Its name is still to be looked up, see [`Event::Hover`].
    pub pending: bool,
    /// The row of [`Line::rows`] it sits on.
    pub row: usize,
    /// The last mark a merge took of its source where that shows.
    pub joins: Option<usize>,
}

/// The marks of one branch.
#[derive(Debug, Clone, Default)]
pub struct Row {
    /// The branch's line: the marks of the branches it came from, then its own.
    pub line: Vec<usize>,
    /// The mark of another row it started from.
    pub from: Option<usize>,
}

impl Row {
    /// Its own marks, those on its row.
    fn own<'a>(&'a self, dots: &'a [Dot], row: usize) -> impl Iterator<Item = usize> + 'a {
        self.line
            .iter()
            .copied()
            .filter(move |index| dots[*index].row == row)
    }
}

impl Dot {
    /// The tip a pointer resting on it shows.
    pub fn tip(&self) -> String {
        self.at.map_or_else(
            || words::history_present_tip(&self.name),
            |at| format!("{} · {}", self.name, at.label()),
        )
    }
}

/// How far the timeline is zoomed and scrolled, and how wide it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    /// 1 fits every mark.
    pub zoom: f32,
    /// How far the line scrolled left, in pixels.
    pub offset: f32,
    pub width: f32,
}

impl Default for Scale {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            offset: 0.0,
            width: 600.0,
        }
    }
}

impl Scale {
    fn inner(self) -> f32 {
        2.0f32.mul_add(-PAD, self.width).max(1.0)
    }

    /// Room each pause adds between two of `dots`.
    fn pause(self, dots: &[Dot]) -> f32 {
        let pauses = dots.last().map_or(0, |dot| dot.pauses);
        PAUSE.min(self.inner() * PAUSES_MOST / f32::from(pauses.max(1)))
    }

    /// Pixels between two neighbors of `dots` without a pause between them.
    #[allow(clippy::cast_precision_loss, reason = "mark counts are small")]
    pub fn spacing(self, dots: &[Dot]) -> f32 {
        let pauses = f32::from(dots.last().map_or(0, |dot| dot.pauses));
        let room = pauses.mul_add(-self.pause(dots), self.inner());
        let fit = room / dots.len().saturating_sub(1).max(1) as f32;
        fit.min(FIT_MAX) * self.zoom
    }

    /// How far mark `index` lies from the first.
    #[allow(clippy::cast_precision_loss, reason = "mark counts are small")]
    fn along(self, index: usize, dots: &[Dot]) -> f32 {
        let pauses = f32::from(dots.get(index).map_or(0, |dot| dot.pauses));
        (index as f32).mul_add(self.spacing(dots), pauses * self.pause(dots))
    }

    /// Length of the line from the first to the last mark.
    fn length(self, dots: &[Dot]) -> f32 {
        self.along(dots.len().saturating_sub(1), dots)
    }

    /// Where mark `index` lies across the timeline.
    pub fn x(self, index: usize, dots: &[Dot]) -> f32 {
        PAD + self.along(index, dots) - self.offset
    }

    /// The mark nearest to `x` across the timeline.
    pub fn nearest(self, x: f32, dots: &[Dot]) -> usize {
        let after = self.first_past(x, dots);
        let Some(before) = after.checked_sub(1) else {
            return 0;
        };
        if after < dots.len() && self.x(after, dots) - x < x - self.x(before, dots) {
            after
        } else {
            before
        }
    }

    /// The first mark right of `x`, the number of marks when none is.
    fn first_past(self, x: f32, dots: &[Dot]) -> usize {
        let (mut left, mut right) = (0, dots.len());
        while left < right {
            let middle = usize::midpoint(left, right);
            if self.x(middle, dots) <= x {
                left = middle + 1;
            } else {
                right = middle;
            }
        }
        left
    }

    /// The marks on the line that carry the names of their changes, none where they stand too
    /// close for any.
    pub fn named(self, dots: &[Dot]) -> std::ops::Range<usize> {
        if self.spacing(dots) < NAMED {
            return 0..0;
        }
        self.first_past(0.0, dots)..self.first_past(self.width, dots)
    }

    /// The same scale with its offset kept inside the line.
    pub fn clamped(mut self, dots: &[Dot]) -> Self {
        self.zoom = self.zoom.clamp(1.0, MAX_ZOOM);
        let most = (self.length(dots) - self.inner()).max(0.0);
        self.offset = self.offset.clamp(0.0, most);
        self
    }

    /// Scrolls just enough to show mark `index`.
    pub fn reveal(mut self, index: usize, dots: &[Dot]) -> Self {
        let x = self.x(index, dots);
        if x < PAD {
            self.offset -= PAD - x;
        } else if x > self.width - PAD {
            self.offset += x - (self.width - PAD);
        }
        self.clamped(dots)
    }

    /// Zoomed by `factor` keeping what lies at `x` where it is.
    pub fn zoom_at(self, factor: f32, x: f32, dots: &[Dot]) -> Self {
        let mut zoomed = Self {
            zoom: (self.zoom * factor).clamp(1.0, MAX_ZOOM),
            ..self
        };
        let after = self.first_past(x, dots).clamp(1, dots.len().max(2) - 1);
        let (left, right) = (self.x(after - 1, dots), self.x(after, dots));
        // Left of the first mark and right of the last nothing stretches.
        let part = ((x - left) / (right - left).max(f32::EPSILON)).clamp(0.0, 1.0);
        let place = |scale: Self| {
            let (left, right) = (scale.x(after - 1, dots), scale.x(after, dots));
            part.mul_add(right - left, left)
        };
        zoomed.offset += place(zoomed) - place(self);
        zoomed.clamped(dots)
    }
}

/// What the timeline sends.
#[derive(Debug, Clone, Copy)]
pub enum Event {
    /// A press or a drag is at the mark of this index, the one nearest to the pointer.
    Drag(usize),
    /// The press or drag ended.
    Rest,
    /// The pointer came to rest on the mark of this index, whose name is still to be looked up.
    Hover(usize),
    /// Scrolling or zooming the line left it at this scale.
    Scaled(Scale),
}

/// The line as drawn, with its dots, the selected one and how it is scaled.
pub struct Line<'a> {
    pub dots: &'a [Dot],
    /// The rows of the marks, one unless every branch shows.
    pub rows: Vec<&'a Row>,
    pub selected: usize,
    pub scale: Scale,
    /// The rows are taller than the timeline, which scrolls them by the wheel above the dates.
    pub scrolls: bool,
    /// Shows the dates and names, on Phone held sideways the marks alone.
    pub dates: bool,
    pub today: Local,
}

/// Pointer state of the line.
#[derive(Debug, Default)]
pub struct State {
    pressed: bool,
    /// Where across the line the drag is, also past its ends.
    drag: Option<f32>,
    /// When a drag held past an end last moved on.
    moved_on: Option<Instant>,
    /// The mark the pointer rested on last.
    hovered: Option<usize>,
    modifiers: iced::keyboard::Modifiers,
    /// Fingers down and where.
    fingers: Vec<(touch::Finger, Point)>,
}

impl<'a> Line<'a> {
    pub fn view<M: 'a>(self, on: impl Fn(Event) -> M + 'a) -> iced::Element<'a, M> {
        let apart = if self.dates_apart() {
            DATES + NAMES
        } else {
            0.0
        };
        let height = height(self.rows.len(), self.dates) - apart;
        canvas::Canvas::new(Program { line: self, on })
            .width(iced::Length::Fill)
            .height(height)
            .into()
    }

    /// The labels that stay above and below vertically scrolling branches.
    pub fn labels<M: 'a>(&self, names: bool) -> Option<iced::Element<'a, M>> {
        let labels = self.dates_apart().then_some(Labels {
            dots: self.dots,
            scale: self.scale,
            today: self.today,
            names_at: names.then_some(self.selected),
        })?;
        let labels = canvas::Canvas::new(labels).width(iced::Length::Fill);
        Some(labels.height(if names { NAMES } else { DATES }).into())
    }

    const fn dates_apart(&self) -> bool {
        self.dates && self.scrolls
    }
}

impl Line<'_> {
    /// The mark nearest to `at`, on the row there where every branch shows.
    fn nearest(&self, scale: Scale, at: Point) -> usize {
        if self.rows.len() < 2 {
            return scale.nearest(at.x, self.dots);
        }
        #[allow(clippy::cast_precision_loss, reason = "row counts are small")]
        let away = |row: usize| (self.row_y(row) - at.y).abs();
        let off = |index: usize| (scale.x(index, self.dots) - at.x).abs();
        (0..self.rows.len())
            .filter(|row| self.rows[*row].own(self.dots, *row).next().is_some())
            .min_by(|a, b| away(*a).total_cmp(&away(*b)))
            .and_then(|row| {
                self.rows[row]
                    .own(self.dots, row)
                    .min_by(|a, b| off(*a).total_cmp(&off(*b)))
            })
            .unwrap_or(self.selected)
    }

    /// The mark the pointer `at` a place on the timeline rests on.
    fn hovered(&self, scale: Scale, at: Point) -> Option<usize> {
        let index = self.nearest(scale, at);
        let near = if self.rows.len() < 2 {
            scale.spacing(self.dots).max(DOT) / 2.0
        } else {
            DOT
        };
        ((scale.x(index, self.dots) - at.x).abs() <= near).then_some(index)
    }

    /// Where `row` runs, from the top.
    #[allow(clippy::cast_precision_loss, reason = "row counts are small")]
    const fn row_y(&self, row: usize) -> f32 {
        (row as f32).mul_add(ROW, self.line_y())
    }

    /// The mark a drag held `x` across the line in `bounds` moves on to, `None` inside it.
    fn past_end(&self, x: f32, bounds: Rectangle) -> Option<usize> {
        let over = if x < 0.0 { -x } else { x - bounds.width };
        if over <= 0.0 {
            return None;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a window is some thousand pixels wide"
        )]
        // The window has as much room right of the line as left of it.
        let marks = 1 + (over / PAST_END_FASTER.min(bounds.x / 2.0).max(1.0)) as usize;
        let line = &self.rows[self.dots[self.selected].row].line;
        let at = line.iter().position(|index| *index == self.selected)?;
        Some(if x < 0.0 {
            line[at.saturating_sub(marks)]
        } else {
            line[(at + marks).min(line.len() - 1)]
        })
    }

    /// For each mark whether the view shows its change: those on the selected mark's line up to it.
    fn shown(&self) -> Vec<bool> {
        let mut shown = vec![false; self.dots.len()];
        for index in &self.rows[self.dots[self.selected].row].line {
            shown[*index] = true;
            if *index == self.selected {
                break;
            }
        }
        shown
    }

    /// Where the line runs, from the top.
    pub const fn line_y(&self) -> f32 {
        if self.dates_apart() {
            ROW / 2.0
        } else if self.dates {
            LINE_Y
        } else {
            LOW_HEIGHT / 2.0
        }
    }
}

/// Height of a timeline of `rows` branches, with its dates or on Phone held sideways without.
#[allow(clippy::cast_precision_loss, reason = "row counts are small")]
pub const fn height(rows: usize, dates: bool) -> f32 {
    let line = if dates { HEIGHT } else { LOW_HEIGHT };
    (rows.saturating_sub(1) as f32).mul_add(ROW, line)
}

struct Program<'a, F> {
    line: Line<'a>,
    on: F,
}

impl<M, F: Fn(Event) -> M> Program<'_, F> {
    fn publish(&self, event: Event) -> canvas::Action<M> {
        canvas::Action::publish((self.on)(event)).and_capture()
    }

    fn drag(&self, scale: Scale, at: Point) -> canvas::Action<M> {
        let at = Point::new(at.x.clamp(0.0, scale.width), at.y);
        self.publish(Event::Drag(self.line.nearest(scale, at)))
    }

    fn scroll(&self, scale: Scale, by: f32) -> canvas::Action<M> {
        let scrolled = Scale {
            offset: scale.offset + by,
            ..scale
        };
        self.publish(Event::Scaled(scrolled.clamped(self.line.dots)))
    }

    fn zoom(&self, scale: Scale, factor: f32, x: f32) -> canvas::Action<M> {
        self.publish(Event::Scaled(scale.zoom_at(factor, x, self.line.dots)))
    }

    /// One finger moves the selection, two scroll and zoom the line.
    fn finger(
        &self,
        state: &mut State,
        event: &touch::Event,
        cursor: mouse::Cursor,
        bounds: Rectangle,
        scale: Scale,
    ) -> Option<canvas::Action<M>> {
        match event {
            touch::Event::FingerPressed { id, position } => {
                // A scrollable translates only the cursor. Otherwise use the event itself:
                // several touches in one frame can share a cursor or have none at all.
                let at = if self.line.scrolls {
                    cursor.position_in(bounds)?
                } else if bounds.contains(*position) {
                    within(*position, bounds)
                } else {
                    return None;
                };
                state.fingers.retain(|(finger, _)| finger != id);
                state.fingers.push((*id, *position));
                let one = state.fingers.len() == 1;
                state.drag = one.then_some(at.x);
                if one {
                    return Some(self.drag(scale, at));
                }
                Some(canvas::Action::capture())
            }
            touch::Event::FingerMoved { id, position } => {
                let before = midpoint_and_spread(&state.fingers);
                let finger = state.fingers.iter_mut().find(|(finger, _)| finger == id)?;
                finger.1 = *position;
                if state.fingers.len() == 1 {
                    let mut at = within(*position, bounds);
                    if self.line.scrolls {
                        // Once pressed, a drag can go past the scrollable's edges.
                        at.y = cursor.land().position_from(bounds.position())?.y;
                    }
                    state.drag = Some(at.x);
                    return Some(self.drag(scale, at));
                }
                let (mid_before, spread_before) = before?;
                let (mid, spread) = midpoint_and_spread(&state.fingers)?;
                if spread_before > 1.0 && (spread / spread_before - 1.0).abs() > 0.01 {
                    Some(self.zoom(scale, spread / spread_before, mid.x - bounds.x))
                } else {
                    Some(self.scroll(scale, mid_before.x - mid.x))
                }
            }
            touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. } => {
                let before = state.fingers.len();
                state.fingers.retain(|(finger, _)| finger != id);
                if state.fingers.len() == before {
                    return None;
                }
                state.drag = None;
                if state.fingers.is_empty() {
                    return Some(self.publish(Event::Rest));
                }
                Some(canvas::Action::capture())
            }
        }
    }
}

impl<M, F: Fn(Event) -> M> canvas::Program<M> for Program<'_, F> {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        let dots = self.line.dots;
        if dots.is_empty() {
            return None;
        }
        let scale = Scale {
            width: bounds.width,
            ..self.line.scale
        }
        .clamped(dots);
        match event {
            iced::Event::Window(window::Event::RedrawRequested(now)) => {
                let past = self.line.past_end(state.drag?, bounds)?;
                if past == self.line.selected {
                    return None;
                }
                if state
                    .moved_on
                    .is_some_and(|last| now.duration_since(last) < PAST_END)
                {
                    return Some(canvas::Action::request_redraw());
                }
                state.moved_on = Some(*now);
                Some(canvas::Action::publish((self.on)(Event::Drag(past))))
            }
            iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                None
            }
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                state.pressed = true;
                state.drag = Some(at.x);
                Some(self.drag(scale, at))
            }
            iced::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.pressed {
                    let at = cursor.land().position_from(bounds.position())?;
                    state.drag = Some(at.x);
                    return Some(self.drag(scale, at));
                }
                let at = cursor.position_in(bounds)?;
                let hovered = self.line.hovered(scale, at);
                if std::mem::replace(&mut state.hovered, hovered) != hovered {
                    if let Some(index) = hovered.filter(|index| dots[*index].pending) {
                        return Some(canvas::Action::publish((self.on)(Event::Hover(index))));
                    }
                }
                Some(canvas::Action::request_redraw())
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.drag = None;
                std::mem::take(&mut state.pressed)
                    .then(|| canvas::Action::publish((self.on)(Event::Rest)))
            }
            iced::Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = cursor.position_in(bounds)?;
                let (x, y) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * 40.0, y * 40.0),
                    mouse::ScrollDelta::Pixels { x, y } => (x, y),
                };
                if icara::modifiers::primary_held(state.modifiers) {
                    Some(self.zoom(scale, (y / 200.0).exp(), at.x))
                } else if self.line.scrolls && y.abs() > x.abs() {
                    None
                } else {
                    let along = if x.abs() > y.abs() { x } else { y };
                    Some(self.scroll(scale, -along))
                }
            }
            iced::Event::Touch(event) => self.finger(state, event, cursor, bounds, scale),
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let line = &self.line;
        let dots = line.dots;
        if dots.is_empty() {
            return vec![frame.into_geometry()];
        }
        let scale = Scale {
            width: bounds.width,
            ..line.scale
        }
        .clamped(dots);
        let x = |index| scale.x(index, dots);
        let spacing = scale.spacing(dots);
        let one = line.rows.len() < 2;
        let hovered = cursor
            .position_in(bounds)
            .filter(|_| !state.pressed && state.fingers.is_empty())
            .and_then(|at| line.hovered(scale, at));
        if one {
            draw_line(&mut frame, line, scale, bounds.width);
        } else {
            draw_rows(&mut frame, line, scale, bounds.width);
        }
        let shown = line.shown();
        for (index, dot) in dots.iter().enumerate() {
            let at = x(index);
            if at > -DOT && at < bounds.width + DOT {
                draw_mark(
                    &mut frame,
                    dot.kind,
                    Point::new(at, line.row_y(dot.row)),
                    Look {
                        crowded: spacing < CROWDED,
                        hovered: hovered == Some(index),
                        shown: shown[index],
                    },
                );
            }
        }
        let selected = x(line.selected);
        if selected > -DOT && selected < bounds.width + DOT {
            let y = line.row_y(dots[line.selected].row);
            let at = Point::new(selected, y);
            // Sets the dot off from the marks beside it.
            frame.fill(&Path::circle(at, SELECTED_DOT / 2.0 + 2.0), PANEL);
            frame.fill_rectangle(
                Point::new(selected - 1.0, y - 13.0),
                Size::new(2.0, 26.0),
                ACCENT,
            );
            frame.fill(&Path::circle(at, SELECTED_DOT / 2.0), ACCENT);
        }
        let above = if line.dates { NAMES_Y } else { 0.0 };
        let tip = hovered.map(|index| {
            let mark = Point::new(x(index), line.row_y(dots[index].row));
            let text = dots[index].tip();
            if line.dates_apart() {
                Tip::beside(&text, mark, bounds.width)
            } else {
                let at = Point::new(mark.x, mark.y - line.line_y() + above);
                Tip::of(&text, at, bounds.width)
            }
        });
        if line.dates && !line.dates_apart() {
            let y = line.row_y(line.rows.len().saturating_sub(1)) + DATES_BELOW;
            draw_labels(&mut frame, dots, scale, bounds.width, y, one, line.today);
            if spacing >= NAMED {
                draw_names(
                    &mut frame,
                    dots,
                    line.selected,
                    scale,
                    bounds.width,
                    tip.as_ref(),
                );
            }
        }
        if let Some(tip) = tip {
            tip.draw(&mut frame);
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _state: &State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

/// Names or dates that share the horizontal scroll of the marks.
struct Labels<'a> {
    names_at: Option<usize>,
    dots: &'a [Dot],
    scale: Scale,
    today: Local,
}

impl<M> canvas::Program<M> for Labels<'_> {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let scale = Scale {
            width: bounds.width,
            ..self.scale
        }
        .clamped(self.dots);
        if let Some(selected) = self.names_at {
            if scale.spacing(self.dots) >= NAMED {
                draw_names(&mut frame, self.dots, selected, scale, bounds.width, None);
            }
        } else if !self.dots.is_empty() {
            draw_labels(
                &mut frame,
                self.dots,
                scale,
                bounds.width,
                0.0,
                false,
                self.today,
            );
        }
        vec![frame.into_geometry()]
    }
}

/// `at` from the top left of `bounds`.
fn within(at: Point, bounds: Rectangle) -> Point {
    Point::new(at.x - bounds.x, at.y - bounds.y)
}

/// The midpoint of two or more fingers and how far apart the first two are.
fn midpoint_and_spread(fingers: &[(touch::Finger, Point)]) -> Option<(Point, f32)> {
    let [(_, a), (_, b), ..] = fingers else {
        return None;
    };
    Some((
        Point::new(f32::midpoint(a.x, b.x), f32::midpoint(a.y, b.y)),
        a.distance(*b),
    ))
}

/// The line itself, paler after the selected mark, whose change the view shows, broken at pauses.
fn draw_line(frame: &mut Frame, line: &Line<'_>, scale: Scale, width: f32) {
    let y = line.line_y();
    let mut stroke = |from: f32, to: f32, color| {
        let (from, to) = (from.max(0.0), to.min(width));
        if from < to {
            frame.stroke(
                &Path::line(Point::new(from, y), Point::new(to, y)),
                Stroke::default().with_color(color).with_width(2.0),
            );
        }
    };
    let selected = scale.x(line.selected, line.dots);
    let mut run = |from: f32, to: f32| {
        stroke(from, to.min(selected), SHOWN_LINE);
        stroke(from.max(selected), to, SEPARATOR);
    };
    let mut from = scale.x(0, line.dots);
    for (index, pair) in line.dots.windows(2).enumerate() {
        if pair[0].pauses == pair[1].pauses {
            continue;
        }
        let (before, after) = (scale.x(index, line.dots), scale.x(index + 1, line.dots));
        // Between marks near each other the ends of the line would look like marks themselves.
        let end = (after - before) / 2.0 - scale.pause(line.dots) / 4.0;
        let end = if end < LEAST_END { 0.0 } else { end };
        run(from, before + end);
        from = after - end;
    }
    run(from, scale.x(line.dots.len() - 1, line.dots));
}

/// The row of each branch and the curves its start and its merges join it to others with, paler
/// where they are not on the line up to the selected mark.
fn draw_rows(frame: &mut Frame, line: &Line<'_>, scale: Scale, width: f32) {
    let dots = line.dots;
    let place = |index: usize| Point::new(scale.x(index, dots), line.row_y(dots[index].row));
    let shown = line.shown();
    let color = |from: usize, to: usize| {
        if shown[from] && shown[to] {
            SHOWN_LINE
        } else {
            SEPARATOR
        }
    };
    let in_view = |from: Point, to: Point| from.x.max(to.x) >= 0.0 && from.x.min(to.x) <= width;
    let mut paths = Vec::new();
    for (row, branch) in line.rows.iter().enumerate() {
        let mut own = branch.own(dots, row);
        let Some(first) = own.next() else {
            continue;
        };
        if let Some(from) = branch.from {
            let (start, end) = (place(from), place(first));
            if in_view(start, end) {
                paths.push((bend(start, end, true), color(from, first)));
            }
        }
        let mut join = |index: usize| {
            let Some(from) = dots[index].joins.map(place) else {
                return;
            };
            let to = place(index);
            if in_view(from, to) {
                paths.push((bend(from, to, false), SEPARATOR));
            }
        };
        join(first);
        // Neighbors of one color make one stroke.
        let mut runs: Vec<(usize, usize, Color)> = Vec::new();
        let mut last = first;
        for index in own {
            join(index);
            let color = color(last, index);
            match runs.last_mut() {
                Some((_, to, of)) if *of == color => *to = index,
                _ => runs.push((last, index, color)),
            }
            last = index;
        }
        for (from, to, color) in runs {
            let (from, to) = (place(from), place(to));
            if in_view(from, to) {
                paths.push((Path::line(from, to), color));
            }
        }
    }
    // What the view shows runs over the paler line it crosses.
    paths.sort_by_key(|(_, color)| *color == SHOWN_LINE);
    frame.with_clip(
        Rectangle::new(Point::ORIGIN, Size::new(width, frame.height())),
        |frame| {
            for (path, color) in paths {
                let stroke = Stroke::default().with_color(color).with_width(2.0);
                frame.stroke(&path, stroke);
            }
        },
    );
}

/// From one row to another: down or up at `from` and on to `to` where `leaves`, else along the row
/// of `from` and down or up at `to`.
fn bend(from: Point, to: Point, leaves: bool) -> Path {
    let corner = if leaves {
        Point::new(from.x, to.y)
    } else {
        Point::new(to.x, from.y)
    };
    let radius = BEND.min((to.x - from.x).abs()).min((to.y - from.y).abs());
    Path::new(|path| {
        path.move_to(from);
        path.arc_to(corner, to, radius);
        path.line_to(to);
    })
}

/// How a mark stands on the line besides its kind.
#[derive(Debug, Clone, Copy)]
struct Look {
    crowded: bool,
    hovered: bool,
    /// The view shows its change.
    shown: bool,
}

/// One mark at `at`, larger while the pointer rests on it and pale while the view lacks its change.
fn draw_mark(frame: &mut Frame, kind: Kind, at: Point, look: Look) {
    let grown = if look.hovered { 1.5 } else { 0.0 };
    let used = matches!(kind, Kind::Used | Kind::Merge { used: true });
    let color = match (used, look.shown) {
        (false, true) => INK,
        (true, true) => DIMMED_INK,
        (false, false) => LATER,
        (true, false) => DISABLED_OUTLINE,
    };
    let mut bar = |half: f32| {
        frame.fill_rectangle(
            Point::new(at.x - 1.0, at.y - half),
            Size::new(2.0, 2.0 * half),
            color,
        );
    };
    match kind {
        Kind::Present => bar(7.0 + grown),
        _ if look.crowded => bar(2.0f32.mul_add(grown, 8.0)),
        Kind::Own => frame.fill(&Path::circle(at, DOT / 2.0 + grown), color),
        Kind::Merge { .. } => {
            let half = DOT / 2.0 - 0.5 + grown;
            frame.fill_rectangle(
                Point::new(at.x - half, at.y - half),
                Size::new(2.0 * half, 2.0 * half),
                color,
            );
        }
        Kind::Fork => {
            let half = DOT / 2.0 + 1.0 + grown;
            let diamond = Path::new(|path| {
                path.move_to(Point::new(at.x, at.y - half));
                path.line_to(Point::new(at.x + half, at.y));
                path.line_to(Point::new(at.x, at.y + half));
                path.line_to(Point::new(at.x - half, at.y));
                path.close();
            });
            frame.fill(&diamond, color);
        }
        Kind::Used => {
            let ring = Path::circle(at, DOT / 2.0 - 1.0 + grown);
            frame.fill(&ring, PANEL);
            frame.stroke(&ring, Stroke::default().with_color(color).with_width(2.0));
        }
    }
}

/// The dates under the line, the clock where work went on after a pause and at each mark once
/// they are far enough apart, `y` down, and `Present` at the right end of `one` line.
fn draw_labels(
    frame: &mut Frame,
    dots: &[Dot],
    scale: Scale,
    width: f32,
    y: f32,
    one: bool,
    today: Local,
) {
    let last = dots.len() - 1;
    let spacing = scale.spacing(dots);
    let present = scale.x(last, dots);
    let label = words::history_present();
    let label_width = icara::text_width(label, TEXT_SMALL);
    let present_right = (present + label_width / 2.0).min(width);
    let present_left = present_right - label_width;
    // With every branch shown each has a present of its own.
    let shown = one && present <= width + 1.0;
    let end = if shown { present_left } else { width };
    let mut last_end = f32::NEG_INFINITY;
    let mut last_label = String::new();
    let mut paused = 0;
    for (index, dot) in dots
        .iter()
        .enumerate()
        .take(if one { last } else { last + 1 })
    {
        let resumed = dot.pauses > paused;
        paused = dot.pauses;
        let at = scale.x(index, dots) - DOT / 2.0;
        if at + LABEL_GAP > end {
            break;
        }
        let Some(time) = dot.at.filter(|_| at >= last_end && at >= 0.0) else {
            continue;
        };
        let label = if dot.new_day {
            time.day(today)
        } else if resumed || spacing >= CLOCKED {
            time.clock()
        } else {
            continue;
        };
        let right = at + icara::text_width(&label, TEXT_SMALL);
        if label == last_label || right + LABEL_GAP > end {
            continue;
        }
        text(frame, &label, Point::new(at, y), DIMMED_INK);
        last_label = label;
        last_end = right + LABEL_GAP;
    }
    if shown {
        text(frame, label, Point::new(present_left, y), INK);
    }
}

/// What each change did above its mark, the selected one's first and in ink, a name too long for
/// its room without its numbers.
fn draw_names(
    frame: &mut Frame,
    dots: &[Dot],
    selected: usize,
    scale: Scale,
    width: f32,
    tip: Option<&Tip>,
) {
    let spacing = scale.spacing(dots);
    let others = scale.named(dots).filter(|index| *index != selected);
    let mut taken: Vec<(f32, f32)> = Vec::new();
    for index in std::iter::once(selected).chain(others) {
        let at = scale.x(index, dots);
        if at < 0.0 || at > width {
            continue;
        }
        let dot = &dots[index];
        let short = icara::cut_to_width(&dot.short, TEXT_CAPTION, spacing - LABEL_GAP);
        for name in [&dot.name, &short] {
            let wide = icara::text_width(name, TEXT_CAPTION);
            let left = (at - wide / 2.0).min(width - wide).max(0.0);
            let right = left + wide;
            let free =
                |(from, to): &(f32, f32)| right + LABEL_GAP <= *from || *to + LABEL_GAP <= left;
            if wide > spacing - LABEL_GAP || !taken.iter().all(free) {
                continue;
            }
            let color = if index == selected { INK } else { DIMMED_INK };
            // A canvas draws its text over its shapes, so the panel of the tip hides none.
            if !tip.is_some_and(|tip| tip.covers(left, right)) {
                frame.fill_text(canvas::Text {
                    size: TEXT_CAPTION.into(),
                    ..label(name, Point::new(left, NAMES_Y), color)
                });
            }
            taken.push((left, right));
            break;
        }
    }
}

/// `content` in the app's sans font, which a canvas does not use by itself.
fn label(content: &str, at: Point, color: iced::Color) -> canvas::Text {
    canvas::Text {
        content: content.to_owned(),
        position: at,
        color,
        size: TEXT_SMALL.into(),
        font: icara::fonts::SANS,
        ..canvas::Text::default()
    }
}

fn text(frame: &mut Frame, content: &str, at: Point, color: iced::Color) {
    frame.fill_text(label(content, at, color));
}

/// The tip of a mark, above the line and inside the timeline.
struct Tip {
    text: String,
    at: Point,
    wide: f32,
}

impl Tip {
    /// `text` across from `at` in a timeline `width` wide.
    fn of(text: &str, at: Point, width: f32) -> Self {
        let text = icara::cut_to_width(text, TEXT_SMALL, width - 12.0);
        let wide = (icara::text_width(&text, TEXT_SMALL) + 12.0).ceil();
        let left = (at.x - wide / 2.0)
            .clamp(0.0, (width - wide).max(0.0))
            .floor();
        Self {
            text,
            at: Point::new(left, at.y),
            wide,
        }
    }

    /// In a scrolling row the space above a mark can be outside the visible area.
    fn beside(text: &str, mark: Point, width: f32) -> Self {
        let right = mark.x < width / 2.0;
        let room = if right { width - mark.x } else { mark.x };
        let mut tip = Self::of(text, mark, (room - DOT).max(12.0));
        tip.at.x = if right {
            mark.x + DOT
        } else {
            mark.x - DOT - tip.wide
        };
        tip.at.y = mark.y - 9.0;
        tip
    }

    /// Whether it lies over what is drawn from `left` to `right`.
    fn covers(&self, left: f32, right: f32) -> bool {
        left < self.at.x + self.wide && self.at.x < right
    }

    fn draw(&self, frame: &mut Frame) {
        let rect = Path::rounded_rectangle(
            // Half a pixel in, so the outline isn't cut at the edges of the timeline.
            self.at + Vector::new(0.5, 0.5),
            Size::new(self.wide - 1.0, 18.0),
            icara::theme::RADIUS_XS.into(),
        );
        frame.fill(&rect, PANEL);
        frame.stroke(&rect, Stroke::default().with_color(OUTLINE).with_width(1.0));
        text(frame, &self.text, self.at + Vector::new(6.0, 1.5), INK);
    }
}
