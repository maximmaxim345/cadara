//! Turns raw pointer input into gestures, so the viewport, the view cube
//! and the handles read one kind of input whatever the device.

use iced::keyboard::Modifiers;
use iced::time::{Duration, Instant};
use iced::{mouse, Point, Vector};

/// Travel after which a press no longer counts as held in place.
pub const MOUSE_SLOP: f32 = 4.0;
/// How long a press stays in place before it counts as a long press.
pub const LONG_PRESS: Duration = Duration::from_millis(400);
/// Zoom exponent per wheel line.
const LINE_ZOOM: f32 = 0.15;
/// Zoom exponent per scrolled pixel.
const PIXEL_ZOOM: f32 = 0.005;

/// What sent a gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerKind {
    Mouse,
}

/// One gesture, at the pointer's position in window coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gesture {
    pub kind: GestureKind,
    pub position: Point,
    pub pointer: PointerKind,
    pub modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GestureKind {
    /// The pointer moved with nothing pressed.
    Hover,
    /// A press released in place.
    Tap,
    /// A press held in place for [`LONG_PRESS`], at the press.
    LongPress,
    /// The primary pointer first moved from its press at `from`. The pointer
    /// may move it, a sketch point or a handle, else the camera.
    DragStart {
        from: Point,
    },
    Drag,
    /// A drag or orbit ended, or the primary button came up after a press
    /// the viewport never saw.
    DragEnd,
    /// Turns the camera by the secondary pointer's travel. `begins` marks
    /// the first turn of an orbit, at the point it started from.
    Orbit {
        delta: Vector,
        begins: bool,
    },
    /// Scales the view around the position, below 1 zooms in.
    Zoom {
        factor: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Press {
    from: Point,
    /// The first frame after the press, which times its long press.
    since: Option<Instant>,
    moved: bool,
    /// The press travelled past [`MOUSE_SLOP`].
    left_place: bool,
    /// The long press of this press was reported.
    long: bool,
}

impl Press {
    const fn new(from: Point) -> Self {
        Self {
            from,
            since: None,
            moved: false,
            left_place: false,
            long: false,
        }
    }
}

/// Raw input in, gestures out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recognizer {
    modifiers: Modifiers,
    cursor: Point,
    primary: Option<Press>,
    secondary: Option<Press>,
}

impl Recognizer {
    /// The gestures `event` makes, `cursor` being where iced saw the pointer.
    pub fn feed(&mut self, event: &iced::Event, cursor: mouse::Cursor) -> Vec<Gesture> {
        let mut out = Vec::new();
        if let (mouse::Cursor::Available(at), iced::Event::Mouse(mouse::Event::ButtonPressed(_))) =
            (cursor, event)
        {
            self.cursor = at;
        }
        match event {
            iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
                self.modifiers = *modifiers;
            }
            iced::Event::Window(iced::window::Event::RedrawRequested(now)) => {
                self.tick(*now, &mut out);
            }
            iced::Event::Mouse(event) => self.mouse(event, &mut out),
            _ => {}
        }
        out
    }

    /// Whether a button is down.
    #[must_use]
    pub const fn holding(&self) -> bool {
        self.primary.is_some() || self.secondary.is_some()
    }

    /// Whether a press waits for its long press, which needs frames to time it.
    #[must_use]
    pub fn waiting(&self) -> bool {
        self.primary.is_some_and(|p| !p.left_place && !p.long)
    }

    /// Forgets the presses in progress, for a view that misses their release.
    pub const fn reset(&mut self) {
        self.primary = None;
        self.secondary = None;
    }

    const fn gesture(&self, kind: GestureKind, position: Point) -> Gesture {
        Gesture {
            kind,
            position,
            pointer: PointerKind::Mouse,
            modifiers: self.modifiers,
        }
    }

    fn tick(&mut self, now: Instant, out: &mut Vec<Gesture>) {
        let Some(press) = &mut self.primary else {
            return;
        };
        if press.left_place || press.long {
            return;
        }
        if now.duration_since(*press.since.get_or_insert(now)) >= LONG_PRESS {
            press.long = true;
            let from = press.from;
            out.push(self.gesture(GestureKind::LongPress, from));
        }
    }

    fn mouse(&mut self, event: &mouse::Event, out: &mut Vec<Gesture>) {
        match event {
            mouse::Event::CursorMoved { position } => {
                let delta = *position - self.cursor;
                self.cursor = *position;
                if let Some(press) = &mut self.primary {
                    let starts = !press.moved;
                    press.moved = true;
                    press.left_place |= press.from.distance(*position) >= MOUSE_SLOP;
                    let kind = if starts {
                        GestureKind::DragStart { from: press.from }
                    } else {
                        GestureKind::Drag
                    };
                    out.push(self.gesture(kind, *position));
                } else if let Some(press) = &mut self.secondary {
                    let begins = !press.moved;
                    press.moved = true;
                    let (delta, at) = if begins {
                        (*position - press.from, press.from)
                    } else {
                        (delta, *position)
                    };
                    out.push(self.gesture(GestureKind::Orbit { delta, begins }, at));
                } else {
                    out.push(self.gesture(GestureKind::Hover, *position));
                }
            }
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                self.primary = Some(Press::new(self.cursor));
            }
            mouse::Event::ButtonPressed(mouse::Button::Right) => {
                self.secondary = Some(Press::new(self.cursor));
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                let kind = match self.primary.take() {
                    Some(press) if !press.moved => GestureKind::Tap,
                    _ => GestureKind::DragEnd,
                };
                out.push(self.gesture(kind, self.cursor));
            }
            mouse::Event::ButtonReleased(mouse::Button::Right) => {
                if self.secondary.take().is_some_and(|p| p.moved) && self.primary.is_none() {
                    out.push(self.gesture(GestureKind::DragEnd, self.cursor));
                }
            }
            mouse::Event::WheelScrolled { delta } => {
                let exponent = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y * LINE_ZOOM,
                    mouse::ScrollDelta::Pixels { y, .. } => y * PIXEL_ZOOM,
                };
                out.push(self.gesture(
                    GestureKind::Zoom {
                        factor: (-exponent).exp(),
                    },
                    self.cursor,
                ));
            }
            _ => {}
        }
    }
}
