//! The line of the History timeline: one mark per change, the selected point in blue, dates
//! under it, zoomed and scrolled sideways.

use icara::theme::{ACCENT, DIMMED_INK, INK, OUTLINE, PANEL, SEPARATOR, TEXT_CAPTION, TEXT_SMALL};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{mouse, touch, Point, Rectangle, Renderer, Size, Theme};

/// Height of the line with its tip row above and dates below.
pub const HEIGHT: f32 = 58.0;
/// Room left and right of the first and last mark.
const PAD: f32 = 20.0;
/// Where the line runs, from the top.
const LINE_Y: f32 = 28.0;
const DOT: f32 = 9.0;
const SELECTED_DOT: f32 = 12.0;
/// Below this spacing marks draw as narrow lines.
const CROWDED: f32 = 12.0;
/// The widest spacing of marks while the timeline is not zoomed.
const FIT_MAX: f32 = 120.0;
/// Least room between two date labels.
const LABEL_GAP: f32 = 64.0;
/// Most zoom past fitting every mark.
const MAX_ZOOM: f32 = 64.0;

/// How a mark draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A change of the document's own data, solid black.
    Own,
    /// A change of a part or assembly the document used, hollow grey.
    Used,
    /// `Present` after the newest mark.
    Present,
}

/// One point of the timeline.
#[derive(Debug, Clone)]
pub struct Dot {
    pub kind: Kind,
    /// Date label of the first mark of its day, or its clock label once zoomed in.
    pub date: String,
    pub clock: String,
    /// Starts a new day.
    pub new_day: bool,
    /// The tip a pointer resting on it shows.
    pub tip: String,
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

    /// Pixels between two neighboring marks of `count`.
    #[allow(clippy::cast_precision_loss, reason = "mark counts are small")]
    pub fn spacing(self, count: usize) -> f32 {
        let fit = self.inner() / count.saturating_sub(1).max(1) as f32;
        fit.min(FIT_MAX) * self.zoom
    }

    /// Length of the line from the first to the last of `count` marks.
    #[allow(clippy::cast_precision_loss, reason = "mark counts are small")]
    fn length(self, count: usize) -> f32 {
        self.spacing(count) * count.saturating_sub(1) as f32
    }

    /// Where mark `index` of `count` lies across the timeline. A short line keeps to the right
    /// end, where `Present` is.
    #[allow(clippy::cast_precision_loss, reason = "mark counts are small")]
    pub fn x(self, index: usize, count: usize) -> f32 {
        let shift = (self.inner() - self.length(count)).max(0.0);
        (index as f32).mul_add(self.spacing(count), PAD + shift) - self.offset
    }

    /// The mark nearest to `x` across the timeline.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "the index is clamped to the marks"
    )]
    pub fn nearest(self, x: f32, count: usize) -> usize {
        let first = self.x(0, count);
        let index = ((x - first) / self.spacing(count).max(f32::EPSILON)).round();
        (index.max(0.0) as usize).min(count.saturating_sub(1))
    }

    /// The same scale with its offset kept inside the line.
    pub fn clamped(mut self, count: usize) -> Self {
        let most = (self.length(count) - self.inner()).max(0.0);
        self.zoom = self.zoom.clamp(1.0, MAX_ZOOM);
        self.offset = self.offset.clamp(0.0, most);
        self
    }

    /// Scrolls just enough to show mark `index` of `count`.
    pub fn reveal(mut self, index: usize, count: usize) -> Self {
        let x = self.x(index, count);
        if x < PAD {
            self.offset -= PAD - x;
        } else if x > self.width - PAD {
            self.offset += x - (self.width - PAD);
        }
        self.clamped(count)
    }

    /// Zoomed by `factor` keeping the point at `x` where it is.
    pub fn zoom_at(mut self, factor: f32, x: f32, count: usize) -> Self {
        let before = self.spacing(count);
        let along = x + self.offset - PAD;
        self.zoom = (self.zoom * factor).clamp(1.0, MAX_ZOOM);
        let after = self.spacing(count);
        self.offset = along * after / before.max(f32::EPSILON) - (x - PAD);
        self.clamped(count)
    }
}

/// What the timeline sends.
#[derive(Debug, Clone, Copy)]
pub enum Event {
    /// A press or a drag is at the mark of this index, the one nearest to the pointer.
    Drag(usize),
    /// The press or drag ended.
    Rest,
    /// Scrolling or zooming the line left it at this scale.
    Scaled(Scale),
}

/// The line as drawn, with its dots, the selected one and how it is scaled.
pub struct Line<'a> {
    pub dots: &'a [Dot],
    pub selected: usize,
    pub scale: Scale,
}

/// Pointer state of the line.
#[derive(Debug, Default)]
pub struct State {
    pressed: bool,
    modifiers: iced::keyboard::Modifiers,
    /// Fingers down and where.
    fingers: Vec<(touch::Finger, Point)>,
}

impl<'a> Line<'a> {
    pub fn view<M: 'a>(self, on: impl Fn(Event) -> M + 'a) -> iced::Element<'a, M> {
        canvas::Canvas::new(Program { line: self, on })
            .width(iced::Length::Fill)
            .height(HEIGHT)
            .into()
    }
}

struct Program<'a, F> {
    line: Line<'a>,
    on: F,
}

impl<M, F: Fn(Event) -> M> Program<'_, F> {
    fn publish(&self, event: Event) -> canvas::Action<M> {
        canvas::Action::publish((self.on)(event)).and_capture()
    }

    fn drag(&self, scale: Scale, x: f32) -> canvas::Action<M> {
        self.publish(Event::Drag(scale.nearest(x, self.line.dots.len())))
    }

    fn scroll(&self, scale: Scale, by: f32) -> canvas::Action<M> {
        let scrolled = Scale {
            offset: scale.offset + by,
            ..scale
        };
        self.publish(Event::Scaled(scrolled.clamped(self.line.dots.len())))
    }

    fn zoom(&self, scale: Scale, factor: f32, x: f32) -> canvas::Action<M> {
        self.publish(Event::Scaled(scale.zoom_at(
            factor,
            x,
            self.line.dots.len(),
        )))
    }

    /// One finger moves the selection, two scroll and zoom the line.
    fn finger(
        &self,
        state: &mut State,
        event: &touch::Event,
        bounds: Rectangle,
        scale: Scale,
    ) -> Option<canvas::Action<M>> {
        match event {
            touch::Event::FingerPressed { id, position } => {
                if !bounds.contains(*position) {
                    return None;
                }
                state.fingers.retain(|(finger, _)| finger != id);
                state.fingers.push((*id, *position));
                if state.fingers.len() == 1 {
                    return Some(self.drag(scale, position.x - bounds.x));
                }
                Some(canvas::Action::capture())
            }
            touch::Event::FingerMoved { id, position } => {
                let before = midpoint_and_spread(&state.fingers);
                let finger = state.fingers.iter_mut().find(|(finger, _)| finger == id)?;
                finger.1 = *position;
                if state.fingers.len() == 1 {
                    return Some(self.drag(scale, position.x - bounds.x));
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
        let count = self.line.dots.len();
        if count == 0 {
            return None;
        }
        let scale = Scale {
            width: bounds.width,
            ..self.line.scale
        }
        .clamped(count);
        match event {
            iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                None
            }
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                state.pressed = true;
                Some(self.drag(scale, at.x))
            }
            iced::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.pressed {
                    let at = cursor.position_from(bounds.position())?;
                    return Some(self.drag(scale, at.x));
                }
                cursor.is_over(bounds).then(canvas::Action::request_redraw)
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                std::mem::take(&mut state.pressed)
                    .then(|| canvas::Action::publish((self.on)(Event::Rest)))
            }
            iced::Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = cursor.position_in(bounds)?;
                let (x, y) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * 40.0, y * 40.0),
                    mouse::ScrollDelta::Pixels { x, y } => (x, y),
                };
                if workspace_kit::modifiers::primary_held(state.modifiers) {
                    Some(self.zoom(scale, (y / 200.0).exp(), at.x))
                } else {
                    let along = if x.abs() > y.abs() { x } else { y };
                    Some(self.scroll(scale, -along))
                }
            }
            iced::Event::Touch(event) => self.finger(state, event, bounds, scale),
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
        let count = line.dots.len();
        if count == 0 {
            return vec![frame.into_geometry()];
        }
        let scale = Scale {
            width: bounds.width,
            ..line.scale
        }
        .clamped(count);
        let x = |index| scale.x(index, count);
        let spacing = scale.spacing(count);
        let crowded = spacing < CROWDED;
        let visible = |x: f32| x > -DOT && x < bounds.width + DOT;
        let from = x(0).max(0.0);
        let to = x(count - 1).min(bounds.width);
        frame.stroke(
            &Path::line(Point::new(from, LINE_Y), Point::new(to, LINE_Y)),
            Stroke::default().with_color(SEPARATOR).with_width(1.5),
        );
        for (index, dot) in line.dots.iter().enumerate() {
            let at = x(index);
            if !visible(at) {
                continue;
            }
            let color = if dot.kind == Kind::Own {
                INK
            } else {
                DIMMED_INK
            };
            match dot.kind {
                Kind::Present => frame.fill_rectangle(
                    Point::new(at - 1.0, LINE_Y - 7.0),
                    Size::new(2.0, 14.0),
                    INK,
                ),
                _ if crowded => frame.fill_rectangle(
                    Point::new(at - 1.0, LINE_Y - 8.0),
                    Size::new(2.0, 16.0),
                    color,
                ),
                Kind::Own => frame.fill(&Path::circle(Point::new(at, LINE_Y), DOT / 2.0), INK),
                Kind::Used => {
                    let ring = Path::circle(Point::new(at, LINE_Y), DOT / 2.0 - 1.0);
                    frame.fill(&ring, PANEL);
                    frame.stroke(
                        &ring,
                        Stroke::default().with_color(DIMMED_INK).with_width(2.0),
                    );
                }
            }
        }
        let selected = x(line.selected);
        if visible(selected) {
            frame.fill_rectangle(
                Point::new(selected - 1.0, LINE_Y - 13.0),
                Size::new(2.0, 26.0),
                ACCENT,
            );
            frame.fill(
                &Path::circle(Point::new(selected, LINE_Y), SELECTED_DOT / 2.0),
                ACCENT,
            );
        }
        draw_labels(&mut frame, line.dots, scale, bounds.width);
        let hovered = cursor
            .position_in(bounds)
            .filter(|_| !state.pressed && state.fingers.is_empty())
            .map(|at| scale.nearest(at.x, count))
            .filter(|index| {
                cursor
                    .position_in(bounds)
                    .is_some_and(|at| (x(*index) - at.x).abs() <= spacing.max(DOT) / 2.0)
            });
        if let Some(index) = hovered {
            draw_tip(&mut frame, &line.dots[index].tip, x(index), bounds.width);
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

/// The dates under the line, the clock of each mark once they are far enough apart, and
/// `Present` at the right end.
fn draw_labels(frame: &mut Frame, dots: &[Dot], scale: Scale, width: f32) {
    let count = dots.len();
    let spacing = scale.spacing(count);
    let mut last_end = f32::NEG_INFINITY;
    let mut last_label = "";
    let present_x = scale.x(count - 1, count);
    let present_left = present_x - 48.0;
    for (index, dot) in dots.iter().enumerate().take(count - 1) {
        let label = if dot.new_day {
            dot.date.as_str()
        } else if spacing >= LABEL_GAP {
            dot.clock.as_str()
        } else {
            continue;
        };
        let at = scale.x(index, count);
        let repeated = label == last_label;
        if repeated || at < last_end || at < 0.0 || at > width || at + LABEL_GAP > present_left {
            continue;
        }
        last_label = label;
        text(
            frame,
            label,
            Point::new(at, LINE_Y + 12.0),
            DIMMED_INK,
            false,
        );
        last_end = at + LABEL_GAP;
    }
    if present_x <= width + 1.0 {
        text(
            frame,
            "Present",
            Point::new(present_x, LINE_Y + 12.0),
            INK,
            true,
        );
    }
}

/// The font [`icara::text_width`] measures, which a canvas doesn't take from the app.
const FONT: iced::Font = icara::fonts::SANS;

fn text(frame: &mut Frame, content: &str, at: Point, color: iced::Color, right: bool) {
    frame.fill_text(canvas::Text {
        content: content.to_owned(),
        position: at,
        color,
        size: TEXT_CAPTION.into(),
        font: FONT,
        align_x: if right {
            iced::alignment::Horizontal::Right.into()
        } else {
            iced::alignment::Horizontal::Left.into()
        },
        ..canvas::Text::default()
    });
}

/// The tip of the mark at `x`, above the line and inside the timeline.
fn draw_tip(frame: &mut Frame, tip: &str, x: f32, width: f32) {
    let wide = (icara::text_width(tip, TEXT_SMALL) + 12.0).ceil();
    let left = (x - wide / 2.0).clamp(0.0, (width - wide).max(0.0)).floor();
    let rect = Path::rounded_rectangle(
        // Half a pixel in, so the outline isn't cut at the edges of the timeline.
        Point::new(left + 0.5, 0.5),
        Size::new(wide - 1.0, 16.0),
        icara::theme::RADIUS_XS.into(),
    );
    frame.fill(&rect, PANEL);
    frame.stroke(&rect, Stroke::default().with_color(OUTLINE).with_width(1.0));
    frame.fill_text(canvas::Text {
        content: tip.to_owned(),
        position: Point::new(left + 6.0, 2.0),
        color: INK,
        size: TEXT_SMALL.into(),
        font: FONT,
        ..canvas::Text::default()
    });
}
